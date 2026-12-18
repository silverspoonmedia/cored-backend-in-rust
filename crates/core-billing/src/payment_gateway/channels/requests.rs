//! `Http\Requests\{IndexPaymentChannelRequest,UpdatePaymentChannelRequest,UpdatePaymentChannelRouteRequest}`,
//! in the oracle's rule order.
//!
//! The channel index reads two query fields: `scope` (`sometimes|string|in:admin`) and `subtotal`
//! (`sometimes|nullable|numeric|min:0`). PHP's `ConvertEmptyStringsToNull` turns `?scope=` into a
//! null, which fails `string` **and** `in` — two messages on one field, in rule order.
//!
//! The two writes are body requests: `is_active` is `required|boolean` on the channel and
//! `sometimes|boolean` on the route, and the route's `priority` carries an `after` hook the
//! request runs once the rules pass — a policy-managed row refuses any priority edit, on top of
//! whatever the numeric rules already said.

use serde_json::Value;

use core_platform::identity::requests::FieldErrors;
use core_platform::localization;
use core_platform::settings::{Incoming, is_boolean, is_integer};

/// The one `scope` the query may name.
pub const ADMIN_SCOPE: &str = "admin";

/// `IndexPaymentChannelRequest`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IndexPaymentChannel {
    pub scope: Option<String>,
    pub subtotal: Option<f64>,
}

impl IndexPaymentChannel {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        let scope = errors.one_of(input, "scope", &[ADMIN_SCOPE], locale);
        let subtotal = errors.subtotal(input, "subtotal", locale);

        errors.finish()?;

        Ok(Self { scope, subtotal })
    }

    /// `$request->input('scope') === 'admin'`.
    pub fn wants_admin(&self) -> bool {
        self.scope.as_deref() == Some(ADMIN_SCOPE)
    }

    /// `is_numeric($subtotal) ? (float) $subtotal : null`.
    pub fn subtotal_value(&self) -> Option<f64> {
        self.subtotal
    }
}

/// `UpdatePaymentChannelRequest`: `is_active` is `required|boolean`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdatePaymentChannel {
    pub is_active: bool,
}

impl UpdatePaymentChannel {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        let is_active = errors.required_boolean(input, "is_active", locale);
        errors.finish()?;

        Ok(Self {
            is_active: is_active.unwrap_or_default(),
        })
    }
}

/// `UpdatePaymentChannelRouteRequest`: `is_active` and `priority`, then the policy hook.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdatePaymentChannelRoute {
    pub is_active: Option<bool>,
    pub priority: Option<i64>,
}

impl UpdatePaymentChannelRoute {
    /// `$validated`: the keys the body actually carried.
    pub fn validate(
        input: &Incoming,
        locale: &str,
        is_policy_managed: bool,
    ) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        let is_active = errors.boolean(input, "is_active", locale);
        let priority = errors.integer(input, "priority", Some(0), Some(9999), locale);

        // `withValidator()`'s `after` hook: `has('priority')` counts a null too, and a
        // policy-managed row refuses the edit however the number validated.
        if input.get("priority").is_some() && is_policy_managed {
            errors.add("priority", localization::get(locale, "api/payments.channels.policy_managed_route"));
        }

        errors.finish()?;

        Ok(Self { is_active, priority })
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

    /// `sometimes|string|in:admin`: a null (an emptied query field) fails both rules.
    fn one_of(&mut self, input: &Incoming, field: &str, allowed: &[&str], locale: &str) -> Option<String> {
        let value = input.get(field)?;
        let text = value.as_str().map(str::to_owned);
        let mut failed = false;

        if text.is_none() {
            self.add(field, message(locale, "validation.string", field));
            failed = true;
        }

        if !text.as_deref().is_some_and(|text| allowed.contains(&text)) {
            self.add(field, message(locale, "validation.in", field));
            failed = true;
        }

        (!failed).then_some(text).flatten()
    }

    /// `sometimes|nullable|numeric|min:0`, cast with `(float)` the way the controller reads it.
    fn subtotal(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<f64> {
        let value = input.get(field)?;
        if is_absent(&value) {
            return None;
        }

        let Some(number) = numeric(&value) else {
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

    /// `required|boolean`: a missing or null value is the `required` message, never `boolean`.
    fn required_boolean(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<bool> {
        let Some(value) = input.get(field).filter(|value| !value.is_null()) else {
            self.add(field, message(locale, "validation.required", field));

            return None;
        };

        if !is_boolean(&value) {
            self.add(field, message(locale, "validation.boolean", field));

            return None;
        }

        Some(boolean_value(&value))
    }

    /// `sometimes|boolean`.
    fn boolean(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<bool> {
        let value = input.get(field)?;

        if !is_boolean(&value) {
            self.add(field, message(locale, "validation.boolean", field));

            return None;
        }

        Some(boolean_value(&value))
    }

    /// `sometimes|integer|min:|max:`.
    fn integer(&mut self, input: &Incoming, field: &str, min: Option<i64>, max: Option<i64>, locale: &str) -> Option<i64> {
        let value = input.get(field)?;

        if !is_integer(&value) {
            self.add(field, message(locale, "validation.integer", field));

            return None;
        }

        let number = integer_from(&value)?;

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
}

/// `ConvertEmptyStringsToNull` then `nullable`: a null or blank value is "not sent".
fn is_absent(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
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

fn integer_from(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// PHP's `is_numeric()`: a sign, digits with an optional fraction (`.5`, `5.`), and an optional
/// exponent — which is why `subtotal=1e3` quotes against a thousand, not against nothing.
fn numeric(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => is_numeric_string(text).then(|| text.trim().parse().ok()).flatten(),
        _ => None,
    }
}

/// `is_numeric($value)`: sign, digits with an optional fraction that must leave at least one
/// digit behind (`.5` and `5.` pass, `.` alone does not), then an optional exponent.
fn is_numeric_string(text: &str) -> bool {
    let trimmed = text.trim();
    let rest = trimmed.trim_start_matches(['-', '+']);
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(index) => (&rest[..index], Some(&rest[index + 1..])),
        None => (rest, None),
    };

    if let Some(exponent) = exponent {
        let digits = exponent.trim_start_matches(['-', '+']);

        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
    }

    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };

    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    let has_digit = !whole.is_empty() || fraction.is_some_and(|fraction| !fraction.is_empty());

    has_digit && digits(whole) && fraction.is_none_or(digits)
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
    fn the_index_reads_scope_and_subtotal_and_casts_the_number() {
        let request = IndexPaymentChannel::validate(&input(json!({ "scope": "admin", "subtotal": "1e3" })), "en")
            .expect("valid");
        assert!(request.wants_admin());
        assert_eq!(request.subtotal_value(), Some(1000.0));

        let blank = IndexPaymentChannel::validate(&input(json!({ "subtotal": "" })), "en").expect("nullable");
        assert_eq!(blank.subtotal_value(), None);
    }

    #[test]
    fn an_emptied_scope_fails_both_of_its_rules() {
        let errors = IndexPaymentChannel::validate(&input(json!({ "scope": null })), "en").unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "scope": ["The scope field must be a string.", "The selected scope is invalid."] })
        );

        let errors = IndexPaymentChannel::validate(&input(json!({ "scope": "ADMIN" })), "en").unwrap_err();
        assert_eq!(errors.to_array(), json!({ "scope": ["The selected scope is invalid."] }));
    }

    #[test]
    fn a_non_numeric_or_negative_subtotal_answers_its_own_rule() {
        let errors = IndexPaymentChannel::validate(&input(json!({ "subtotal": "abc" })), "en").unwrap_err();
        assert_eq!(errors.to_array(), json!({ "subtotal": ["The subtotal field must be a number."] }));

        let errors = IndexPaymentChannel::validate(&input(json!({ "subtotal": "-5" })), "en").unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "subtotal": ["The subtotal field must be at least 0."] })
        );
    }

    #[test]
    fn the_channel_write_requires_a_boolean() {
        let request = UpdatePaymentChannel::validate(&input(json!({ "is_active": 1 })), "en").expect("valid");
        assert!(request.is_active);

        let errors = UpdatePaymentChannel::validate(&input(json!({})), "en").unwrap_err();
        assert_eq!(errors.to_array(), json!({ "is_active": ["The is active field is required."] }));

        let errors = UpdatePaymentChannel::validate(&input(json!({ "is_active": null })), "en").unwrap_err();
        assert_eq!(errors.to_array(), json!({ "is_active": ["The is active field is required."] }));

        let errors = UpdatePaymentChannel::validate(&input(json!({ "is_active": "yes" })), "en").unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "is_active": ["The is active field must be true or false."] })
        );
    }

    #[test]
    fn the_route_write_refuses_a_policy_managed_priority_after_its_numeric_rules() {
        let request = UpdatePaymentChannelRoute::validate(&input(json!({ "is_active": false })), "en", true)
            .expect("valid");
        assert_eq!(request.is_active, Some(false));
        assert_eq!(request.priority, None);

        let errors = UpdatePaymentChannelRoute::validate(&input(json!({ "priority": "5" })), "en", true).unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "priority": ["This route is managed by the routing policy. Only activation can be changed."] })
        );

        let errors = UpdatePaymentChannelRoute::validate(&input(json!({ "priority": 10000 })), "en", true).unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "priority": [
                "The priority field must not be greater than 9999.",
                "This route is managed by the routing policy. Only activation can be changed.",
            ] })
        );

        let errors = UpdatePaymentChannelRoute::validate(&input(json!({ "priority": null })), "en", true).unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "priority": [
                "The priority field must be an integer.",
                "This route is managed by the routing policy. Only activation can be changed.",
            ] })
        );
    }

    #[test]
    fn an_unmanaged_route_takes_a_priority_and_still_bounds_it() {
        let request = UpdatePaymentChannelRoute::validate(&input(json!({ "priority": 5 })), "en", false).expect("valid");
        assert_eq!(request.priority, Some(5));

        let errors = UpdatePaymentChannelRoute::validate(&input(json!({ "priority": -1 })), "en", false).unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "priority": ["The priority field must be at least 0."] })
        );

        let errors = UpdatePaymentChannelRoute::validate(&input(json!({ "is_active": "x" })), "en", false).unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "is_active": ["The is active field must be true or false."] })
        );
    }
}
