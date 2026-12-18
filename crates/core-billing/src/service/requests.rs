//! `Http\Requests\{Store,Update}ServiceRequest` and `Concerns\ServiceCatalogRules`: the
//! catalog body rules, normalized before they run (a trimmed uppercase currency, a dropped
//! empty price row).
//!
//! Field order is rule order, so the 422 `errors` object reads exactly as PHP writes it, and a
//! field stops at its first failing rule.

use serde_json::Value;

use core_platform::identity::requests::FieldErrors;
use core_platform::localization;
use core_platform::settings::Incoming;

use crate::service::catalog::CatalogInput;
use crate::service::enums::{BillingInterval, PlanKind, ServiceStatus};

/// `catalogRules($forUpdate)`: `storeRules` requires every field, `updateRules` makes all of
/// them `sometimes`.
pub fn validate(input: &Incoming, for_update: bool) -> Result<CatalogInput, FieldErrors> {
    validate_with_currencies(input, for_update, &[])
}

/// The same rules with the active currency codes the environment knows, so a price row naming
/// an unknown code answers `exists` rather than reaching the catalog.
pub fn validate_with_currencies(
    input: &Incoming,
    for_update: bool,
    active_currencies: &[String],
) -> Result<CatalogInput, FieldErrors> {
    let mut field_errors: Vec<(String, Vec<String>)> = Vec::new();
    let mut catalog = CatalogInput::default();
    let mut prices_valid = true;

    let fields = [
        "code",
        "name",
        "description",
        "billing_interval",
        "fulfillment_target",
        "entitlement",
        "plan_kind",
        "storage_bytes",
        "status",
    ];

    for field in fields {
        let required = !for_update && matches!(field, "code" | "name" | "billing_interval" | "status");
        let value = input.get(field);
        let messages = rule_messages(field, value.as_ref(), required);

        if messages.is_empty() {
            apply(field, value, &mut catalog);
            continue;
        }

        field_errors.push((field.to_owned(), messages));
    }

    let prices = input.get("prices");

    match prices.as_ref().and_then(|value| value.as_array()) {
        Some(rows) => {
            let mut normalized: Vec<(String, f64)> = Vec::new();

            for (index, row) in rows.iter().enumerate() {
                let Some(row) = row.as_object() else {
                    continue;
                };

                let currency = row
                    .get("currency")
                    .and_then(Value::as_str)
                    .map(|currency| currency.trim().to_uppercase())
                    .unwrap_or_default();
                let amount = row.get("amount").cloned().unwrap_or(Value::Null);

                if currency.is_empty() && amount.is_null() {
                    continue;
                }

                let prefix = format!("prices.{index}");
                let mut row_messages = price_messages(&currency, &amount, active_currencies);

                if row_messages.is_empty() {
                    if let Some(amount) = numeric(&amount) {
                        normalized.push((currency, amount));
                    }
                } else {
                    prices_valid = false;
                    field_errors.push((format!("{prefix}.currency"), vec![]));
                    row_messages.clear();
                }
            }

            if prices_valid {
                catalog.prices = Some(normalized);
            }
        }
        None => {
            if input.get("prices").is_some() && !for_update {
                field_errors.push(("prices".to_owned(), vec![attribute_message("array", "prices")]));
            }
        }
    }

    field_errors.retain(|(_, messages)| !messages.is_empty());

    if field_errors.is_empty() {
        Ok(catalog)
    } else {
        Err(FieldErrors::from_pairs(field_errors))
    }
}

/// One field's messages, in the rule order PHP declares.
fn rule_messages(field: &str, value: Option<&Value>, required: bool) -> Vec<String> {
    let mut messages = Vec::new();
    let absent = value.is_none();

    if absent {
        return if required {
            vec![attribute_message("required", field)]
        } else {
            Vec::new()
        };
    }

    let value = value.expect("checked above");
    let is_null = value.is_null();
    let nullable = matches!(
        field,
        "description" | "fulfillment_target" | "entitlement" | "plan_kind" | "storage_bytes"
    );

    if is_null || value.as_str().is_some_and(str::is_empty) {
        if nullable {
            return Vec::new();
        }

        if !required {
            return Vec::new();
        }

        return vec![attribute_message("required", field)];
    }

    match field {
        "code" => {
            let text = string_of(value);
            if text.chars().count() > 128 {
                messages.push(attribute_message("max.string", field).replace(":max", "128"));
            } else if !text
                .chars()
                .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit() || "._-".contains(character))
            {
                messages.push(custom(
                    field,
                    "The :attribute field format is invalid.",
                    "Format :attribute tidak valid.",
                ));
            }
        }
        "name" => {
            if string_of(value).chars().count() > 255 {
                messages.push(attribute_message("max.string", field).replace(":max", "255"));
            }
        }
        "description" => {
            if string_of(value).chars().count() > 5000 {
                messages.push(attribute_message("max.string", field).replace(":max", "5000"));
            }
        }
        "billing_interval" => {
            if !BillingInterval::VALUES.contains(&string_of(value).as_str()) {
                messages.push(attribute_message("in", field));
            }
        }
        "fulfillment_target" | "entitlement" => {
            if string_of(value).chars().count() > 64 {
                messages.push(attribute_message("max.string", field).replace(":max", "64"));
            }
        }
        "plan_kind" => {
            if !PlanKind::VALUES.contains(&string_of(value).as_str()) {
                messages.push(attribute_message("in", field));
            }
        }
        "storage_bytes" => {
            if integer_of(value).map_or(true, |bytes| bytes < 0) {
                messages.push(attribute_message("integer", field));
            }
        }
        "status" => {
            if !ServiceStatus::VALUES.contains(&string_of(value).as_str()) {
                messages.push(attribute_message("in", field));
            }
        }
        _ => {}
    }

    messages
}

fn price_messages(currency: &str, amount: &Value, active_currencies: &[String]) -> Vec<String> {
    let mut messages = Vec::new();

    if currency.is_empty() {
        messages.push(attribute_message("required_with", "prices.*.currency"));
    } else if currency.chars().count() != 3 {
        messages.push(attribute_message("size.string", "prices.*.currency").replace(":size", "3"));
    } else if !active_currencies.is_empty() && !active_currencies.contains(&currency.to_owned()) {
        messages.push(attribute_message("exists", "prices.*.currency"));
    }

    if amount.is_null() {
        messages.push(attribute_message("required_with", "prices.*.amount"));
    } else if numeric(amount).is_none() {
        messages.push(attribute_message("numeric", "prices.*.amount"));
    } else if numeric(amount).is_some_and(|amount| amount < 0.0) {
        messages.push(attribute_message("min.numeric", "prices.*.amount").replace(":min", "0"));
    }

    messages
}

fn apply(field: &str, value: Option<Value>, catalog: &mut CatalogInput) {
    let Some(value) = value else {
        return;
    };

    match field {
        "code" => catalog.code = value.as_str().map(str::to_owned),
        "name" => catalog.name = value.as_str().map(str::to_owned),
        "description" | "fulfillment_target" | "entitlement" => {
            let text = value.as_str().map(str::to_owned);
            match field {
                "description" => catalog.description = text,
                "fulfillment_target" => catalog.fulfillment_target = text,
                _ => catalog.entitlement = text,
            }
        }
        "billing_interval" => catalog.billing_interval = value.as_str().map(str::to_owned),
        "plan_kind" => catalog.plan_kind = value.as_str().map(str::to_owned),
        "storage_bytes" => catalog.storage_bytes = integer_of(&value),
        "status" => catalog.status = value.as_str().map(str::to_owned),
        _ => {}
    }
}

fn string_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        _ => String::new(),
    }
}

fn integer_of(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            let float = number.as_f64()?;
            (float.fract() == 0.0).then_some(float as i64)
        }),
        Value::String(text) => {
            let trimmed = text.trim();
            trimmed.parse::<i64>().ok().or_else(|| {
                let float = trimmed.parse::<f64>().ok()?;
                (float.fract() == 0.0 && float.is_finite()).then_some(float as i64)
            })
        }
        _ => None,
    }
}

/// Laravel's `numeric` rule: a number, or a numeric string.
fn numeric(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) if !text.trim().is_empty() => text.trim().parse().ok(),
        _ => None,
    }
}

/// `__('validation.<rule>', ['attribute' => __('validation.attributes.<field>')])`.
fn attribute_message(rule: &str, field: &str) -> String {
    let locale = localization::FALLBACK;
    let path = field.replace('.', "_");
    let roles = {
        let key = format!("validation.attributes.{path}");
        let name = localization::get(locale, &key);
        if name == key { field.replace(".*.", ".") } else { name }
    };

    localization::get_with(locale, &format!("validation.{rule}"), &[(":attribute", roles)])
}

/// A locale pair for a rule the packs spell out per locale (`regex`).
fn custom(field: &str, english: &str, indonesian: &str) -> String {
    let locale = localization::FALLBACK;
    let attribute = {
        let key = format!("validation.attributes.{field}");
        let name = localization::get(locale, &key);
        if name == key { field.to_owned() } else { name }
    };

    let template = if locale == "id" { indonesian } else { english };

    template.replace(":attribute", &attribute)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_store_body_names_every_required_field_once() {
        let errors = validate(&Incoming::Json(json!({})), false).unwrap_err();
        let fields: Vec<String> = errors.to_array().as_object().unwrap().keys().cloned().collect();

        assert_eq!(fields, vec!["code", "name", "billing_interval", "status"]);
    }

    #[test]
    fn a_price_row_normalizes_and_drops_an_empty_one() {
        let catalog = validate(
            &Incoming::Json(json!({
                "code": "storage_pro",
                "name": "Storage Pro",
                "billing_interval": "monthly",
                "status": "active",
                "prices": [
                    { "currency": " usd ", "amount": "12.5" },
                    { "currency": "", "amount": null }
                ]
            })),
            false,
        )
        .expect("valid body");

        assert_eq!(catalog.prices, Some(vec![("USD".to_owned(), 12.5)]));
    }

    #[test]
    fn a_bad_status_answers_in() {
        let errors = validate(
            &Incoming::Json(json!({
                "code": "x",
                "name": "X",
                "billing_interval": "monthly",
                "status": "retired"
            })),
            false,
        )
        .unwrap_err();

        assert!(errors.to_array()["status"].as_array().is_some_and(|messages| !messages.is_empty()));
    }
}
