//! `App\Support\Presentation`: display-only companions next to a machine value.
//!
//! The SPA list formats a raw ISO instant, a raw amount with its currency, and a raw rate.
//! The raw value stays the machine contract; these helpers add the string a person reads, in
//! the request's locale, and PHP's `intl`-less fallback is what the port implements — the
//! only two locales that matter (`en`, `id`) differ in exactly the separators.
//!
//! | Rust | PHP |
//! | --- | --- |
//! | `presentation::date` | `DatePresenter` |
//! | `presentation::money` | `MoneyPresenter` |
//! | `presentation::fx` | `FxPresenter` |
//! | `presentation::bytes` | `BytePresenter` |

pub mod bytes;
pub mod date;
pub mod fx;
pub mod money;

/// Group a number the way the locale reads it: `1,234.56` in `en`, `1.234,56` in `id`.
pub(crate) fn group(digits: &str, locale: &str) -> String {
    let (sign, digits) = match digits.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", digits),
    };

    let (thousands, decimal) = match locale {
        "id" => ('.', ','),
        _ => (',', '.'),
    };

    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(thousands);
        }
        grouped.push(digit);
    }

    format!("{sign}{grouped}{decimal}")
}
