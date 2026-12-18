use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// `schema-parity`: compare two logical schema dumps (`{"driver": ..., "tables": {...}}`).
///
/// Input on stdin: `{"expected": <dump>, "actual": <dump>}`.
/// Differences are reported per table/column/key; the process exits non-zero when
/// anything outside `contract.json`'s ignore lists differs.
pub fn run() {
    let mut raw = String::new();
    if let Err(err) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut raw) {
        eprintln!("cannot read stdin: {err}");
        std::process::exit(1);
    }

    let input: Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(err) => {
            eprintln!("invalid JSON: {err}");
            std::process::exit(1);
        }
    };

    let contract_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../schema/contract.json");
    let contract: Value = match std::fs::read_to_string(&contract_path)
        .map_err(|e| e.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
    {
        Ok(value) => value,
        Err(err) => {
            eprintln!("cannot load {}: {err}", contract_path.display());
            std::process::exit(1);
        }
    };

    let differences = diff(&input["expected"], &input["actual"], &contract);
    if differences.is_empty() {
        println!("schema-parity: ok");
        return;
    }

    println!(
        "{}",
        serde_json::to_string_pretty(&Value::Array(differences)).unwrap_or_default()
    );
    std::process::exit(1);
}

fn string_list(value: Option<&Value>) -> BTreeSet<String> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Strip the physical spelling both engines layer on top of a logical type: MySQL's
/// `datetime(6)` fractional precision, the `unsigned` attribute, and the engine's
/// `<>` attribute suffixes. What is left is the spelling the contract folds.
fn strip_type_noise(raw: &str) -> String {
    let lowered = raw.trim().to_ascii_lowercase();
    let lowered = lowered.replace(" unsigned", "").replace("unsigned", "");
    let lowered = lowered.split('<').next().unwrap_or_default().trim().to_owned();
    if let Some(open) = lowered.find('(') {
        let close = lowered.rfind(')').unwrap_or(lowered.len() - 1);
        if lowered[(open + 1)..close]
            .chars()
            .all(|c| c.is_ascii_digit() || c == ',')
            && lowered.starts_with("datetime")
        {
            return "datetime".to_owned();
        }
    }
    lowered
}

fn normalize_type(raw: &str, contract: &Value) -> String {
    let lowered = strip_type_noise(raw);
    if let Some(aliases) = contract["type_aliases"].as_object() {
        for (canonical, spellings) in aliases {
            if canonical.starts_with('$') {
                continue;
            }
            if spellings
                .as_array()
                .map(|list| list.iter().filter_map(Value::as_str).any(|s| s == lowered))
                .unwrap_or(false)
            {
                return canonical.clone();
            }
        }
    }
    lowered
}

fn diff(expected: &Value, actual: &Value, contract: &Value) -> Vec<Value> {
    let ignored_tables: BTreeSet<String> = contract["ignore_tables"]
        .as_object()
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default();

    let expected_tables = expected["tables"].as_object().cloned().unwrap_or_default();
    let actual_tables = actual["tables"].as_object().cloned().unwrap_or_default();

    let mut names: BTreeSet<String> = expected_tables.keys().cloned().collect();
    names.extend(actual_tables.keys().cloned());

    let mut out = Vec::new();

    for table in names {
        if ignored_tables.contains(&table) {
            continue;
        }

        let Some(want) = expected_tables.get(&table) else {
            out.push(json!({ "kind": "table_missing", "table": table, "side": "expected" }));
            continue;
        };
        let Some(got) = actual_tables.get(&table) else {
            out.push(json!({ "kind": "table_missing", "table": table, "side": "actual" }));
            continue;
        };

        let ignored_columns = string_list(contract["ignore_columns"].get(&table));
        let ignored_facts = ignored_facts(contract, &table);

        let want_columns = columns(want);
        let got_columns = columns(got);

        let mut column_names: BTreeSet<String> = want_columns.keys().cloned().collect();
        column_names.extend(got_columns.keys().cloned());

        for column in column_names {
            if ignored_columns.contains(&column) {
                continue;
            }
            match (want_columns.get(&column), got_columns.get(&column)) {
                (Some(w), Some(a)) => {
                    let w_type = normalize_type(w["type"].as_str().unwrap_or_default(), contract);
                    let a_type = normalize_type(a["type"].as_str().unwrap_or_default(), contract);
                    if w_type != a_type && !ignored(ignored_facts, "type", &column) {
                        out.push(json!({
                            "kind": "column_type",
                            "table": table,
                            "column": column,
                            "expected": w_type,
                            "actual": a_type,
                        }));
                    }
                    let w_null = w["nullable"].as_bool().unwrap_or(false);
                    let a_null = a["nullable"].as_bool().unwrap_or(false);
                    if w_null != a_null && !ignored(ignored_facts, "nullable", &column) {
                        out.push(json!({
                            "kind": "column_nullable",
                            "table": table,
                            "column": column,
                            "expected": w_null,
                            "actual": a_null,
                        }));
                    }
                    // A default that differs in spelling (0 vs '0') still means the same row value.
                    let w_default = text(&w["default"]);
                    let a_default = text(&a["default"]);
                    if w_default != a_default && !ignored(ignored_facts, "default", &column) {
                        out.push(json!({
                            "kind": "column_default",
                            "table": table,
                            "column": column,
                            "expected": w_default,
                            "actual": a_default,
                        }));
                    }
                }
                (Some(_), None) => {
                    out.push(json!({ "kind": "column_missing", "table": table, "column": column, "side": "actual" }))
                }
                (None, Some(_)) => {
                    out.push(json!({ "kind": "column_missing", "table": table, "column": column, "side": "expected" }))
                }
                (None, None) => {}
            }
        }

        let want_pk = key_list(want.get("primary_key"));
        let got_pk = key_list(got.get("primary_key"));
        if want_pk != got_pk {
            out.push(json!({
                "kind": "primary_key",
                "table": table,
                "expected": want_pk,
                "actual": got_pk,
            }));
        }

        let want_indexes = index_map(want.get("indexes"));
        let got_indexes = index_map(got.get("indexes"));
        if want_indexes != got_indexes {
            let mut names: BTreeSet<String> = want_indexes.keys().cloned().collect();
            names.extend(got_indexes.keys().cloned());
            for name in names {
                let want_index = want_indexes.get(&name);
                let got_index = got_indexes.get(&name);
                if want_index != got_index {
                    out.push(json!({
                        "kind": "index",
                        "table": table,
                        "index": name,
                        "expected": want_index,
                        "actual": got_index,
                    }));
                }
            }
        }

        let want_fk = foreign_key_map(want.get("foreign_keys"));
        let got_fk = foreign_key_map(got.get("foreign_keys"));
        if want_fk != got_fk {
            let mut names: BTreeSet<String> = want_fk.keys().cloned().collect();
            names.extend(got_fk.keys().cloned());
            for name in names {
                let want_fk_row = want_fk.get(&name);
                let got_fk_row = got_fk.get(&name);
                if want_fk_row != got_fk_row {
                    out.push(json!({
                        "kind": "foreign_key",
                        "table": table,
                        "foreign_key": name,
                        "expected": want_fk_row,
                        "actual": got_fk_row,
                    }));
                }
            }
        }
    }

    out
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => "<null>".to_owned(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// `ignore_column_facts.tables` names the tables whose per-column facts the engines only spell
/// out physically; `ignore_column_facts.facts` then names the column each ignored fact belongs to.
fn ignored_facts<'c>(contract: &'c Value, table: &str) -> &'c Value {
    let section = &contract["ignore_column_facts"];
    let listed = section["tables"]
        .as_array()
        .map(|tables| tables.iter().filter_map(Value::as_str).any(|listed| listed == table))
        .unwrap_or(false);

    if listed { &section["facts"][table] } else { &Value::Null }
}

fn ignored(facts: &Value, fact: &str, column: &str) -> bool {
    facts[fact]
        .as_array()
        .map(|columns| columns.iter().filter_map(Value::as_str).any(|listed| listed == column))
        .unwrap_or(false)
}

fn columns(table: &Value) -> Map<String, Value> {
    table["columns"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|column| {
                    let name = column["name"].as_str()?.to_owned();
                    Some((name, column.clone()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn key_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Indexes are compared by (unique, columns), not by name: two engines name
/// the same constraint `roles_name_guard_unique` vs `uq_roles_name_guard`.
fn index_map(value: Option<&Value>) -> Map<String, Value> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|index| {
                    let unique = index["unique"].as_bool().unwrap_or(false);
                    let columns = key_list(index.get("columns")).join(",");
                    let key = format!("{}{}", if unique { "unique:" } else { "index:" }, columns);
                    (
                        key,
                        json!({ "unique": unique, "columns": key_list(index.get("columns")) }),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `PRAGMA foreign_key_list` reports a blueprint's default `no action` as `NO ACTION`, while an
/// explicitly declared `restrict` stays `RESTRICT`: both names the dumpers may spell differently.
fn action(value: Option<&str>) -> String {
    match value.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("") | Some("no action") | Some("restrict") => "restrict".to_owned(),
        Some(other) => other.to_owned(),
    }
}

fn foreign_key_map(value: Option<&Value>) -> Map<String, Value> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|fk| {
                    let table = fk["table"].as_str()?.to_owned();
                    let columns = key_list(fk.get("columns"));
                    let referenced = key_list(fk.get("referenced_columns"));
                    let on_delete = action(fk["on_delete"].as_str());
                    let on_update = action(fk["on_update"].as_str());
                    let key = format!("{}:{}({})", table, columns.join(","), on_delete);
                    Some((
                        key,
                        json!({
                            "table": table,
                            "columns": columns,
                            "referenced_columns": referenced,
                            "on_update": on_update,
                        }),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contract() -> Value {
        serde_json::json!({
            "ignore_tables": { "migrations": "ledger" },
            "ignore_columns": {},
            "type_aliases": { "uuid": ["char(36)", "varchar(36)"] }
        })
    }

    fn dump(tables: Value) -> Value {
        serde_json::json!({ "driver": "mysql", "tables": tables })
    }

    fn user_table(type_name: &str) -> Value {
        serde_json::json!({
            "columns": [
                { "name": "id", "type": type_name, "nullable": false, "default": null, "auto_increment": false }
            ],
            "primary_key": ["id"],
            "indexes": [],
            "foreign_keys": []
        })
    }

    /// `cascadeOnUpdate()` is a schema fact the row copy at cutover cares about: a re-keyed
    /// currency code must carry its rate snapshots, not orphan them.
    #[test]
    fn an_update_rule_difference_is_reported() {
        let fk = |on_update: &str| {
            serde_json::json!([{
                "name": "fx_base_foreign",
                "table": "currencies",
                "on_delete": "no action",
                "on_update": on_update,
                "columns": ["base_currency"],
                "referenced_columns": ["code"]
            }])
        };
        let with_fk = |on_update: &str| {
            let mut table = user_table("uuid");
            table["foreign_keys"] = fk(on_update);
            table
        };

        let differences = diff(
            &dump(serde_json::json!({ "exchange_rate_snapshots": with_fk("cascade") })),
            &dump(serde_json::json!({ "exchange_rate_snapshots": with_fk("no action") })),
            &contract(),
        );
        assert_eq!(differences.len(), 1, "{differences:?}");
        assert_eq!(differences[0]["kind"], "foreign_key");
    }

    #[test]
    fn identical_schemas_pass() {
        let schema = dump(serde_json::json!({ "users": user_table("char(36)") }));
        assert!(diff(&schema, &schema, &contract()).is_empty());
    }

    /// SQLite mirrors PHP's `INTEGER PRIMARY KEY` without an auto-increment fact, and spells the
    /// queue's timestamps as integers; the contract names both, and only for the named table.
    #[test]
    fn ignored_column_facts_do_not_fail_but_other_tables_still_do() {
        let contract = serde_json::json!({
            "ignore_tables": {},
            "ignore_columns": {},
            "ignore_column_facts": {
                "tables": ["jobs"],
                "facts": { "jobs": { "auto_increment": ["id"], "type": ["available_at"] } }
            },
            "type_aliases": { "bigint": ["bigint", "integer"] }
        });

        let expected = serde_json::json!([
            { "name": "id", "type": "bigint", "nullable": false, "default": null, "auto_increment": true },
            { "name": "available_at", "type": "timestamp", "nullable": false, "default": null, "auto_increment": false }
        ]);
        let actual = serde_json::json!([
            { "name": "id", "type": "bigint", "nullable": false, "default": null, "auto_increment": false },
            { "name": "available_at", "type": "integer", "nullable": false, "default": null, "auto_increment": false }
        ]);
        let table = |columns: Value| serde_json::json!({ "columns": columns, "primary_key": ["id"], "indexes": [], "foreign_keys": [] });

        let differences = diff(
            &dump(serde_json::json!({ "jobs": table(expected.clone()), "failed_jobs": table(expected) })),
            &dump(serde_json::json!({ "jobs": table(actual.clone()), "failed_jobs": table(actual) })),
            &contract,
        );
        let tables: Vec<&str> = differences.iter().filter_map(|d| d["table"].as_str()).collect();
        assert!(!tables.contains(&"jobs"), "{differences:?}");
        assert!(
            tables.contains(&"failed_jobs"),
            "the ignore list is per table: {differences:?}"
        );
    }

    #[test]
    fn ignored_tables_do_not_fail() {
        let expected = dump(serde_json::json!({ "migrations": user_table("bigint") }));
        let actual = dump(serde_json::json!({}));
        assert!(diff(&expected, &actual, &contract()).is_empty());
    }

    #[test]
    fn alias_spellings_pass() {
        let expected = dump(serde_json::json!({ "users": user_table("char(36)") }));
        let actual = dump(serde_json::json!({ "users": user_table("varchar(36)") }));
        assert!(diff(&expected, &actual, &contract()).is_empty());
    }

    #[test]
    fn type_nullability_and_default_differences_are_reported() {
        let expected = dump(serde_json::json!({ "users": user_table("uuid") }));
        let mut table = user_table("uuid");
        table["columns"][0]["type"] = serde_json::json!("bigint");
        table["columns"][0]["nullable"] = serde_json::json!(true);
        table["columns"][0]["default"] = serde_json::json!("7");
        let actual = dump(serde_json::json!({ "users": table }));

        let differences = diff(&expected, &actual, &contract());
        let kinds: Vec<&str> = differences.iter().filter_map(|d| d["kind"].as_str()).collect();
        assert!(kinds.contains(&"column_type"));
        assert!(kinds.contains(&"column_nullable"));
        assert!(kinds.contains(&"column_default"));
    }

    #[test]
    fn indexes_compare_by_shape_not_name() {
        let mut expected = user_table("uuid");
        expected["indexes"] = serde_json::json!([
            { "name": "roles_name_guard_unique", "unique": true, "columns": ["name", "guard_name"] }
        ]);
        let mut actual = user_table("uuid");
        actual["indexes"] = serde_json::json!([
            { "name": "uq_roles_name_guard", "unique": true, "columns": ["name", "guard_name"] }
        ]);

        let differences = diff(
            &dump(serde_json::json!({ "roles": expected })),
            &dump(serde_json::json!({ "roles": actual })),
            &contract(),
        );
        assert!(differences.is_empty(), "{differences:?}");
    }

    #[test]
    fn a_missing_table_is_reported_with_its_side() {
        let expected = dump(serde_json::json!({ "users": user_table("uuid") }));
        let actual = dump(serde_json::json!({}));
        let differences = diff(&expected, &actual, &contract());
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0]["kind"], "table_missing");
        assert_eq!(differences[0]["side"], "actual");
    }
}
