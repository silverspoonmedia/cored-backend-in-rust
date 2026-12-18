use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::process::{Command, Stdio};

/// Logical schema dumper — Rust side of `tools/schema`.
///
/// Reads the schema **from the database**, through the same SQL the PHP dumper runs, so a
/// migrated Rust database and a migrated PHP database produce the same document when their
/// schemas agree. Reading the migrations directly would let the Rust dumper and the Rust
/// migrator agree on a schema the database never had.
///
/// Usage:
///   cargo run -q -p schema -- --url mysql://root@127.0.0.1/cored_rust
///   cargo run -q -p schema -- --url mysql://root@127.0.0.1/x --database cored_rust
///   cargo run -q -p schema -- --url sqlite://storage/app/cored_rust.sqlite?mode=rwc
fn main() {
    let mut url = std::env::var("DATABASE_URL").unwrap_or_default();
    let mut database: Option<String> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--url" => url = args.next().unwrap_or_default(),
            "--database" => database = args.next(),
            other => fail(&format!("unknown option `{other}`")),
        }
    }

    if url.is_empty() {
        fail("pass --url=<connection url> or set DATABASE_URL");
    }

    if url.starts_with("sqlite") {
        let file = sqlite_path(&url).unwrap_or_else(|err| fail(&err));
        let tables: BTreeMap<String, Value> = sqlite_query(&file, SQLITE_TABLES)
            .into_iter()
            .filter_map(|row| row.first().cloned())
            .filter(|table| !table.is_empty())
            .map(|table| (table.clone(), dump_sqlite_table(&file, &table)))
            .collect();

        let document = json!({ "driver": "sqlite", "tables": tables });
        println!(
            "{}",
            serde_json::to_string_pretty(&document).expect("schema serializes")
        );

        return;
    }

    let target = parse_url(&url).unwrap_or_else(|err| fail(&err));
    let database = database
        .or(target.database.clone())
        .unwrap_or_else(|| fail("the connection URL names no database"));

    let mut tables = BTreeMap::new();
    for table in list_tables(&target, &database) {
        tables.insert(table.clone(), dump_table(&target, &database, &table));
    }

    let document = json!({ "driver": "mysql", "tables": tables });
    println!(
        "{}",
        serde_json::to_string_pretty(&document).expect("schema serializes")
    );
}

struct Target {
    host: String,
    port: String,
    user: String,
    password: String,
    database: Option<String>,
}

/// `scheme://user:password@host:port/database`, the shape `DATABASE_URL` takes in `.env`.
fn parse_url(url: &str) -> Result<Target, String> {
    let rest = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .ok_or_else(|| format!("`{url}` is not a connection URL"))?;
    let (authority, database) = match rest.split_once('/') {
        Some((authority, database)) => (authority, Some(database.to_owned())),
        None => (rest, None),
    };
    let (credentials, host) = authority.rsplit_once('@').unwrap_or(("", authority));
    let (user, password) = credentials.split_once(':').unwrap_or((credentials, ""));
    let (host, port) = host.split_once(':').unwrap_or((host, "3306"));

    Ok(Target {
        host: host.to_owned(),
        port: port.to_owned(),
        user: user.to_owned(),
        password: password.to_owned(),
        database: database.filter(|name| !name.is_empty()),
    })
}

fn list_tables(target: &Target, database: &str) -> Vec<String> {
    let sql = format!(
        "SELECT TABLE_NAME FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA = '{database}' ORDER BY TABLE_NAME"
    );
    query(target, &sql)
        .into_iter()
        .filter_map(|row| row.first().cloned())
        .filter(|table| !table.is_empty())
        .collect()
}

fn dump_table(target: &Target, database: &str, table: &str) -> Value {
    let columns_sql = format!(
        "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, EXTRA, \
                IF(COLUMN_DEFAULT IS NULL, 'null', 'default') \
         FROM information_schema.COLUMNS \
         WHERE TABLE_SCHEMA = '{database}' AND TABLE_NAME = '{table}' ORDER BY ORDINAL_POSITION"
    );
    let columns: Vec<Value> = query(target, &columns_sql)
        .into_iter()
        .map(|row| {
            json!({
                "name": row.first().cloned().unwrap_or_default(),
                "type": normalize_type(row.get(1).map(String::as_str).unwrap_or_default()),
                "nullable": row.get(2).is_some_and(|value| value == "YES"),
                // The fifth field separates a `''` default from SQL NULL, which `--batch` spells the
                // same way; without it an empty-string default reads back as no default at all.
                "default": if row.get(5).map(String::as_str) == Some("null") {
                    Value::Null
                } else {
                    Value::String(row.get(3).cloned().unwrap_or_default())
                },
                "auto_increment": row.get(4).is_some_and(|value| value.contains("auto_increment")),
            })
        })
        .collect();

    let (primary, indexes) = dump_indexes(target, database, table);

    json!({
        "columns": columns,
        "primary_key": primary,
        "indexes": indexes,
        "foreign_keys": dump_foreign_keys(target, database, table),
    })
}

/// Primary key column order matters; everything else is a set of `(unique, columns)` because
/// index names are engine-owned (`roles_name_guard_unique` vs a Postgres default).
fn dump_indexes(target: &Target, database: &str, table: &str) -> (Vec<String>, Vec<Value>) {
    let sql = format!(
        "SELECT INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME \
         FROM information_schema.STATISTICS \
         WHERE TABLE_SCHEMA = '{database}' AND TABLE_NAME = '{table}' \
         ORDER BY INDEX_NAME, SEQ_IN_INDEX"
    );

    let mut primary: Vec<(usize, String)> = Vec::new();
    let mut grouped: BTreeMap<String, (bool, Vec<(usize, String)>)> = BTreeMap::new();

    for row in query(target, &sql) {
        let name = row.first().cloned().unwrap_or_default();
        let unique = row.get(1).is_some_and(|value| value == "0");
        let position = row.get(2).and_then(|value| value.parse().ok()).unwrap_or(0);
        let column = row.get(3).cloned().unwrap_or_default();

        if name == "PRIMARY" {
            primary.push((position, column));
            continue;
        }
        grouped
            .entry(name)
            .or_insert((unique, Vec::new()))
            .1
            .push((position, column));
    }

    primary.sort();
    let mut indexes: Vec<Value> = grouped
        .into_values()
        .map(|(unique, mut columns)| {
            columns.sort();
            json!({
                "unique": unique,
                "columns": columns.into_iter().map(|(_, column)| column).collect::<Vec<_>>(),
            })
        })
        .collect();
    indexes.sort_by_key(|index| serde_json::to_string(index).unwrap_or_default());

    (primary.into_iter().map(|(_, column)| column).collect(), indexes)
}

fn dump_foreign_keys(target: &Target, database: &str, table: &str) -> Vec<Value> {
    let sql = format!(
        "SELECT k.CONSTRAINT_NAME, k.COLUMN_NAME, k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME, \
                r.DELETE_RULE, r.UPDATE_RULE \
         FROM information_schema.KEY_COLUMN_USAGE k \
         JOIN information_schema.REFERENTIAL_CONSTRAINTS r \
           ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME \
         WHERE k.TABLE_SCHEMA = '{database}' AND k.TABLE_NAME = '{table}' \
           AND k.REFERENCED_TABLE_NAME IS NOT NULL \
         ORDER BY k.CONSTRAINT_NAME, k.ORDINAL_POSITION"
    );

    let mut foreign: BTreeMap<String, Value> = BTreeMap::new();
    for row in query(target, &sql) {
        let name = row.first().cloned().unwrap_or_default();
        let entry = foreign.entry(name.clone()).or_insert_with(|| {
            json!({
                "name": name,
                "table": row.get(2).cloned().unwrap_or_default(),
                "on_delete": row.get(4).cloned().unwrap_or_default().to_ascii_lowercase(),
                "on_update": row.get(5).cloned().unwrap_or_default().to_ascii_lowercase(),
                "columns": [],
                "referenced_columns": [],
            })
        });
        let object = entry.as_object_mut().expect("init sets an object");
        for (key, column) in [
            ("columns", row.get(1).cloned().unwrap_or_default()),
            ("referenced_columns", row.get(3).cloned().unwrap_or_default()),
        ] {
            let list = object[key].as_array_mut().expect("init sets an array");
            list.push(Value::String(column));
        }
    }

    foreign.into_values().collect()
}

/// The same collapse the PHP dumper makes: `tinyint(1)` is a boolean, `char(36)` is the
/// project's UUID, and the `unsigned` marker is not a logical type.
fn normalize_type(raw: &str) -> String {
    let lowered = raw.trim().to_ascii_lowercase();
    let lowered = lowered
        .replace(" unsigned", "")
        .replace("unsigned", "")
        .trim()
        .to_owned();

    match lowered.as_str() {
        "tinyint(1)" => "boolean".to_owned(),
        "char(36)" => "uuid".to_owned(),
        other => other.to_owned(),
    }
}

/// One `mysql --batch` call: tab-separated rows, `NULL` decoded as an empty field.
fn query(target: &Target, sql: &str) -> Vec<Vec<String>> {
    let mut command = Command::new("mysql");
    command
        .args([
            "--batch",
            "--skip-column-names",
            "--raw",
            "-h",
            &target.host,
            "-P",
            &target.port,
            "-u",
            &target.user,
        ])
        .arg("-e")
        .arg(sql)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if !target.password.is_empty() {
        command.env("MYSQL_PWD", &target.password);
    }

    let output = command
        .output()
        .unwrap_or_else(|err| fail(&format!("cannot run mysql: {err}")));
    if !output.status.success() {
        fail(&String::from_utf8_lossy(&output.stderr));
    }

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.split('\t')
                .map(|field| {
                    if field == "NULL" {
                        String::new()
                    } else {
                        field.to_owned()
                    }
                })
                .collect()
        })
        .collect()
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

const SQLITE_TABLES: &str =
    "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name";

/// The database file out of `sqlite://<path>[?mode=...]`, which `DATABASE_URL` spells the same
/// way the framework's SQLite driver reads it.
fn sqlite_path(url: &str) -> Result<String, String> {
    let rest = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .ok_or_else(|| format!("`{url}` is not a connection URL"))?;
    let path = rest.split_once('?').map(|(path, _)| path).unwrap_or(rest);

    if path.is_empty() || path == ":memory:" {
        return Err(format!("`{url}` names no SQLite file to inspect"));
    }

    Ok(path.to_owned())
}

/// One `sqlite3 -separator '|'` call: rows of pipe-separated fields, as the PHP dumper's PRAGMAs
/// return them. The shipped `sqlite3` predates `-json`, so the separator is explicit.
fn sqlite_query(file: &str, sql: &str) -> Vec<Vec<String>> {
    let output = Command::new("sqlite3")
        .args(["-batch", "-separator", "|", file, sql])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|err| fail(&format!("cannot run sqlite3: {err}")));

    if !output.status.success() {
        fail(String::from_utf8_lossy(&output.stderr).trim());
    }

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| line.split('|').map(str::to_owned).collect())
        .collect()
}

fn sqlite_table_info(file: &str, table: &str) -> Vec<Value> {
    let sql = format!("PRAGMA table_info(\"{table}\")");
    sqlite_query(file, &sql)
        .into_iter()
        .map(|row| {
            let kind = row.get(2).cloned().unwrap_or_default().to_ascii_lowercase();
            json!({
                "name": row.get(1).cloned().unwrap_or_default(),
                "type": normalize_type(&kind),
                "nullable": row.get(3).map(String::as_str) == Some("0"),
                // `dflt_value` keeps the DDL's quoting (`'0'`), the same spelling PHP's PRAGMA
                // reports; the contract compares the value, so the quotes are stripped.
                "default": row.get(4).filter(|value| !value.is_empty()).map(|value| {
                    Value::String(value.trim_matches('\'').to_owned())
                }),
                "auto_increment": row.get(5).map(String::as_str) == Some("1") && kind.contains("int"),
            })
        })
        .collect()
}

fn sqlite_columns_of(file: &str, index: &str) -> Vec<String> {
    let sql = format!("PRAGMA index_info(\"{index}\")");
    let mut parts: Vec<(usize, String)> = sqlite_query(file, &sql)
        .into_iter()
        .map(|row| {
            let seq = row
                .first()
                .map(String::as_str)
                .and_then(|seq| seq.parse().ok())
                .unwrap_or(0);
            (seq, row.get(2).cloned().unwrap_or_default())
        })
        .collect();
    parts.sort();

    parts.into_iter().map(|(_, column)| column).collect()
}

fn dump_sqlite_table(file: &str, table: &str) -> Value {
    let columns = sqlite_table_info(file, table);

    let sql = format!("PRAGMA index_list(\"{table}\")");
    let mut primary: Vec<String> = Vec::new();
    let mut indexes: Vec<Value> = Vec::new();
    for row in sqlite_query(file, &sql) {
        let name = row.get(1).cloned().unwrap_or_default();
        let unique = row.get(2).map(String::as_str) == Some("1");
        let origin = row.get(3).cloned().unwrap_or_default();
        let parts = sqlite_columns_of(file, &name);

        match origin.as_str() {
            "pk" => primary = parts,
            "u" => indexes.push(json!({ "unique": true, "columns": parts })),
            _ => indexes.push(json!({ "unique": unique, "columns": parts })),
        }
    }
    indexes.sort_by_key(|index| serde_json::to_string(index).unwrap_or_default());

    json!({
        "columns": columns,
        "primary_key": primary,
        "indexes": indexes,
        "foreign_keys": dump_sqlite_foreign_keys(file, table),
    })
}

/// `PRAGMA foreign_key_list` names the action the constraint declares; the constraint name is
/// engine-owned in SQLite, so it is derived from the table and columns the way the PHP dumper does.
fn dump_sqlite_foreign_keys(file: &str, table: &str) -> Vec<Value> {
    let sql = format!("PRAGMA foreign_key_list(\"{table}\")");
    let mut constraints: BTreeMap<String, Constraint> = BTreeMap::new();

    for row in sqlite_query(file, &sql) {
        let parent = row.get(2).cloned().unwrap_or_default();
        let from = row.get(3).cloned().unwrap_or_default();
        let name = format!("fk_{table}_{parent}_{from}");
        let seq = row.get(1).and_then(|seq| seq.parse().ok()).unwrap_or(0);
        let constraint = constraints.entry(name.clone()).or_insert_with(|| Constraint {
            name,
            parent: parent.clone(),
            on_update: row.get(5).cloned().unwrap_or_default().to_ascii_lowercase(),
            on_delete: row.get(6).cloned().unwrap_or_default().to_ascii_lowercase(),
            columns: Vec::new(),
        });
        constraint
            .columns
            .push((seq, from, row.get(4).cloned().unwrap_or_default()));
    }

    constraints.into_values().map(Constraint::into_json).collect()
}

struct Constraint {
    name: String,
    parent: String,
    on_update: String,
    on_delete: String,
    columns: Vec<(i64, String, String)>,
}

impl Constraint {
    /// `seq` orders a composite key's columns: SQLite hands `PRAGMA foreign_key_list` back in
    /// reverse declaration order, and a pivot's `(notification_id, user_id)` must not become
    /// `(user_id, notification_id)` in the dump.
    fn into_json(mut self) -> Value {
        self.columns.sort();
        let columns: Vec<String> = self.columns.iter().map(|(_, from, _)| from.clone()).collect();
        let referenced: Vec<String> = self.columns.iter().map(|(_, _, to)| to.clone()).collect();
        json!({
            "name": self.name,
            "table": self.parent,
            "on_update": self.on_update,
            "on_delete": self.on_delete,
            "columns": columns,
            "referenced_columns": referenced,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SQLite lists a composite key's columns in reverse, so `seq` — not row order — decides
    /// the dump. A pivot read back as `(user_id, notification_id)` would diff against PHP while
    /// the databases were identical.
    #[test]
    fn a_composite_key_reads_back_in_declaration_order() {
        let constraint = Constraint {
            name: "fk_activity_notification_reads_activity_notifications_notification_id".to_owned(),
            parent: "activity_notifications".to_owned(),
            on_update: "no action".to_owned(),
            on_delete: "cascade".to_owned(),
            columns: vec![
                (1, "user_id".to_owned(), "id".to_owned()),
                (0, "notification_id".to_owned(), "id".to_owned()),
            ],
        };

        let dumped = constraint.into_json();

        assert_eq!(dumped["columns"], json!(["notification_id", "user_id"]));
        assert_eq!(dumped["referenced_columns"], json!(["id", "id"]));
    }
}
