//! `UpdateCurrencyRequest` rules: two `sometimes|boolean` flags, nothing else writable.

use serde_json::Value;

use core_platform::identity::requests::FieldErrors;
use core_platform::settings::Incoming;

/// `$request->validated()`: the flags the body actually sent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateCurrency {
    pub is_active: Option<bool>,
    pub is_settlement: Option<bool>,
}

impl UpdateCurrency {
    /// `rules(): ['is_active' => ['sometimes', 'boolean'], 'is_settlement' => [...]]`.
    pub fn validate(input: &Incoming) -> Result<Self, FieldErrors> {
        let mut errors: Vec<(String, Vec<String>)> = Vec::new();
        let mut validated = Self::default();

        for field in ["is_active", "is_settlement"] {
            let value = match input.get(field) {
                Some(value) => value.clone(),
                None => continue,
            };

            match boolean(&value) {
                Some(flag) if field == "is_active" => validated.is_active = Some(flag),
                Some(flag) => validated.is_settlement = Some(flag),
                None => errors.push((field.to_owned(), vec![message("boolean", field)])),
            }
        }

        if errors.is_empty() {
            Ok(validated)
        } else {
            Err(FieldErrors::from_pairs(errors))
        }
    }
}

/// Laravel's `boolean` rule: `true`, `false`, `1`, `0`, `"1"`, `"0"`.
fn boolean(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(flag) => Some(*flag),
        Value::Number(number) => match number.as_i64() {
            Some(1) => Some(true),
            Some(0) => Some(false),
            _ => None,
        },
        Value::String(text) => match text.trim() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// `__('validation.boolean', ['attribute' => __('validation.attributes.'.$field)])`, which falls
/// back to the field's own name when the pack names no attribute.
fn message(rule: &str, field: &str) -> String {
    let locale = core_platform::localization::FALLBACK;
    let attribute = {
        let key = format!("validation.attributes.{field}");
        let name = core_platform::localization::get(locale, &key);
        if name == key { field.to_owned() } else { name }
    };

    core_platform::localization::get_with(locale, &format!("validation.{rule}"), &[(":attribute", attribute)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn both_flags_are_read_and_absent_fields_stay_unset() {
        let validated = UpdateCurrency::validate(&Incoming::Json(json!({
            "is_active": "0",
            "is_settlement": true,
        })))
        .expect("valid");

        assert_eq!(validated.is_active, Some(false));
        assert_eq!(validated.is_settlement, Some(true));

        let empty = UpdateCurrency::validate(&Incoming::Json(json!({}))).expect("valid");

        assert_eq!(empty, UpdateCurrency::default());
    }

    #[test]
    fn a_non_boolean_answers_the_boolean_rule() {
        let errors = UpdateCurrency::validate(&Incoming::Json(json!({ "is_active": "maybe" })))
            .expect_err("invalid");

        assert_eq!(errors.to_array()["is_active"].as_array().map(Vec::len), Some(1));
    }
}
