//! `StoreUserRequest`, `UpdateUserRequest`, `IndexUserRequest`, and `LookupRequest`: the rules
//! each Identity endpoint runs before a service touches a row.
//!
//! The rules are evaluated here rather than through a `Valid<T>` struct for two reasons PHP
//! makes unavoidable: a `role` outside the actor's ladder answers a custom sentence
//! (`forms/users.role_not_assignable`), not `validation.in`; and the 422 body is
//! `{message, errors}` with `message` summarised *in the request's locale* (`(and 1 more error)` /
//! `(dan 1 kesalahan lainnya)`). Both are Laravel's `ValidationException` shape, so the port
//! builds it instead of leaving the framework's English summary in place.
//!
//! A field stops at its first failing rule, which is Laravel's implicit-rule behaviour: an
//! absent `name` answers only `required`, never `required` plus `string`.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::localization;
use crate::settings::Incoming;
use laravel::http::{IntoResponse, Json, Response, StatusCode};

use super::lookup::{DEFAULT_PER_PAGE, LookupInput};

/// The `errors` object of a 422, keyed by field in rule order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldErrors(Vec<(String, Vec<String>)>);

impl FieldErrors {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Build the object from a crate's own rule set, in the order the rules named the fields.
    pub fn from_pairs(pairs: Vec<(String, Vec<String>)>) -> Self {
        Self(pairs)
    }

    /// `$validator->errors()->toArray()`.
    pub fn to_array(&self) -> Value {
        let mut object = Map::new();
        for (field, messages) in &self.0 {
            object.insert(
                field.clone(),
                Value::Array(messages.iter().cloned().map(Value::String).collect()),
            );
        }

        Value::Object(object)
    }

    /// `ValidationException::summarize()`: the first message, then `(and N more errors)`.
    pub fn summary(&self, locale: &str) -> String {
        let mut messages = self.0.iter().flat_map(|(_, messages)| messages.iter());

        let Some(first) = messages.next() else {
            // `$validator->getTranslator()->get('The given data was invalid.')` is a literal
            // sentence in PHP, not a language key, so it stays as written in both locales.
            return "The given data was invalid.".to_owned();
        };

        let rest = messages.count();
        if rest == 0 {
            return first.clone();
        }

        let key = if rest == 1 {
            "(and :count more error)"
        } else {
            "(and :count more errors)"
        };
        let tail = localization::choice(locale, key, rest as f64, &[(":count", rest.to_string())]);

        format!("{first} {tail}")
    }

    /// PHP's 422 body: `{message, errors}`, in that key order.
    pub fn into_response(self, locale: &str) -> Response {
        let message = self.summary(locale);

        IntoResponse::into_response((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "message": message, "errors": self.to_array() })),
        ))
    }
}

/// The builder a rule set writes into: one entry per field, in the order the rules named them.
#[derive(Default)]
pub(super) struct Errors(Vec<(String, Vec<String>)>);

impl Errors {
    pub(super) fn add(&mut self, field: &str, message: String) {
        match self.0.iter_mut().find(|(name, _)| name == field) {
            Some((_, messages)) => messages.push(message),
            None => self.0.push((field.to_owned(), vec![message])),
        }
    }

    pub(super) fn finish(self) -> FieldErrors {
        FieldErrors(self.0)
    }
}

/// `Password::defaults()`: the global minimum, then `mixedCase|numbers|symbols`, each one a
/// message of its own. The length rule answers first because PHP validates rules in order.
impl Errors {
    pub(super) fn password(&mut self, input: &Incoming, field: &str, locale: &str) {
        let Some(text) = sent_value(input, field) else {
            return;
        };

        let attribute = attribute(locale, field);
        if text.chars().count() < PASSWORD_MIN {
            self.add(
                field,
                message(
                    locale,
                    "min.string",
                    &[(":attribute", attribute), (":min", PASSWORD_MIN.to_string())],
                ),
            );
            return;
        }

        let letters = text.chars().any(char::is_uppercase) && text.chars().any(char::is_lowercase);
        if !letters {
            self.add(
                field,
                message(locale, "password.mixed", &[(":attribute", attribute.clone())]),
            );
        }
        if !text.chars().any(|character| character.is_ascii_digit()) {
            self.add(
                field,
                message(locale, "password.numbers", &[(":attribute", attribute.clone())]),
            );
        }
        if !text.chars().any(|character| !character.is_alphanumeric()) {
            self.add(field, message(locale, "password.symbols", &[(":attribute", attribute)]));
        }
    }
}

/// `Password::defaults()`'s minimum: Laravel's own `8`.
pub const PASSWORD_MIN: usize = 8;

/// `StoreUserRequest::rules()`: every field is required, the e-mail unused, the role assignable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreUser {
    pub name: String,
    pub email: String,
    pub password: String,
    pub role: String,
}

impl StoreUser {
    /// `userStoreRules()`; `assignable` is the actor's ladder and `email_taken` the `unique:users`
    /// lookup the request performs.
    pub fn validate(
        input: &Incoming,
        assignable: &[String],
        email_taken: bool,
        locale: &str,
    ) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        required_string(input, "name", 255, locale, &mut errors);
        email_field(input, "email", email_taken, locale, &mut errors);
        if let Some(password) = required_string(input, "password", 0, locale, &mut errors) {
            min_length(input, "password", &password, 8, locale, &mut errors);
        }
        confirmation(input, true, locale, &mut errors);
        role_field(input, assignable, true, locale, &mut errors);

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            name: text_of(input, "name").unwrap_or_default(),
            email: text_of(input, "email").unwrap_or_default(),
            password: text_of(input, "password").unwrap_or_default(),
            role: text_of(input, "role").unwrap_or_default(),
        })
    }
}

/// `UpdateUserRequest::rules()`: `sometimes` everywhere, the e-mail unique unless it is the
/// target's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateUser {
    pub name: Option<String>,
    pub email: Option<String>,
    pub password: Option<String>,
    pub role: Option<String>,
}

impl UpdateUser {
    /// `userUpdateRules($target)`.
    pub fn validate(
        input: &Incoming,
        assignable: &[String],
        email_taken: bool,
        locale: &str,
    ) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        if sent(input, "name") {
            required_string(input, "name", 255, locale, &mut errors);
        }
        if sent(input, "email") {
            email_field(input, "email", email_taken, locale, &mut errors);
        }
        if sent(input, "password") && !is_blank(&input.get("password").unwrap_or_default()) {
            if let Some(password) = text_of(input, "password") {
                min_length(input, "password", &password, 8, locale, &mut errors);
            }
            confirmation(input, false, locale, &mut errors);
        }

        if sent(input, "role") {
            role_field(input, assignable, false, locale, &mut errors);
        }

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            name: sent_value(input, "name"),
            email: sent_value(input, "email"),
            password: sent_value(input, "password"),
            role: sent_value(input, "role"),
        })
    }
}

/// `IndexUserRequest` (`listDisplayModeRules()`): `display_mode` is `query` or nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexUser {
    pub display_mode: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub search: Option<String>,
}

impl IndexUser {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        if let Some(mode) = sent_value(input, "display_mode")
            && mode != "query"
        {
            errors.add(
                "display_mode",
                message(locale, "in", &[(":attribute", attribute(locale, "display_mode"))]),
            );
        }
        integer_range(input, "page", Some(1), None, locale, &mut errors);
        integer_range(input, "per_page", Some(1), Some(100), locale, &mut errors);
        bounded_string(input, "search", 255, locale, &mut errors);

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            display_mode: sent_value(input, "display_mode"),
            page: integer(input, "page"),
            per_page: integer(input, "per_page"),
            search: input.get("search").and_then(|_| text_of(input, "search")),
        })
    }

    /// `wantsQueryPaging()`: `page`, `per_page`, or a filled `search`.
    pub fn wants_query_paging(&self) -> bool {
        self.page.is_some()
            || self.per_page.is_some()
            || self.search.as_deref().is_some_and(|text| !text.trim().is_empty())
    }
}

/// `LookupRequest`: `q`, `page`, `per_page`, and `ids[]` of UUIDs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LookupRequest {
    pub search: Option<String>,
    pub page: i64,
    pub per_page: i64,
    pub ids: Vec<String>,
}

impl LookupRequest {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        bounded_string(input, "q", 255, locale, &mut errors);
        integer_range(input, "page", Some(1), None, locale, &mut errors);
        integer_range(input, "per_page", Some(1), Some(50), locale, &mut errors);

        let ids = match input.get("ids") {
            None => Vec::new(),
            Some(Value::Array(items)) => {
                let mut accepted = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    let field = format!("ids.{index}");
                    match item.as_str() {
                        Some(text) if is_uuid(text) => {
                            accepted.push(text.to_owned());
                        }
                        Some(_) => errors.add(
                            &field,
                            message(locale, "uuid", &[(":attribute", attribute(locale, &field))]),
                        ),
                        None => errors.add(
                            &field,
                            message(locale, "uuid", &[(":attribute", attribute(locale, &field))]),
                        ),
                    }
                }
                accepted
            }
            Some(_) => {
                errors.add(
                    "ids",
                    message(locale, "array", &[(":attribute", attribute(locale, "ids"))]),
                );
                Vec::new()
            }
        };

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            search: input.get("q").and_then(|_| text_of(input, "q")),
            page: integer(input, "page").unwrap_or(1).max(1),
            per_page: integer(input, "per_page").unwrap_or(DEFAULT_PER_PAGE),
            ids,
        })
    }

    /// `searchTerm()`, `page()`, `perPage()`, `ids()` as the service reads them.
    pub fn as_input(&self) -> LookupInput<'_> {
        LookupInput {
            search: self.search.as_deref(),
            page: self.page,
            per_page: self.per_page,
            ids: self.ids.clone(),
        }
    }
}

pub(super) fn required_string(
    input: &Incoming,
    field: &str,
    max: usize,
    locale: &str,
    errors: &mut Errors,
) -> Option<String> {
    match input.get(field) {
        None => {
            errors.add(
                field,
                message(locale, "required", &[(":attribute", attribute(locale, field))]),
            );
            None
        }
        Some(value) if is_blank(&value) => {
            errors.add(
                field,
                message(locale, "required", &[(":attribute", attribute(locale, field))]),
            );
            None
        }
        Some(value) => {
            let Some(text) = value.as_str() else {
                errors.add(
                    field,
                    message(locale, "string", &[(":attribute", attribute(locale, field))]),
                );
                return None;
            };

            if max > 0 && text.chars().count() > max {
                errors.add(
                    field,
                    message(
                        locale,
                        "max.string",
                        &[(":attribute", attribute(locale, field)), (":max", max.to_string())],
                    ),
                );
                return None;
            }

            Some(text.to_owned())
        }
    }
}

pub(super) fn email_field(
    input: &Incoming,
    field: &str,
    taken: bool,
    locale: &str,
    errors: &mut Errors,
) -> Option<String> {
    let text = required_string(input, field, 255, locale, errors)?;

    if !valid_email(&text) {
        errors.add(
            field,
            message(locale, "email", &[(":attribute", attribute(locale, field))]),
        );
        return None;
    }

    if taken {
        errors.add(
            field,
            message(locale, "unique", &[(":attribute", attribute(locale, field))]),
        );
        return None;
    }

    Some(text)
}

pub(super) fn min_length(input: &Incoming, field: &str, value: &str, min: usize, locale: &str, errors: &mut Errors) {
    if value.chars().count() < min {
        errors.add(
            field,
            message(
                locale,
                "min.string",
                &[(":attribute", attribute(locale, field)), (":min", min.to_string())],
            ),
        );
    }

    let _ = input;
}

/// `password_confirmation`: `required` (store) or `required_with:password` (update), then
/// `same:password`.
fn confirmation(input: &Incoming, required: bool, locale: &str, errors: &mut Errors) {
    let needs_it = required || sent(input, "password");
    let rule = if required { "required" } else { "required_with" };
    let label = attribute(locale, "password_confirmation");
    let password_label = attribute(locale, "password");

    match input.get("password_confirmation") {
        Some(value) if !is_blank(&value) => {
            if value.as_str() != input.get("password").as_ref().and_then(Value::as_str) {
                errors.add(
                    "password_confirmation",
                    message(
                        locale,
                        "same",
                        &[(":attribute", label.clone()), (":other", password_label)],
                    ),
                );
            }
        }
        _ if needs_it => errors.add(
            "password_confirmation",
            message(locale, rule, &[(":attribute", label), (":values", password_label)]),
        ),
        _ => {}
    }
}

/// `role`: `required` (store) then `string|in:<assignable>`, with PHP's own `role.in` sentence.
fn role_field(input: &Incoming, assignable: &[String], required: bool, locale: &str, errors: &mut Errors) {
    let Some(value) = input.get("role") else {
        if required {
            errors.add(
                "role",
                message(locale, "required", &[(":attribute", attribute(locale, "role"))]),
            );
        }
        return;
    };

    let blank = is_blank(&value);
    if blank && required {
        errors.add(
            "role",
            message(locale, "required", &[(":attribute", attribute(locale, "role"))]),
        );
        return;
    }

    let Some(text) = value.as_str() else {
        errors.add(
            "role",
            message(locale, "string", &[(":attribute", attribute(locale, "role"))]),
        );
        return;
    };

    if !assignable.iter().any(|name| name == text) {
        errors.add("role", localization::get(locale, "forms/users.role_not_assignable"));
    }
}

/// `integer|min:|max:` over a numeric input.
pub(super) fn integer_range(
    input: &Incoming,
    field: &str,
    min: Option<i64>,
    max: Option<i64>,
    locale: &str,
    errors: &mut Errors,
) {
    let Some(value) = input.get(field) else {
        return;
    };

    let Some(number) = integer_of(&value) else {
        errors.add(
            field,
            message(locale, "integer", &[(":attribute", attribute(locale, field))]),
        );
        return;
    };

    if let Some(min) = min
        && number < min
    {
        errors.add(
            field,
            message(
                locale,
                "min.numeric",
                &[(":attribute", attribute(locale, field)), (":min", min.to_string())],
            ),
        );
        return;
    }
    if let Some(max) = max
        && number > max
    {
        errors.add(
            field,
            message(
                locale,
                "max.numeric",
                &[(":attribute", attribute(locale, field)), (":max", max.to_string())],
            ),
        );
    }
}

/// `sometimes|nullable|string|max:` over an optional field.
pub(super) fn bounded_string(input: &Incoming, field: &str, max: usize, locale: &str, errors: &mut Errors) {
    let Some(value) = input.get(field) else {
        return;
    };

    if is_blank(&value) {
        return;
    }

    let Some(text) = value.as_str() else {
        errors.add(
            field,
            message(locale, "string", &[(":attribute", attribute(locale, field))]),
        );
        return;
    };

    if text.chars().count() > max {
        errors.add(
            field,
            message(
                locale,
                "max.string",
                &[(":attribute", attribute(locale, field)), (":max", max.to_string())],
            ),
        );
    }
}

/// `:attribute`: the `validation.attributes.<field>` label when the tree has one, else
/// Laravel's own fallback — an implicit (`ids.0`) attribute stays as written, and a plain
/// field has its underscores replaced with spaces.
pub(super) fn attribute(locale: &str, field: &str) -> String {
    let key = format!("validation.attributes.{field}");
    let label = localization::get(locale, &key);

    if label != key {
        return label;
    }

    if field.contains('.') {
        return field.to_owned();
    }

    field.replace('_', " ")
}

/// `$request->exists($field)`: sent at all, even as an empty string.
pub(super) fn sent(input: &Incoming, field: &str) -> bool {
    input.get(field).is_some()
}

/// `$request->input($field)`, as text, when the field is `string`-shaped.
pub(super) fn sent_value(input: &Incoming, field: &str) -> Option<String> {
    input.get(field)?.as_str().map(str::to_owned)
}

pub(super) fn text_of(input: &Incoming, field: &str) -> Option<String> {
    match input.get(field)? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

pub(super) fn integer(input: &Incoming, field: &str) -> Option<i64> {
    input.get(field).as_ref().and_then(integer_of)
}

/// An `integer`-shaped value: a whole JSON number or a whole numeric string, as a form posts it.
pub(super) fn integer_of(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// `$request->filled($field)`: sent and not blank.
pub(super) fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    }
}

/// `filter_var($value, FILTER_VALIDATE_EMAIL)` as the rules approximate it.
pub(super) fn valid_email(value: &str) -> bool {
    if value.chars().any(char::is_control) || value.contains(char::is_whitespace) {
        return false;
    }

    let Some((local, domain)) = value.rsplit_once('@') else {
        return false;
    };

    if local.is_empty() || local.len() > 64 || local.starts_with('.') || local.ends_with('.') {
        return false;
    }
    if local.contains('@') || local.contains(':') || local.contains(',') || local.contains(';') {
        return false;
    }

    if local.starts_with('"') != local.ends_with('"') {
        return false;
    }

    let labels: Vec<&str> = domain.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '-' || character == '_')
        })
        && labels
            .iter()
            .any(|label| label.chars().any(|character| character.is_ascii_alphanumeric()))
}

/// `__('validation.<rule>')` with its placeholders filled.
pub(super) fn message(locale: &str, rule: &str, replace: &[(&str, String)]) -> String {
    localization::get_with(locale, &format!("validation.{rule}"), replace)
}

/// `Rule::uuid()`: 36 characters, hyphens at 8/13/18/23, hex everywhere else.
pub fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }

    bytes.iter().enumerate().all(|(index, byte)| match index {
        8 | 13 | 18 | 23 => *byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    })
}

/// The `role` names a request may send, sorted so two callers spell the ladder the same way.
pub fn assignable_names(roles: &[super::RoleRow]) -> Vec<String> {
    let names: BTreeSet<String> = roles.iter().map(|role| role.name.clone()).collect();

    names.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json_input(value: Value) -> Incoming {
        Incoming::Json(value)
    }

    fn assignable() -> Vec<String> {
        vec!["Management".to_owned(), "User".to_owned()]
    }

    #[test]
    fn a_valid_store_payload_passes() {
        let input = json_input(serde_json::json!({
            "name": "Ayu",
            "email": "ayu@example.com",
            "password": "secret-pass",
            "password_confirmation": "secret-pass",
            "role": "User",
        }));

        let request = StoreUser::validate(&input, &assignable(), false, "en").expect("valid");
        assert_eq!(request.name, "Ayu");
        assert_eq!(request.role, "User");
    }

    #[test]
    fn every_store_rule_speaks_php() {
        let input = json_input(serde_json::json!({
            "email": "not-an-email",
            "password": "short",
            "password_confirmation": "other",
            "role": "Root",
        }));

        let errors = StoreUser::validate(&input, &assignable(), true, "en").expect_err("invalid");
        assert_eq!(
            errors.to_array(),
            serde_json::json!({
                "name": ["The name field is required."],
                // `email` stops at its first failing rule, so a malformed address answers
                // `email` before the `unique:users` lookup is ever consulted.
                "email": ["The email field must be a valid email address."],
                "password": ["The password field must be at least 8 characters."],
                "password_confirmation": ["The password confirmation field must match password."],
                "role": ["The selected role cannot be assigned based on your hierarchy."],
            })
        );
    }

    #[test]
    fn the_first_failing_rule_is_the_only_one_reported_for_a_field() {
        let input = json_input(serde_json::json!({ "name": ["Ayu"] }));

        let errors = StoreUser::validate(&input, &assignable(), false, "en").expect_err("invalid");
        let messages = &errors.to_array()["name"];

        // A non-empty array satisfies `required`, so the field advances to `string` and stops.
        assert_eq!(messages[0], "The name field must be a string.");
        assert_eq!(messages.as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn the_summary_counts_the_remaining_messages() {
        let input = json_input(serde_json::json!({}));
        let errors = StoreUser::validate(&input, &assignable(), false, "en").expect_err("invalid");

        assert_eq!(errors.summary("en"), "The name field is required. (and 4 more errors)");
    }

    #[test]
    fn the_indonesian_summary_is_indonesian() {
        let input = json_input(serde_json::json!({}));
        let errors = StoreUser::validate(&input, &assignable(), false, "id").expect_err("invalid");

        assert_eq!(errors.summary("id"), "nama wajib diisi. (dan 4 kesalahan lainnya)");

        // A role outside the actor's ladder answers the custom sentence, not `validation.in`.
        let outside = json_input(serde_json::json!({ "role": "Root" }));
        let errors = StoreUser::validate(&outside, &assignable(), false, "id").expect_err("invalid");
        assert_eq!(
            errors.to_array()["role"][0],
            "Peran yang dipilih tidak dapat ditetapkan sesuai hierarki Anda."
        );
    }

    #[test]
    fn an_update_field_is_only_checked_when_it_is_sent() {
        let input = json_input(serde_json::json!({ "name": "Ayu" }));

        let request = UpdateUser::validate(&input, &assignable(), false, "en").expect("valid");
        assert_eq!(request.name.as_deref(), Some("Ayu"));
        assert!(request.email.is_none());

        let blank = json_input(serde_json::json!({ "name": "" }));
        let errors = UpdateUser::validate(&blank, &assignable(), false, "en").expect_err("invalid");
        assert_eq!(
            errors.to_array(),
            serde_json::json!({ "name": ["The name field is required."] })
        );
    }

    #[test]
    fn an_update_password_needs_its_confirmation() {
        let input = json_input(serde_json::json!({ "password": "long-enough" }));

        let errors = UpdateUser::validate(&input, &assignable(), false, "en").expect_err("invalid");
        assert_eq!(
            errors.to_array(),
            serde_json::json!({
                "password_confirmation": ["The password confirmation field is required when password is present."],
            })
        );
    }

    #[test]
    fn an_empty_update_password_is_no_password() {
        let input = json_input(serde_json::json!({ "password": "" }));

        assert!(UpdateUser::validate(&input, &assignable(), false, "en").is_ok());
    }

    #[test]
    fn a_list_request_accepts_query_mode_and_its_bounds() {
        let input = json_input(serde_json::json!({ "display_mode": "query", "page": "2", "per_page": 50 }));
        let request = IndexUser::validate(&input, "en").expect("valid");

        assert_eq!(request.display_mode.as_deref(), Some("query"));
        assert_eq!(request.page, Some(2));
        assert!(request.wants_query_paging());

        let bad = json_input(serde_json::json!({ "display_mode": "full", "per_page": 101 }));
        let errors = IndexUser::validate(&bad, "en").expect_err("invalid");
        assert_eq!(
            errors.to_array(),
            serde_json::json!({
                "display_mode": ["The selected display mode is invalid."],
                "per_page": ["The per page field must not be greater than 100."],
            })
        );
    }

    #[test]
    fn a_plain_list_does_not_ask_for_paging() {
        let input = json_input(serde_json::json!({ "search": "   " }));
        let request = IndexUser::validate(&input, "en").expect("valid");

        assert!(!request.wants_query_paging());
    }

    #[test]
    fn a_lookup_accepts_uuids_and_reports_the_rest() {
        let uuid = "0195f7c0-0000-7000-8000-000000000000";
        let input = json_input(serde_json::json!({ "page": 0, "ids": [uuid, "nope"] }));

        let errors = LookupRequest::validate(&input, "en").expect_err("invalid");
        assert_eq!(
            errors.to_array(),
            serde_json::json!({
                "page": ["The page field must be at least 1."],
                "ids.1": ["The ids.1 field must be a valid UUID."],
            })
        );

        let ok = json_input(serde_json::json!({ "q": " ayu ", "ids": [uuid] }));
        let request = LookupRequest::validate(&ok, "en").expect("valid");
        assert_eq!(request.as_input().search_term(), Some("ayu"));
        assert_eq!(request.as_input().page(), 1);
        assert_eq!(request.as_input().per_page(), DEFAULT_PER_PAGE);
    }

    #[test]
    fn a_uuid_is_thirty_six_hyphenated_hex_digits() {
        assert!(is_uuid("0195f7c0-0000-7000-8000-000000000000"));
        assert!(!is_uuid("0195f7c0000070008000000000000000"));
        assert!(!is_uuid("0195f7c0-0000-7000-8000-00000000000g"));
    }

    #[test]
    fn the_assignable_names_are_the_ladder_sorted() {
        let roles = [
            super::super::RoleRow {
                id: "r2".to_owned(),
                name: "User".to_owned(),
                guard_name: "api".to_owned(),
                domain_kind: super::super::DomainKind::Core,
                level: Some(400),
            },
            super::super::RoleRow {
                id: "r1".to_owned(),
                name: "Management".to_owned(),
                guard_name: "api".to_owned(),
                domain_kind: super::super::DomainKind::Core,
                level: Some(300),
            },
        ];

        assert_eq!(assignable_names(&roles), ["Management", "User"]);
    }
}
