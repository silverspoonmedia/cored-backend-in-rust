//! `App\Support\Presentation\BytePresenter`: `"1.5 MB"` beside the raw byte count.
//!
//! Binary units (1024), one decimal above a kilobyte, and `0 B` for an empty file — what a
//! storage list reads, with the raw integer kept for the machine.

pub fn human(value: Option<&serde_json::Value>) -> Option<String> {
    let bytes = numeric(value?)?;
    let bytes = bytes.max(0.0);

    if bytes < 1.0 {
        return Some("0 B".to_owned());
    }
    if bytes < 1024.0 {
        return Some(format!("{bytes:.0} B"));
    }
    if bytes < 1024.0 * 1024.0 {
        return Some(format!("{:.1} KB", bytes / 1024.0));
    }
    if bytes < 1024.0 * 1024.0 * 1024.0 {
        return Some(format!("{:.1} MB", bytes / (1024.0 * 1024.0)));
    }

    Some(format!("{:.1} GB", bytes / (1024.0 * 1024.0 * 1024.0)))
}

fn numeric(value: &serde_json::Value) -> Option<f64> {
    match value {
        // PHP's `is_numeric('')` is false, and a nullable column arrives as `""`.
        serde_json::Value::String(text) if text.is_empty() => None,
        serde_json::Value::String(text) => text.trim().parse().ok(),
        serde_json::Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_the_largest_unit_as_php_does() {
        assert_eq!(human(Some(&json!(0))).as_deref(), Some("0 B"));
        assert_eq!(human(Some(&json!(512))).as_deref(), Some("512 B"));
        assert_eq!(human(Some(&json!(1536))).as_deref(), Some("1.5 KB"));
        assert_eq!(human(Some(&json!(5 * 1024 * 1024))).as_deref(), Some("5.0 MB"));
        assert_eq!(
            human(Some(&json!(3 * 1024 * 1024 * 1024u64))).as_deref(),
            Some("3.0 GB")
        );
    }

    #[test]
    fn missing_values_have_no_companion() {
        assert_eq!(human(None), None);
        assert_eq!(human(Some(&json!(""))), None);
        assert_eq!(human(Some(&json!(-5))).as_deref(), Some("0 B"));
    }
}
