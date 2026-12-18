//! `Http\Requests\{IndexPaymentGatewayRequest,StorePaymentGatewayRequest,UpdatePaymentGatewayRequest}`
//! in the oracle's rule order.
//!
//! The rule set mirrors Laravel's `PaymentGatewayRules` trait:
//!
//! - `StorePaymentGatewayRequest`: `name` (`required|string|max:64|unique:payment_gateways,name`),
//!   `display_name` (`required|string|max:255`), `is_active` (`sometimes|boolean`), `priority`
//!   (`sometimes|integer|min:0`).
//! - `UpdatePaymentGatewayRequest`: every field is `sometimes`, and `name` is unique ignoring the
//!   bound row.
//! - `IndexPaymentGatewayRequest`: `display_mode` (`in:query`), `page`, `per_page`, `search`.

use serde_json::Value;

use core_platform::identity::requests::FieldErrors;
use core_platform::localization;
use core_platform::settings::{Incoming, is_boolean, is_integer};

/// `IndexPaymentGatewayRequest`: `display_mode`, `page`, `per_page`, `search`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexPaymentGateway {
    pub display_mode: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub search: Option<String>,
}

impl IndexPaymentGateway {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        errors.one_of(input, "display_mode", &["query"], locale);
        errors.integer(input, "page", Some(1), None, locale);
        errors.integer(input, "per_page", Some(1), Some(100), locale);
        errors.bounded_string(input, "search", 255, locale);

        errors.finish()?;

        Ok(Self {
            display_mode: text(input, "display_mode"),
            page: integer(input, "page"),
            per_page: integer(input, "per_page"),
            search: text(input, "search"),
        })
    }

    /// `wantsQueryPaging()`: `page`, `per_page`, or a filled `search`.
    pub fn wants_query_paging(&self) -> bool {
        self.page.is_some()
            || self.per_page.is_some()
            || self.search.as_deref().is_some_and(|search| !search.trim().is_empty())
    }

    /// The `ListQuery` the in-memory paginator reads.
    pub fn list_query(&self) -> core_platform::support::pagination::ListQuery {
        core_platform::support::pagination::ListQuery::new(self.search.clone(), self.per_page, self.page)
    }
}

/// `StorePaymentGatewayRequest`: `name`, `display_name`, `is_active`, `priority`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StorePaymentGateway {
    pub name: String,
    pub display_name: String,
    pub is_active: Option<bool>,
    pub priority: Option<i64>,
}

impl StorePaymentGateway {
    pub async fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        let name = errors.required_string(input, "name", 64, locale);
        let display_name = errors.required_string(input, "display_name", 255, locale);
        let is_active = errors.optional_boolean(input, "is_active", locale);
        let priority = errors.optional_integer(input, "priority", Some(0), None, locale);

        if let Some(value) = name.as_deref()
            && !value.is_empty()
            && exists_gateway_name(value).await
        {
            errors.add("name", message(locale, "validation.unique", "name"));
        }

        errors.finish()?;

        Ok(Self {
            name: name.unwrap_or_default(),
            display_name: display_name.unwrap_or_default(),
            is_active,
            priority,
        })
    }
}

/// `UpdatePaymentGatewayRequest`: every field is `sometimes`, and `name` ignores the bound row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdatePaymentGateway {
    pub name: Option<String>,
    pub display_name: Option<String>,
    pub is_active: Option<bool>,
    pub priority: Option<i64>,
}

impl UpdatePaymentGateway {
    pub async fn validate(input: &Incoming, locale: &str, ignore_id: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        let name = errors.optional_string(input, "name", 64, locale);
        let display_name = errors.optional_string(input, "display_name", 255, locale);
        let is_active = errors.optional_boolean(input, "is_active", locale);
        let priority = errors.optional_integer(input, "priority", Some(0), None, locale);

        if let Some(value) = name.as_deref()
            && !value.is_empty()
            && exists_gateway_name_except(value, ignore_id).await
        {
            errors.add("name", message(locale, "validation.unique", "name"));
        }

        errors.finish()?;

        Ok(Self {
            name,
            display_name,
            is_active,
            priority,
        })
    }
}

async fn exists_gateway_name(name: &str) -> bool {
    laravel::db::table("payment_gateways")
        .select(["id"])
        .filter(laravel::db::col("name").eq(name))
        .exists()
        .await
        .unwrap_or(false)
}

async fn exists_gateway_name_except(name: &str, ignore_id: &str) -> bool {
    laravel::db::table("payment_gateways")
        .select(["id"])
        .filter(laravel::db::col("name").eq(name) & laravel::db::col("id").ne(ignore_id))
        .exists()
        .await
        .unwrap_or(false)
}

#[derive(Default)]
struct Errors(Vec<(String, Vec<String>)>);

impl Errors {
    fn add(&mut self, field: &str, message: String) {
        match self.0.iter_mut().find(|(name, _)| name == field) {
            Some((_, messages)) => messages.push(message),
            None => self.0.push((field.to_owned(), vec![message])),
        }
    }

    fn finish(self) -> Result<(), FieldErrors> {
        if self.0.is_empty() {
            return Ok(());
        }

        Err(FieldErrors::from_pairs(self.0))
    }

    fn required_string(&mut self, input: &Incoming, field: &str, max: usize, locale: &str) -> Option<String> {
        let value = input.get(field);
        if is_absent_value(value.as_ref()) {
            self.add(field, message(locale, "validation.required", field));

            return None;
        }
        let Some(text) = text_value(value.as_ref().expect("checked above")) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if text.chars().count() > max {
            self.add(
                field,
                localization::get_with(locale, "validation.max.string", &[
                    (":attribute", attribute(field, locale)),
                    (":max", max.to_string()),
                ]),
            );

            return None;
        }

        Some(text)
    }

    /// `sometimes|string|max:`; a null fails `string`.
    fn optional_string(&mut self, input: &Incoming, field: &str, max: usize, locale: &str) -> Option<String> {
        input.get(field)?;
        self.required_string(input, field, max, locale)
    }

    /// `sometimes|boolean`: absent stays absent; a null or non-boolean fails.
    fn optional_boolean(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<bool> {
        let value = input.get(field)?;
        if !is_boolean(&value) {
            self.add(field, message(locale, "validation.boolean", field));

            return None;
        }

        Some(boolean_value(&value))
    }

    /// `sometimes|integer|min:|max:`.
    fn optional_integer(
        &mut self,
        input: &Incoming,
        field: &str,
        min: Option<i64>,
        max: Option<i64>,
        locale: &str,
    ) -> Option<i64> {
        let value = input.get(field)?;
        if !is_integer(&value) {
            self.add(field, message(locale, "validation.integer", field));

            return None;
        }
        let Some(number) = integer_from(&value) else {
            return None;
        };

        if let Some(min) = min
            && number < min
        {
            self.add(
                field,
                localization::get_with(locale, "validation.min.numeric", &[
                    (":attribute", attribute(field, locale)),
                    (":min", min.to_string()),
                ]),
            );

            return None;
        }
        if let Some(max) = max
            && number > max
        {
            self.add(
                field,
                localization::get_with(locale, "validation.max.numeric", &[
                    (":attribute", attribute(field, locale)),
                    (":max", max.to_string()),
                ]),
            );

            return None;
        }

        Some(number)
    }

    fn integer(&mut self, input: &Incoming, field: &str, min: Option<i64>, max: Option<i64>, locale: &str) -> Option<i64> {
        self.optional_integer(input, field, min, max, locale)
    }

    /// `sometimes|string|in:...`.
    fn one_of(&mut self, input: &Incoming, field: &str, allowed: &[&str], locale: &str) -> Option<String> {
        let value = input.get(field)?;
        let Some(text) = text_value(&value) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if !allowed.contains(&text.as_str()) {
            self.add(field, message(locale, "validation.in", field));

            return None;
        }

        Some(text)
    }

    fn bounded_string(&mut self, input: &Incoming, field: &str, max: usize, locale: &str) {
        let Some(value) = input.get(field) else {
            return;
        };
        if value.is_null() {
            return;
        }
        let Some(text) = text_value(&value) else {
            self.add(field, message(locale, "validation.string", field));

            return;
        };
        if text.chars().count() > max {
            self.add(
                field,
                localization::get_with(locale, "validation.max.string", &[
                    (":attribute", attribute(field, locale)),
                    (":max", max.to_string()),
                ]),
            );
        }
    }
}

fn is_absent_value(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.trim().is_empty(),
        _ => false,
    }
}

fn boolean_value(value: &Value) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_i64() == Some(1),
        Value::String(text) => text == "1",
        _ => false,
    }
}

fn text(input: &Incoming, field: &str) -> Option<String> {
    input.get(field).and_then(|value| text_value(&value))
}

fn text_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn integer(input: &Incoming, field: &str) -> Option<i64> {
    input.get(field).and_then(|value| integer_from(&value))
}

fn integer_from(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            let float = number.as_f64()?;
            (float.fract() == 0.0).then_some(float as i64)
        }),
        Value::String(text) if is_integer(value) => text.trim().parse().ok(),
        _ => None,
    }
}

fn attribute(field: &str, locale: &str) -> String {
    let key = format!("validation.attributes.{field}");
    let name = localization::get(locale, &key);

    if name != key {
        return name;
    }

    if field.contains('.') {
        return field.to_owned();
    }

    field.replace('_', " ")
}

fn message(locale: &str, key: &str, field: &str) -> String {
    localization::get_with(locale, key, &[(":attribute", attribute(field, locale))])
}
