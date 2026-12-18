//! `IndexNotificationRequest` and `UpdateNotificationAudienceRequest`.
//!
//! Both are small enough to live here: `limit` is `sometimes|integer|min:1|max:100`, and the
//! audience body is three optional fields whose nested rules run per element. Errors are PHP's
//! field keys and messages (`roles.0`, `users.1`), so the same 422 the FormRequest produces
//! comes back.

use laravel::db::{self, col};
use serde_json::Value;

use core_platform::identity::requests::FieldErrors;
use core_platform::localization;
use core_platform::settings::Incoming;

/// `IndexNotificationRequest::rules()`: the page size, defaulted by the controller.
pub fn limit(input: &Incoming, locale: &str) -> Result<u64, FieldErrors> {
    let Some(value) = input.get("limit") else {
        return Ok(50);
    };

    if let Some(integer) = value.as_i64() {
        if (1..=100).contains(&integer) {
            return Ok(integer as u64);
        }

        return Err(FieldErrors::from_pairs(vec![(
            "limit".to_owned(),
            vec![localization::get_with(
                locale,
                "validation.between.numeric",
                &[
                    (":attribute", label(locale, "limit")),
                    (":min", "1".to_owned()),
                    (":max", "100".to_owned()),
                ],
            )],
        )]));
    }

    Err(FieldErrors::from_pairs(vec![(
        "limit".to_owned(),
        vec![localization::get_with(
            locale,
            "validation.integer",
            &[(":attribute", label(locale, "limit"))],
        )],
    )]))
}

/// `UpdateNotificationAudienceRequest`: the validated body.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateAudience {
    pub notify_subject_user: bool,
    pub roles: Vec<String>,
    pub users: Vec<String>,
}

impl UpdateAudience {
    /// `rules()`: `sometimes|boolean`, `array` of `string|max:64`, `array` of `uuid|exists:users`.
    pub async fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors: Vec<(String, Vec<String>)> = Vec::new();

        let notify_subject_user = match input.get("notify_subject_user") {
            None => false,
            Some(value) if is_boolean(&value) => truthy(&value),
            Some(_) => {
                errors.push((
                    "notify_subject_user".to_owned(),
                    vec![localization::get_with(
                        locale,
                        "validation.boolean",
                        &[(":attribute", label(locale, "notify_subject_user"))],
                    )],
                ));
                false
            }
        };

        let roles = array_field(input, "roles", locale, &mut errors);
        let users = array_field(input, "users", locale, &mut errors);

        let roles = strings(roles, "roles", locale, &mut errors, false).await;
        let users = strings(users, "users", locale, &mut errors, true).await;

        if !errors.is_empty() {
            return Err(FieldErrors::from_pairs(errors));
        }

        Ok(Self { notify_subject_user, roles, users })
    }
}

/// `'roles' => ['sometimes', 'array']`: `None` when absent, `Some(items)` when an array, and an
/// error entry when it is another type.
fn array_field(input: &Incoming, field: &str, locale: &str, errors: &mut Vec<(String, Vec<String>)>) -> Option<Vec<Value>> {
    match input.get(field) {
        None => None,
        Some(Value::Array(items)) => Some(items.clone()),
        Some(_) => {
            errors.push((
                field.to_owned(),
                vec![localization::get_with(
                    locale,
                    "validation.array",
                    &[(":attribute", label(locale, field))],
                )],
            ));
            None
        }
    }
}

/// `roles.*` / `users.*`: a string (length-capped for roles), and for users a live id.
async fn strings(
    items: Option<Vec<Value>>,
    field: &str,
    locale: &str,
    errors: &mut Vec<(String, Vec<String>)>,
    must_exist: bool,
) -> Vec<String> {
    let mut out = Vec::new();

    for (index, item) in items.unwrap_or_default().iter().enumerate() {
        let key = format!("{field}.{index}");

        let Some(text) = item.as_str() else {
            errors.push((
                key,
                vec![localization::get_with(
                    locale,
                    "validation.string",
                    &[(":attribute", label(locale, field))],
                )],
            ));
            continue;
        };

        if !must_exist && text.chars().count() > 64 {
            errors.push((
                key,
                vec![localization::get_with(
                    locale,
                    "validation.max.string",
                    &[(":attribute", label(locale, field)), (":max", "64".to_owned())],
                )],
            ));
            continue;
        }

        if must_exist && !user_exists(text).await {
            errors.push((
                key,
                vec![localization::get_with(
                    locale,
                    "validation.exists",
                    &[(":attribute", label(locale, field))],
                )],
            ));
            continue;
        }

        if !text.is_empty() {
            out.push(text.to_owned());
        }
    }

    out
}

/// `exists:users,id`.
async fn user_exists(id: &str) -> bool {
    db::table("users")
        .select(["id"])
        .filter(col("id").eq(id))
        .exists()
        .await
        .unwrap_or(false)
}

/// `boolean`: `true`/`false`, `1`/`0`, `"1"`/`"0"`/`"true"`/`"false"`/`"on"`/`"yes"`.
fn is_boolean(value: &Value) -> bool {
    match value {
        Value::Bool(_) => true,
        Value::Number(number) => matches!(number.as_i64(), Some(0 | 1)),
        Value::String(text) => matches!(text.to_ascii_lowercase().as_str(), "0" | "1" | "true" | "false" | "on" | "off" | "yes" | "no"),
        _ => false,
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_i64() == Some(1),
        Value::String(text) => matches!(text.to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes"),
        _ => false,
    }
}

/// alidation.attributes.{field}, falling back to the field's own name, as PHP's attribute
/// naming does before a ttributes entry exists.
fn label(locale: &str, field: &str) -> String {
    let key = format!("validation.attributes.{field}");
    let resolved = localization::get(locale, &key);

    if resolved != key {
        return resolved;
    }

    field.replace('_', " ")
}