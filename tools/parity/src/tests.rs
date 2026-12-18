use crate::normalize::Normalizer;
use serde_json::Value;
use std::path::PathBuf;

fn spec_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("normalize/spec.json")
}

fn fixtures_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/normalize/observations.json")
}

fn observations() -> Vec<(String, Value)> {
    let raw = std::fs::read_to_string(fixtures_path()).expect("fixtures read");
    let parsed: Value = serde_json::from_str(&raw).expect("fixtures json");
    parsed["observations"]
        .as_array()
        .expect("observations array")
        .iter()
        .map(|o| (o["name"].as_str().unwrap_or_default().to_owned(), o["payload"].clone()))
        .collect()
}

#[test]
fn normalizes_every_observation() {
    for (name, payload) in observations() {
        let mut normalizer = Normalizer::from_spec_file(&spec_path()).expect("spec");
        let out = normalizer.apply_owned(payload);
        assert!(out.is_object(), "observation {name} did not normalize to an object");
    }
}

/// The `normalize-parity` gate: both implementations must agree byte-for-byte.
///
/// If they disagree, a differential failure could be a normalization artefact
/// instead of a real backend divergence, which would make every other parity
/// result untrustworthy.
#[test]
fn matches_the_php_implementation_byte_for_byte() {
    let php_script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("normalize/php.php");
    assert!(
        php_script.exists(),
        "normalize-parity needs {}; the gate must never be skipped",
        php_script.display()
    );

    for (name, payload) in observations() {
        let mut normalizer = Normalizer::from_spec_file(&spec_path()).expect("spec");
        let normalized = normalizer.apply_owned(payload.clone());
        let rust = normalizer.render(&normalized);
        let php = php_normalize(&php_script, &payload);
        assert_eq!(
            php.trim(),
            rust.trim(),
            "normalizer implementations diverge on observation `{name}`"
        );
    }
}

fn php_normalize(script: &std::path::Path, payload: &Value) -> String {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new("php")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("php must be on PATH for the normalize-parity gate");

    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(payload.to_string().as_bytes())
        .expect("write payload");

    let output = child.wait_with_output().expect("php output");
    assert!(
        output.status.success(),
        "php normalizer failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}
