//! `App\Support\Presentation\MoneyPresenter`: `"IDR 1.234.567,89"` beside `1234567.89`.

/// `MoneyPresenter::formatted()`: the number in `locale`, prefixed by the currency code when
/// one is given. A missing or non-numeric amount has no companion at all.
pub fn formatted(amount: Option<&serde_json::Value>, currency: Option<&str>, locale: &str) -> Option<String> {
    let amount = numeric(amount?)?;
    let number = format_number(amount, locale);
    let code = currency.unwrap_or_default().trim();

    Some(if code.is_empty() {
        number
    } else {
        format!("{code} {number}")
    })
}

fn numeric(value: &serde_json::Value) -> Option<f64> {
    match value {
        // PHP's `is_numeric('')` is false, and an empty string arrives from a nullable column.
        serde_json::Value::String(text) if text.is_empty() => None,
        serde_json::Value::String(text) => text.trim().parse().ok(),
        serde_json::Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

fn format_number(amount: f64, locale: &str) -> String {
    // `number_format(-0.0, 2)` in PHP is `"0.00"`; Rust formats the sign bit as `"-0.00"`.
    let amount = if amount == 0.0 { 0.0 } else { amount };
    let digits = format!("{amount:.2}");
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits.as_str(), "00"));

    format!("{}{:0>2}", super::group(whole, locale), fraction)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn groups_by_locale_and_prefixes_the_code() {
        assert_eq!(
            formatted(Some(&json!(1234567.5)), Some("IDR"), "id").as_deref(),
            Some("IDR 1.234.567,50")
        );
        assert_eq!(
            formatted(Some(&json!("1234.5")), Some("USD"), "en").as_deref(),
            Some("USD 1,234.50")
        );
    }

    #[test]
    fn a_missing_amount_or_an_empty_string_has_no_companion() {
        assert_eq!(formatted(None, Some("IDR"), "id"), None);
        assert_eq!(formatted(Some(&json!("")), Some("IDR"), "id"), None);
        assert_eq!(formatted(Some(&json!("abc")), Some("IDR"), "id"), None);
    }

    #[test]
    fn a_missing_currency_leaves_the_number_alone() {
        assert_eq!(formatted(Some(&json!(10)), Some("  "), "en").as_deref(), Some("10.00"));
    }

    #[test]
    fn a_negative_zero_reads_as_zero() {
        assert_eq!(formatted(Some(&json!(-0.0)), Some("IDR"), "en").as_deref(), Some("IDR 0.00"));
        assert_eq!(formatted(Some(&json!(-0.0)), Some("IDR"), "id").as_deref(), Some("IDR 0,00"));
    }
}
