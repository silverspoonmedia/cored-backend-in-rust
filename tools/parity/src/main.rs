mod case;
mod http;
mod lockfile;
mod normalize;
mod runner;
mod schema;
mod yaml;

use std::io::Read;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.first().map(String::as_str) {
        Some("normalize") => normalize_stdin(),
        Some("seed-parity") => seed_parity(),
        Some("schema-parity") => schema::run(),
        Some("run") => run_cases(&args[1..]),
        Some("coverage") => coverage(),
        Some("route-lock") => route_lock(),
        Some(other) => {
            eprintln!(
                "unknown command `{other}`; expected `normalize`, `seed-parity`, `schema-parity`, `run`, `coverage`, or `route-lock`"
            );
            std::process::exit(2);
        }
        None => println!("usage: parity <normalize|seed-parity|schema-parity|run|coverage|route-lock> < input"),
    }
}

/// `parity normalize` — the Rust half of the cross-language normalizer.
///
/// The PHP half lives at `tools/parity/normalize/php.php`; a parity gate compares
/// the two on the same fixtures, so a byte difference here is a real defect.
fn normalize_stdin() {
    let mut raw = String::new();
    if let Err(err) = std::io::stdin().read_to_string(&mut raw) {
        eprintln!("cannot read stdin: {err}");
        std::process::exit(1);
    }

    let payload: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(err) => {
            eprintln!("invalid JSON: {err}");
            std::process::exit(1);
        }
    };

    let mut normalizer = normalize::Normalizer::default_spec();
    let normalized = normalizer.apply_owned(payload);
    println!("{}", normalizer.render(&normalized));
}

/// `parity seed-parity` — compare two canonical seed dumps (`php` and `rust`).
///
/// Input: `{"php": <dump>, "rust": <dump>}`. Tables are compared as multisets of
/// rows after canonical key sorting, so JSON object order never matters.
fn seed_parity() {
    let mut raw = String::new();
    if let Err(err) = std::io::stdin().read_to_string(&mut raw) {
        eprintln!("cannot read stdin: {err}");
        std::process::exit(1);
    }

    let input: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(err) => {
            eprintln!("invalid JSON: {err}");
            std::process::exit(1);
        }
    };

    let php = input.get("php").cloned().unwrap_or_default();
    let rust = input.get("rust").cloned().unwrap_or_default();

    let report = compare_dumps(&php, &rust);
    let empty = report.as_object().map(|m| m.is_empty()).unwrap_or(true);
    if empty {
        println!("seed-parity: ok");
        return;
    }

    println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    std::process::exit(1);
}

fn canonical_rows(value: &serde_json::Value) -> Vec<String> {
    let mut rows: Vec<String> = value
        .as_array()
        .map(|rows| {
            rows.iter()
                // Object keys are sorted by building a canonical string; arrays keep order.
                .map(|row| serde_json::to_string(&canonical(row)).unwrap_or_default())
                .collect()
        })
        .unwrap_or_default();
    // The dump is a set of rows: a different physical order is not a different seed.
    rows.sort();
    rows
}

fn canonical(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = serde_json::Map::new();
            for key in keys {
                out.insert(key.clone(), canonical(&map[key]));
            }
            serde_json::Value::Object(out)
        }
        serde_json::Value::Array(items) => serde_json::Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

fn compare_dumps(php: &serde_json::Value, rust: &serde_json::Value) -> serde_json::Value {
    let mut tables: Vec<String> = Vec::new();
    if let Some(map) = php.as_object() {
        tables.extend(map.keys().cloned());
    }
    if let Some(map) = rust.as_object() {
        for key in map.keys() {
            if !tables.contains(key) {
                tables.push(key.clone());
            }
        }
    }
    tables.sort();

    let mut failures = serde_json::Map::new();

    for table in tables {
        let php_rows = canonical_rows(&php[&table]);
        let rust_rows = canonical_rows(&rust[&table]);
        if php_rows == rust_rows {
            continue;
        }

        let mut missing_in_rust: Vec<String> = Vec::new();
        let mut remaining_rust = rust_rows.clone();
        for row in &php_rows {
            match remaining_rust.iter().position(|r| r == row) {
                Some(index) => {
                    remaining_rust.remove(index);
                }
                None => missing_in_rust.push(row.clone()),
            }
        }
        // Whatever PHP rows are unaccounted for after matching *are* the extras;
        // recomputing from a mutated list is how the first version reported both
        // sides as failures on a table that only differed in key order.
        let extra_in_rust: Vec<String> = remaining_rust;

        if std::env::var("PARITY_DEBUG").is_ok() {
            eprintln!(
                "table `{table}`: php={} rust={} missing={} extra={}\n  first php: {}\n  first rust: {}",
                php_rows.len(),
                rust_rows.len(),
                missing_in_rust.len(),
                extra_in_rust.len(),
                php_rows.first().cloned().unwrap_or_default(),
                rust_rows.first().cloned().unwrap_or_default()
            );
        }

        failures.insert(
            table,
            serde_json::json!({
                "php_rows": php_rows.len(),
                "rust_rows": rust_rows.len(),
                "missing_in_rust": missing_in_rust,
                "extra_in_rust": extra_in_rust,
            }),
        );
    }

    serde_json::Value::Object(failures)
}

/// `parity run [--php-port 8000] [--rust-port 8001] [--host 127.0.0.1] [--cases dir] [--json]`
fn run_cases(args: &[String]) {
    let mut config = runner::Config::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--php-port" => {
                config.php.port = args.get(index + 1).and_then(|v| v.parse().ok()).unwrap_or(8000);
                index += 2;
            }
            "--rust-port" => {
                config.rust.port = args.get(index + 1).and_then(|v| v.parse().ok()).unwrap_or(8001);
                index += 2;
            }
            "--host" => {
                let host = args.get(index + 1).cloned().unwrap_or_else(|| "127.0.0.1".to_owned());
                config.php.host = host.clone();
                config.rust.host = host;
                index += 2;
            }
            "--cases" => {
                if let Some(path) = args.get(index + 1) {
                    config.cases = PathBuf::from(path);
                }
                index += 2;
            }
            "--json" => {
                config.json = true;
                index += 1;
            }
            other => {
                eprintln!("unknown option `{other}`");
                std::process::exit(2);
            }
        }
    }

    let results = runner::run(&config);
    std::process::exit(runner::report(&results, config.json));
}

/// `parity route-lock` — every method×route the oracle registers is either ported (a
/// recorded Rust test) or a named pending port in `baseline/route-lock.yml`.
///
/// Exit code: 0 when the lock accounts for every oracle route and registers no route the
/// oracle no longer serves; 1 otherwise, printing the uncovered and the stale keys.
fn route_lock() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("baseline");

    let lock = match lockfile::Lock::read(&dir.join("route-lock.yml")) {
        Ok(lock) => lock,
        Err(err) => {
            eprintln!("cannot read route lock: {err}");
            std::process::exit(1);
        }
    };

    let dump = match std::fs::read_to_string(dir.join("php-v1-routes.jsonl")) {
        Ok(dump) => dump,
        Err(err) => {
            // The oracle dump is recorded by `php tools/parity/php-routes.php`; a checkout
            // without the sibling PHP app still gates on whatever was recorded last.
            eprintln!("cannot read php v1 route dump: {err}");
            std::process::exit(1);
        }
    };

    let routes = match lockfile::parse_dump(&dump) {
        Ok(routes) => routes,
        Err(err) => {
            eprintln!("invalid php v1 route dump: {err}");
            std::process::exit(1);
        }
    };

    let (uncovered, stale) = lockfile::audit(&routes, &lock);

    if uncovered.is_empty() && stale.is_empty() {
        println!(
            "route-lock: ok ({} oracle routes, {} ported, {} pending)",
            routes.len(),
            lock.ported.iter().map(|entry| entry.routes.len()).sum::<usize>(),
            lock.pending.iter().map(|entry| entry.routes.len()).sum::<usize>(),
        );
        return;
    }

    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "uncovered": uncovered,
            "stale": stale,
        }))
        .unwrap_or_default()
    );
    std::process::exit(1);
}

/// `parity coverage` — every PHP route must have a case (see `coverage_reports`).
fn coverage() {
    let cases_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("cases");
    std::process::exit(coverage_reports::run(&cases_dir));
}

mod coverage_reports {
    use serde_json::{Value, json};
    use std::collections::BTreeSet;
    use std::path::Path;

    pub fn run(cases_dir: &Path) -> i32 {
        let baseline_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/php-routes.json");
        let baseline = match std::fs::read_to_string(&baseline_path) {
            Ok(raw) => match serde_json::from_str::<Value>(&raw) {
                Ok(value) => value,
                Err(err) => {
                    eprintln!("invalid {}: {err}", baseline_path.display());
                    return 1;
                }
            },
            Err(err) => {
                eprintln!("cannot read {}: {err}", baseline_path.display());
                return 1;
            }
        };

        let mut covered: BTreeSet<String> = BTreeSet::new();
        let mut owed =
            match crate::lockfile::Lock::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("baseline/route-lock.yml")) {
                Ok(lock) => lock,
                Err(err) => {
                    eprintln!("route-lock: {err}");
                    return 1;
                }
            };
        let mut exempt = BTreeSet::new();
        for line in owed.exempt.keys() {
            exempt.extend(crate::lockfile::expand(line).0);
        }
        let mut files: Vec<_> = std::fs::read_dir(cases_dir)
            .map(|dir| dir.filter_map(Result::ok).map(|e| e.path()).collect::<Vec<_>>())
            .unwrap_or_default();
        files.sort();

        for file in files {
            if file
                .extension()
                .map(|ext| ext == "yml" || ext == "yaml")
                .unwrap_or(false)
                && let Ok(source) = std::fs::read_to_string(&file)
                && let Ok(parsed) = crate::yaml::parse(&source)
            {
                // A case file may declare the ports it is owed by in its front matter
                // (`pending:`), so the case records the contract while the handler is a
                // placeholder. Coverage reads both, and `route-lock` holds the same lines
                // for the oracle dump.
                if let Some(pending) = parsed.get("pending").and_then(Value::as_array) {
                    for line in pending.iter().filter_map(Value::as_str) {
                        owed.pending.push(crate::lockfile::Pending {
                            area: format!("case:{}", file.file_name().unwrap_or_default().to_string_lossy()),
                            routes: vec![line.to_owned()],
                            reason: "declared by the case that covers it".to_owned(),
                        });
                    }
                }

                let documents = match parsed.get("cases").and_then(Value::as_array) {
                    Some(list) => list.clone(),
                    None => vec![parsed],
                };
                for document in documents {
                    let steps = match document.get("steps").and_then(Value::as_array) {
                        Some(steps) => steps.clone(),
                        None => document.get("request").cloned().map(|r| vec![r]).unwrap_or_default(),
                    };
                    for step in steps {
                        if let Some(route) = step["route"].as_str() {
                            covered.insert(normalize_route(route));
                        }
                    }
                }
            }
        }

        let mut uncovered = Vec::new();
        let mut routes_seen = 0;
        for route in baseline.as_array().into_iter().flatten() {
            routes_seen += 1;
            let uri = route["uri"].as_str().unwrap_or_default().trim_start_matches('/');
            let uri = normalize_route(uri);
            let method = route["method"].as_str().unwrap_or_default().to_owned();
            let verbs: Vec<String> = method.split('|').map(|verb| verb.trim().to_owned()).collect();
            let owed_here = owed.pending.iter().any(|pending| {
                pending.routes.iter().any(|line| {
                    crate::lockfile::expand(line).0.iter().any(|key| {
                        verbs.iter().any(|verb| verb.eq_ignore_ascii_case(query_verb(key)))
                            && normalize_route(uri_of(key)) == uri
                    })
                })
            });
            let exempt_here = exempt.iter().any(|key| {
                verbs.iter().any(|verb| verb.eq_ignore_ascii_case(query_verb(key)))
                    && normalize_route(uri_of(key)) == uri
            });
            if !covered.contains(&uri) && !owed_here && !exempt_here {
                uncovered.push(json!({
                    "uri": uri,
                    "method": method,
                    "name": route["name"],
                    "action": route["action"],
                }));
            }
        }

        if uncovered.is_empty() {
            println!("coverage: ok ({} routes covered)", routes_seen);
            return 0;
        }

        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "covered": routes_seen - uncovered.len(),
                "uncovered": uncovered,
            }))
            .unwrap_or_default()
        );
        1
    }

    /// The verb and URI out of a `METHOD /uri` lock key.
    fn query_verb(key: &str) -> &str {
        key.split_once(' ').map(|(verb, _)| verb).unwrap_or_default()
    }

    fn uri_of(key: &str) -> &str {
        key.split_once(' ').map(|(_, uri)| uri).unwrap_or_default()
    }

    /// Route parameters are written `{user}`, `{model_card}`, `{orderId}` in the
    /// router but a case may address them by any placeholder name; compare the
    /// shape, not the parameter spelling.
    fn normalize_route(route: &str) -> String {
        let trimmed = route.trim().trim_start_matches('/');
        let mut out = String::new();
        let mut depth = 0;
        for c in trimmed.chars() {
            match c {
                '{' => {
                    depth += 1;
                    out.push('{');
                }
                '}' => {
                    if depth > 0 {
                        depth -= 1;
                        out.push('}');
                    }
                }
                _ if depth > 0 => {}
                _ => out.push(c),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod seed_tests;
