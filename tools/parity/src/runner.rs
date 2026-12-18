use crate::case::Case;
use crate::http::{self, Backend, Observation};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct Target {
    pub backend: Backend,
    pub host: String,
    pub port: u16,
}

pub struct Config {
    pub php: Target,
    pub rust: Target,
    pub cases: PathBuf,
    pub json: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            php: Target {
                backend: Backend::Php,
                host: "127.0.0.1".to_owned(),
                port: 8000,
            },
            rust: Target {
                backend: Backend::Rust,
                host: "127.0.0.1".to_owned(),
                port: 8001,
            },
            cases: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("cases"),
            json: false,
        }
    }
}

/// `run` — execute every case against both backends and report layer diffs.
///
/// Exit code: 0 when no case differs, 1 when any case differs or a backend is
/// unreachable. Unreachable is never "no differences": a differential harness
/// that silently passes when one side is down is worse than no harness.
pub fn run(config: &Config) -> Vec<Value> {
    let cases = match load_cases(&config.cases) {
        Ok(cases) => cases,
        Err(err) => {
            eprintln!("cannot load cases: {err}");
            std::process::exit(1);
        }
    };

    if cases.is_empty() {
        eprintln!("no cases found in {}", config.cases.display());
        std::process::exit(1);
    }

    let mut results = Vec::new();
    for case in &cases {
        results.push(run_case(config, case));
    }

    results
}

pub fn report(results: &[Value], json_output: bool) -> i32 {
    let failed = results
        .iter()
        .filter(|result| result["ok"].as_bool() == Some(false))
        .count();

    if json_output {
        println!("{}", serde_json::to_string_pretty(&json!(results)).unwrap_or_default());
    } else {
        for result in results {
            let ok = result["ok"].as_bool().unwrap_or(false);
            println!(
                "{} {}",
                if ok { "PASS" } else { "FAIL" },
                result["case"].as_str().unwrap_or_default()
            );
            if ok {
                continue;
            }
            if let Some(err) = result["error"].as_str() {
                println!("  {err}");
            }
            if let Some(differences) = result["differences"].as_array() {
                for difference in differences {
                    println!(
                        "  [{}] {} {}",
                        difference["layer"].as_str().unwrap_or("?"),
                        difference["path"].as_str().unwrap_or_default(),
                        difference["section"].as_str().unwrap_or_default()
                    );
                    println!("    php:  {}", difference["expected"]);
                    println!("    rust: {}", difference["actual"]);
                }
            }
        }
        println!("\n{} case(s), {} failed", results.len(), failed);
    }

    if failed == 0 { 0 } else { 1 }
}

fn load_cases(dir: &Path) -> Result<Vec<Case>, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .map(|ext| ext == "yml" || ext == "yaml")
                .unwrap_or(false)
        })
        .collect();
    files.sort();

    let mut cases = Vec::new();
    for file in files {
        let source = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let parsed = crate::yaml::parse(&source).map_err(|e| format!("{}: {e}", file.display()))?;

        // `PARITY_CASE=<name>` narrows a run to one case while a slice is being reconciled.
        let wanted = std::env::var("PARITY_CASE").ok();
        let mut push = |value: &Value| -> Result<(), String> {
            let case = Case::from_value(value).map_err(|e| format!("{}: {e}", file.display()))?;
            if wanted.as_deref().is_none_or(|name| name == case.name) {
                cases.push(case);
            }
            Ok(())
        };

        // A file is either one case or a document with `cases: [...]`.
        if let Some(list) = parsed.get("cases").and_then(Value::as_array) {
            for value in list {
                push(value)?;
            }
        } else {
            push(&parsed)?;
        }
    }

    Ok(cases)
}

fn run_case(config: &Config, case: &Case) -> Value {
    let mut differences = Vec::new();
    let mut transport_errors = Vec::new();

    for (index, step) in case.steps.iter().enumerate() {
        let php = send(config, &config.php, case, step, index);
        let rust = send(config, &config.rust, case, step, index);

        match (&php.error, &rust.error) {
            (Some(err), _) | (None, Some(err)) => {
                transport_errors.push(format!(
                    "step {index} {} {}: {err} (php status {:?}, rust status {:?})",
                    step.method, step.path, php.status, rust.status
                ));
                continue;
            }
            _ => {}
        }

        let php_normalized = http::normalize(&php);
        let rust_normalized = http::normalize(&rust);

        let step_differences = http::compare(&php_normalized, &rust_normalized);
        for mut difference in step_differences {
            let original_path = difference["path"].as_str().unwrap_or_default().to_owned();
            if let Some(object) = difference.as_object_mut() {
                object.insert(
                    "path".to_owned(),
                    Value::String(format!("step[{index}]: {original_path}")),
                );
            }
            differences.push(difference);
        }

        if let Some(expected_status) = step.expect_status
            && rust.status != Some(expected_status)
        {
            differences.push(json!({
                "layer": "L1",
                "section": "status",
                "path": format!("step[{index}]: expect_status"),
                "expected": expected_status,
                "actual": rust.status,
            }));
        }
    }

    let ok = differences.is_empty() && transport_errors.is_empty();
    let mut result = json!({
        "case": case.name,
        "surface": case.surface,
        "ok": ok,
        "differences": differences,
    });

    if !transport_errors.is_empty() {
        result["error"] = Value::String(transport_errors.join("; "));
    }

    result
}

fn send(config: &Config, target: &Target, case: &Case, step: &crate::case::Step, _index: usize) -> Observation {
    let mut headers: Vec<(String, String)> = vec![
        ("Accept".to_owned(), "application/json".to_owned()),
        ("Accept-Encoding".to_owned(), "identity".to_owned()),
        ("X-SPA-Origin".to_owned(), "1".to_owned()),
        ("X-SPA-Locale".to_owned(), "en".to_owned()),
    ];
    headers.retain(|(name, _)| !step.without.iter().any(|skipped| skipped.eq_ignore_ascii_case(name)));
    // A step header wins over the default of the same name (case-insensitive).
    headers.retain(|(name, _)| !step.headers.iter().any(|(own, _)| own.eq_ignore_ascii_case(name)));
    headers.extend(step.headers.clone().into_iter().map(|(name, value)| {
        // `Bearer fixture:user` reads the token PHP issued for `user@example.com` from
        // `tools/parity/fixtures/{user,admin}.jwt`, so neither harness guesses a token format.
        let value = match value.strip_prefix("Bearer fixture:") {
            Some(name) => fixture_token(name)
                .map(|token| format!("Bearer {token}"))
                .unwrap_or(value),
            None => value,
        };

        (name, value)
    }));

    let mut path = step.path.clone();
    if !step.query.is_empty() {
        let query: Vec<String> = step
            .query
            .iter()
            .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
            .collect();
        path.push(if path.contains('?') { '&' } else { '?' });
        path.push_str(&query.join("&"));
    }

    let body: Option<(&str, Vec<u8>)> = if let Some(json) = &step.json {
        Some(("application/json", json.to_string().into_bytes()))
    } else {
        step.form.as_ref().map(|fields| {
            let encoded = fields
                .iter()
                .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
                .collect::<Vec<_>>()
                .join("&");
            ("application/x-www-form-urlencoded", encoded.into_bytes())
        })
    };

    // `auth: guest` sends no credential; anything else is a fixture key. Bearer
    // tokens are issued by a setup step and injected through the environment so
    // the harness never guesses a token format.
    let _ = case;

    let port = match target.backend {
        Backend::Php => config.php.port,
        Backend::Rust => config.rust.port,
    };

    http::execute(&target.host, port, &target.backend, &step.method, &path, &headers, body)
}

/// One fixture credential from `tools/parity/fixtures/{name}.jwt`, written by
/// `tools/parity/php-tokens.php` (the oracle's own issuer, so both backends answer it).
fn fixture_token(name: &str) -> Option<String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }

    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(format!("{name}.jwt"));
    std::fs::read_to_string(path).ok().map(|token| token.trim().to_owned())
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_the_baseline_cases() {
        let config = Config::default();
        let cases = load_cases(&config.cases).expect("cases load");
        assert!(cases.iter().any(|case| case.name == "secure-defaults"));
        assert!(
            cases.iter().all(|case| !case.steps.is_empty()),
            "every case needs at least one step"
        );
    }
}
