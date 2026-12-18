//! `App\Support\Presentation\FxPresenter`: `"1 USD = 16.250 IDR"` beside the raw rate.

/// `FxPresenter::formattedRate()`: up to eight decimals, trailing zeros trimmed.
pub fn formatted_rate(rate: Option<&serde_json::Value>, locale: &str) -> Option<String> {
    let value = numeric(rate?)?;
    let digits = format!("{value:.8}");
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits.as_str(), ""));

    let mut text = super::group(whole, locale);
    let separator = fraction_separator(locale);
    let fraction = fraction.trim_end_matches('0');
    if !fraction.is_empty() {
        text.push_str(fraction);
    }

    // `group` ends with the decimal separator; a whole number carries none.
    Some(text.trim_end_matches(separator).to_owned())
}

/// `FxPresenter::label()`: `1 USD = 1 IDR` for a self-pair, `1 USD = <rate> IDR` otherwise.
pub fn label(rate: Option<&serde_json::Value>, from: Option<&str>, to: Option<&str>, locale: &str) -> Option<String> {
    let formatted = formatted_rate(rate, locale);
    let from = from.unwrap_or_default().trim().to_uppercase();
    let to = to.unwrap_or_default().trim().to_uppercase();

    let formatted = formatted?;
    if from.is_empty() || to.is_empty() {
        return Some(formatted);
    }
    if from == to {
        return Some(format!("1 {from} = 1 {to}"));
    }

    Some(format!("1 {from} = {formatted} {to}"))
}

fn numeric(value: &serde_json::Value) -> Option<f64> {
    match value {
        serde_json::Value::String(text) if text.is_empty() => None,
        serde_json::Value::String(text) => text.trim().parse().ok(),
        serde_json::Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

fn fraction_separator(locale: &str) -> char {
    match locale {
        "id" => ',',
        _ => '.',
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn trims_trailing_zeros_but_keeps_the_grouping() {
        assert_eq!(formatted_rate(Some(&json!(16250.0)), "id").as_deref(), Some("16.250"));
        assert_eq!(formatted_rate(Some(&json!(16250.5)), "en").as_deref(), Some("16,250.5"));
        assert_eq!(
            formatted_rate(Some(&json!(0.00012345)), "en").as_deref(),
            Some("0.00012345")
        );
    }

    #[test]
    fn labels_self_pairs_once() {
        assert_eq!(
            label(Some(&json!(16250)), Some("usd"), Some("IDR"), "en").as_deref(),
            Some("1 USD = 16,250 IDR")
        );
        assert_eq!(
            label(Some(&json!(1)), Some("IDR"), Some("IDR"), "en").as_deref(),
            Some("1 IDR = 1 IDR")
        );
    }
}
