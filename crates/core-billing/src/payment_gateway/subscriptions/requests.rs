//! `Http\Requests\{IndexSubscriptionRequest,StoreSubscriptionRequest,UpdateSubscriptionRequest}`,
//! in the oracle's rule order.
//!
//! The index reads `display_mode` (`query`), `page`, `per_page`, and `search`, the same list
//! contract as the invoice list: a flat `T[]` until the query carries `page`, `per_page`, or a
//! filled `search`. The two body requests share `SubscriptionRules`, and field order is rule
//! order, so the 422 `errors` object reads exactly as PHP writes it; a field stops at its first
//! failing rule.
//!
//! The update rules drop `payment_gateway_id` and gain `cancelled_at` and
//! `cancellation_reason`; every other field is `sometimes`, so a partial body is valid.

use serde_json::Value;

use core_platform::identity::requests::{FieldErrors, is_uuid as is_uuid_string};
use core_platform::localization;
use core_platform::settings::{Incoming, is_boolean, is_integer, is_numeric};

use crate::payment_gateway::enums::{BillingCycle, SubscriptionStatus};

/// `IndexSubscriptionRequest`: `display_mode`, `page`, `per_page`, `search`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexSubscription {
    pub display_mode: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub search: Option<String>,
}

impl IndexSubscription {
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

/// `StoreSubscriptionRequest`: the validated store body, only the fields the request carried.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoreSubscription {
    pub subscriber_name: Option<String>,
    pub subscriber_email: Option<String>,
    pub subscriber_phone: Option<String>,
    pub plan_name: Option<String>,
    pub plan_description: Option<String>,
    pub billing_cycle: Option<BillingCycle>,
    pub amount: Option<f64>,
    pub currency: Option<String>,
    pub status: Option<SubscriptionStatus>,
    pub trial_ends_at: Option<String>,
    pub started_at: Option<String>,
    pub expires_at: Option<String>,
    pub auto_renew: Option<bool>,
    pub payment_gateway_id: Option<String>,
    pub metadata: Option<Value>,
}

impl StoreSubscription {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        let subscriber_name = errors.required_string(input, "subscriber_name", 255, locale);
        let subscriber_email = errors.required_email(input, "subscriber_email", locale);
        let subscriber_phone = errors.nullable_string(input, "subscriber_phone", 32, locale);
        let plan_name = errors.required_string(input, "plan_name", 255, locale);
        let plan_description = errors.nullable_unbounded_string(input, "plan_description", locale);
        let billing_cycle = errors.required_enum(input, "billing_cycle", &BillingCycle::VALUES, locale);
        let amount = errors.required_numeric(input, "amount", locale);
        let currency = errors.nullable_size_string(input, "currency", 3, locale);
        let status = errors.nullable_enum(input, "status", &SubscriptionStatus::VALUES, locale);
        let trial_ends_at = errors.nullable_date(input, "trial_ends_at", locale);
        let started_at = errors.nullable_date(input, "started_at", locale);
        let expires_at = errors.nullable_date(input, "expires_at", locale);
        let auto_renew = errors.optional_boolean(input, "auto_renew", locale);
        let payment_gateway_id = errors.nullable_gateway(input, "payment_gateway_id", locale);
        let metadata = errors.optional_metadata(input, "metadata", locale);

        errors.finish()?;

        Ok(Self {
            subscriber_name,
            subscriber_email,
            subscriber_phone,
            plan_name,
            plan_description,
            billing_cycle: billing_cycle.and_then(|value| BillingCycle::parse(&value)),
            amount,
            currency,
            status: status.and_then(|value| SubscriptionStatus::parse(&value)),
            trial_ends_at,
            started_at,
            expires_at,
            auto_renew,
            payment_gateway_id,
            metadata,
        })
    }
}

/// `UpdateSubscriptionRequest`: every field is `sometimes`, and the cancel pair replaces the
/// gateway id of the store rules.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateSubscription {
    pub subscriber_name: Option<String>,
    pub subscriber_email: Option<String>,
    pub subscriber_phone: Option<String>,
    pub plan_name: Option<String>,
    pub plan_description: Option<String>,
    pub billing_cycle: Option<BillingCycle>,
    pub amount: Option<f64>,
    pub currency: Option<String>,
    pub status: Option<SubscriptionStatus>,
    pub trial_ends_at: Option<String>,
    pub started_at: Option<String>,
    pub expires_at: Option<String>,
    pub auto_renew: Option<bool>,
    pub cancelled_at: Option<String>,
    pub cancellation_reason: Option<String>,
    pub metadata: Option<Value>,
}

impl UpdateSubscription {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        let subscriber_name = errors.optional_string(input, "subscriber_name", 255, locale);
        let subscriber_email = errors.optional_email(input, "subscriber_email", locale);
        let subscriber_phone = errors.nullable_string(input, "subscriber_phone", 32, locale);
        let plan_name = errors.optional_string(input, "plan_name", 255, locale);
        let plan_description = errors.nullable_unbounded_string(input, "plan_description", locale);
        let billing_cycle = errors.optional_enum(input, "billing_cycle", &BillingCycle::VALUES, locale);
        let amount = errors.optional_numeric(input, "amount", locale);
        let currency = errors.nullable_size_string(input, "currency", 3, locale);
        let status = errors.nullable_enum(input, "status", &SubscriptionStatus::VALUES, locale);
        let trial_ends_at = errors.nullable_date(input, "trial_ends_at", locale);
        let started_at = errors.nullable_date(input, "started_at", locale);
        let expires_at = errors.nullable_date(input, "expires_at", locale);
        let auto_renew = errors.optional_boolean(input, "auto_renew", locale);
        let cancelled_at = errors.nullable_date(input, "cancelled_at", locale);
        let cancellation_reason = errors.nullable_unbounded_string(input, "cancellation_reason", locale);
        let metadata = errors.optional_metadata(input, "metadata", locale);

        errors.finish()?;

        Ok(Self {
            subscriber_name,
            subscriber_email,
            subscriber_phone,
            plan_name,
            plan_description,
            billing_cycle: billing_cycle.and_then(|value| BillingCycle::parse(&value)),
            amount,
            currency,
            status: status.and_then(|value| SubscriptionStatus::parse(&value)),
            trial_ends_at,
            started_at,
            expires_at,
            auto_renew,
            cancelled_at,
            cancellation_reason,
            metadata,
        })
    }
}

/// The `errors` object being built, in rule order.
#[derive(Default)]
struct Errors(Vec<(String, Vec<String>)>);

impl Errors {
    fn add(&mut self, field: &str, message: String) {
        match self.0.iter_mut().find(|(name, _)| name == field) {
            Some((_, messages)) => messages.push(message),
            None => self.0.push((field.to_owned(), vec![message])),
        }
    }

    fn finish(&self) -> Result<(), FieldErrors> {
        if self.0.is_empty() {
            return Ok(());
        }

        Err(FieldErrors::from_pairs(self.0.clone()))
    }

    fn required_string(&mut self, input: &Incoming, field: &str, max: usize, locale: &str) -> Option<String> {
        let value = input.get(field);
        if is_absent_value(value.as_ref()) {
            self.add(field, message(locale, "validation.required", field));

            return None;
        }
        let Some(text) = text(input, field) else {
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

    fn required_email(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<String> {
        let value = input.get(field);
        if is_absent_value(value.as_ref()) {
            self.add(field, message(locale, "validation.required", field));

            return None;
        }
        let Some(text) = text(input, field) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if !looks_like_email(&text) {
            self.add(field, message(locale, "validation.email", field));

            return None;
        }
        if text.chars().count() > 255 {
            self.add(
                field,
                localization::get_with(locale, "validation.max.string", &[
                    (":attribute", attribute(field, locale)),
                    (":max", "255".to_owned()),
                ]),
            );

            return None;
        }

        Some(text)
    }

    fn nullable_string(&mut self, input: &Incoming, field: &str, max: usize, locale: &str) -> Option<String> {
        if self.is_absent(input, field) {
            return None;
        }
        let Some(value) = text(input, field) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if value.chars().count() > max {
            self.add(
                field,
                localization::get_with(locale, "validation.max.string", &[
                    (":attribute", attribute(field, locale)),
                    (":max", max.to_string()),
                ]),
            );

            return None;
        }

        Some(value)
    }

    fn nullable_unbounded_string(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<String> {
        if self.is_absent(input, field) {
            return None;
        }

        match text(input, field) {
            Some(value) => Some(value),
            None => {
                self.add(field, message(locale, "validation.string", field));

                None
            }
        }
    }

    fn required_enum(&mut self, input: &Incoming, field: &str, allowed: &[&str], locale: &str) -> Option<String> {
        let value = input.get(field);
        if is_absent_value(value.as_ref()) {
            self.add(field, message(locale, "validation.required", field));

            return None;
        }
        let Some(text) = text(input, field) else {
            self.add(field, message(locale, "validation.enum", field));

            return None;
        };
        if !allowed.contains(&text.as_str()) {
            self.add(field, message(locale, "validation.enum", field));

            return None;
        }

        Some(text)
    }

    fn required_numeric(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<f64> {
        let value = input.get(field);
        if is_absent_value(value.as_ref()) {
            self.add(field, message(locale, "validation.required", field));

            return None;
        }
        let Some(number) = value.as_ref().and_then(numeric) else {
            self.add(field, message(locale, "validation.numeric", field));

            return None;
        };
        if number < 0.0 {
            self.add(
                field,
                localization::get_with(locale, "validation.min.numeric", &[
                    (":attribute", attribute(field, locale)),
                    (":min", "0".to_owned()),
                ]),
            );

            return None;
        }

        Some(number)
    }

    fn optional_string(&mut self, input: &Incoming, field: &str, max: usize, locale: &str) -> Option<String> {
        input.get(field)?;
        self.required_string(input, field, max, locale)
    }

    fn optional_email(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<String> {
        input.get(field)?;
        self.required_email(input, field, locale)
    }

    fn optional_enum(&mut self, input: &Incoming, field: &str, allowed: &[&str], locale: &str) -> Option<String> {
        input.get(field)?;
        self.required_enum(input, field, allowed, locale)
    }

    fn optional_numeric(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<f64> {
        input.get(field)?;
        self.required_numeric(input, field, locale)
    }

    /// `sometimes|string|size:3`: a missing key is absent; a null or non-string fails `string`.
    fn nullable_size_string(&mut self, input: &Incoming, field: &str, size: usize, locale: &str) -> Option<String> {
        let value = input.get(field)?;
        let Some(text) = text_value(&value) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if text.chars().count() != size {
            self.add(
                field,
                localization::get_with(locale, "validation.size.string", &[
                    (":attribute", attribute(field, locale)),
                    (":size", size.to_string()),
                ]),
            );

            return None;
        }

        Some(text)
    }

    fn nullable_enum(&mut self, input: &Incoming, field: &str, allowed: &[&str], locale: &str) -> Option<String> {
        let value = input.get(field)?;
        let Some(text) = text_value(&value) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if !allowed.contains(&text.as_str()) {
            self.add(field, message(locale, "validation.enum", field));

            return None;
        }

        Some(text)
    }

    /// `sometimes|nullable|date`: absent or blank is "no date"; a non-calendar string fails.
    fn nullable_date(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<String> {
        let value = input.get(field)?;
        if is_absent_value(Some(&value)) {
            return None;
        }
        let Some(text) = text_value(&value) else {
            self.add(field, message(locale, "validation.date", field));

            return None;
        };
        if calendar_day(&text).is_none() {
            self.add(field, message(locale, "validation.date", field));

            return None;
        }

        Some(text)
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

    /// `sometimes|uuid|exists:payment_gateways,id`: absent is absent, and `null` fails `uuid`.
    fn nullable_gateway(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<String> {
        let value = input.get(field)?;
        let candidate = text_value(&value).unwrap_or_default();
        if !is_uuid_string(&candidate) {
            self.add(field, message(locale, "validation.uuid", field));

            return None;
        }

        Some(candidate)
    }

    fn optional_metadata(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<Value> {
        let value = input.get(field)?;
        if !value.is_array() && !value.is_object() {
            self.add(field, message(locale, "validation.array", field));

            return None;
        }

        Some(value)
    }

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

    fn integer(&mut self, input: &Incoming, field: &str, min: Option<i64>, max: Option<i64>, locale: &str) -> Option<i64> {
        let value = input.get(field)?;
        let Some(number) = integer_from(&value) else {
            self.add(field, message(locale, "validation.integer", field));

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

    fn bounded_string(&mut self, input: &Incoming, field: &str, max: usize, locale: &str) -> Option<String> {
        if self.is_absent(input, field) {
            return None;
        }
        let Some(value) = text(input, field) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if value.chars().count() > max {
            self.add(
                field,
                localization::get_with(locale, "validation.max.string", &[
                    (":attribute", attribute(field, locale)),
                    (":max", max.to_string()),
                ]),
            );

            return None;
        }

        Some(value)
    }

    fn is_absent(&self, input: &Incoming, field: &str) -> bool {
        input.get(field).is_none_or(|value| is_absent_value(Some(&value)))
    }
}

fn is_absent_value(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.trim().is_empty(),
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

fn numeric(value: &Value) -> Option<f64> {
    if !is_numeric(value) {
        return None;
    }

    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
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

/// `filter_var($value, FILTER_VALIDATE_EMAIL)`: one `@`, a non-empty local part without spaces,
/// and a domain with at least one dot and no leading or trailing dot.
fn looks_like_email(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return false;
    }
    if local.trim().is_empty() || local.contains(char::is_whitespace) || domain.contains(char::is_whitespace) {
        return false;
    }

    !domain.starts_with('.') && !domain.ends_with('.') && domain.contains('.') && !domain.contains("..")
}

/// `Carbon::parse($value)` to the calendar day it names, `YYYY-MM-DD`.
fn calendar_day(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let date = trimmed.split(['T', ' ']).next().unwrap_or(trimmed);
    let mut parts = date.split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u32>().ok()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    Some(format!("{year:04}-{month:02}-{day:02}"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input(value: Value) -> Incoming {
        Incoming::Json(value)
    }

    #[test]
    fn the_index_reads_the_same_list_contract_as_invoices() {
        let request = IndexSubscription::validate(&input(json!({ "display_mode": "query", "page": "2" })), "en")
            .expect("valid");
        assert_eq!(request.display_mode.as_deref(), Some("query"));
        assert_eq!(request.page, Some(2));
        assert!(request.wants_query_paging());

        let errors = IndexSubscription::validate(&input(json!({ "display_mode": "full" })), "en").unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "display_mode": ["The selected display mode is invalid."] })
        );
    }

    #[test]
    fn an_empty_store_body_names_every_required_field_in_order() {
        let errors = StoreSubscription::validate(&input(json!({})), "en").unwrap_err();
        let fields: Vec<String> = errors.to_array().as_object().unwrap().keys().cloned().collect();

        assert_eq!(
            fields,
            vec!["subscriber_name", "subscriber_email", "plan_name", "billing_cycle", "amount"]
        );
    }

    #[test]
    fn a_store_body_answers_each_failing_rule_once() {
        let errors = StoreSubscription::validate(
            &input(json!({
                "subscriber_name": "",
                "subscriber_email": "not-an-email",
                "plan_name": "",
                "billing_cycle": "hourly",
                "amount": -3,
                "currency": "IDRX",
                "status": "sleeping",
                "trial_ends_at": "nope",
                "started_at": "nope",
                "expires_at": "nope",
                "auto_renew": "maybe",
                "payment_gateway_id": "abc",
                "metadata": "x"
            })),
            "en",
        )
        .unwrap_err();
        let presented = errors.to_array();

        assert_eq!(presented["subscriber_email"], json!(["The subscriber email field must be a valid email address."]));
        assert_eq!(presented["billing_cycle"], json!(["The selected billing cycle is invalid."]));
        assert_eq!(presented["amount"], json!(["The amount field must be at least 0."]));
        assert_eq!(presented["currency"], json!(["The currency field must be 3 characters."]));
        assert_eq!(presented["status"], json!(["The selected status is invalid."]));
        assert_eq!(presented["auto_renew"], json!(["The auto renew field must be true or false."]));
        assert_eq!(presented["payment_gateway_id"], json!(["The payment gateway id field must be a valid UUID."]));
        assert_eq!(presented["metadata"], json!(["The metadata field must be an array."]));
    }

    #[test]
    fn an_update_body_is_partial_and_drops_the_gateway_id() {
        let request = UpdateSubscription::validate(&input(json!({ "plan_name": "Renamed", "status": "active" })), "en")
            .expect("valid");
        assert_eq!(request.plan_name.as_deref(), Some("Renamed"));
        assert_eq!(request.status, Some(SubscriptionStatus::Active));
        assert_eq!(request.cancelled_at, None);
    }

    #[test]
    fn a_store_body_casts_its_enums_and_numbers() {
        let request = StoreSubscription::validate(
            &input(json!({
                "subscriber_name": "Parity Probe",
                "subscriber_email": "probe@example.com",
                "plan_name": "Probe Plan",
                "billing_cycle": "monthly",
                "amount": 149000,
                "metadata": { "a": 1 }
            })),
            "en",
        )
        .expect("valid");

        assert_eq!(request.billing_cycle, Some(BillingCycle::Monthly));
        assert_eq!(request.amount, Some(149000.0));
        assert_eq!(request.metadata, Some(json!({ "a": 1 })));
    }
}
