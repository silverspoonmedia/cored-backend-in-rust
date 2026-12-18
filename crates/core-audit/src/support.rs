//! `App\Support\ActivityLog\AuthActivityRecorder` and `CryptoActivityRecorder`: the two writers.
//!
//! The kernel calls these through contracts, so Identity and Encryption never import a domain
//! that lives in another package. Every writer funnels through [`record`], which is PHP's
//! `activity()->useLog()->event()->withProperties()->performedOn()->causedBy()->log()` and then
//! the realtime ping: one insert, one `logs.activity` event.

use serde_json::{Map, Value};

use crate::activity::USER_MORPH;

/// `record($event, $subject, $causer, $properties)` for one log name.
pub async fn record(
    log_name: &str,
    event: &str,
    subject: Option<&str>,
    causer: Option<&str>,
    properties: &Value,
) -> laravel::Result<crate::activity::Activity> {
    let row = vec![
        ("log_name", Value::String(log_name.to_owned())),
        ("description", Value::String(event.to_owned())),
        ("event", Value::String(event.to_owned())),
        (
            "subject_type",
            subject.map_or(Value::Null, |_| Value::String(USER_MORPH.to_owned())),
        ),
        ("subject_id", subject.map_or(Value::Null, |id| Value::String(id.to_owned()))),
        (
            "causer_type",
            causer.map_or(Value::Null, |_| Value::String(USER_MORPH.to_owned())),
        ),
        ("causer_id", causer.map_or(Value::Null, |id| Value::String(id.to_owned()))),
        ("attribute_changes", Value::Object(Map::new())),
        ("properties", properties.clone()),
    ];

    let activity = crate::activity::append(&row).await?;
    crate::events::activity_appended(log_name, event).await;

    Ok(activity)
}

/// `recordLogin($userId, $ip, $agent, $method)`.
pub async fn login(user_id: &str, ip: Option<&str>, agent: Option<&str>, method: &str) -> laravel::Result<()> {
    let properties = Value::Object(pairs([
        ("ip_address", string(ip)),
        ("user_agent", string(agent)),
        ("login_method", Value::String(method.to_owned())),
    ]));

    record("auth", "login", Some(user_id), Some(user_id), &properties).await?;

    Ok(())
}

/// `recordLoginFailed($email, ...)`: the causer is unknown by definition, so only the subject.
pub async fn login_failed(email: &str, ip: Option<&str>, agent: Option<&str>) -> laravel::Result<()> {
    let subject = user_by_email(email).await?;
    let properties = Value::Object(pairs([
        ("email", Value::String(email.to_owned())),
        ("ip_address", string(ip)),
        ("user_agent", string(agent)),
        ("reason", Value::String("invalid_credentials".to_owned())),
    ]));

    record("auth", "login_failed", subject.as_deref(), None, &properties).await?;

    Ok(())
}

/// `recordLogout($userId, $ip)`.
pub async fn logout(user_id: &str, ip: Option<&str>) -> laravel::Result<()> {
    let properties = Value::Object(pairs([("ip_address", string(ip))]));

    record("auth", "logout", Some(user_id), Some(user_id), &properties).await?;

    Ok(())
}

/// `recordTwoFactorChallenge($userId, ...)`.
pub async fn two_factor_challenge(user_id: &str, ip: Option<&str>, agent: Option<&str>) -> laravel::Result<()> {
    let properties = Value::Object(pairs([("ip_address", string(ip)), ("user_agent", string(agent))]));

    record("auth", "two_factor_challenge", Some(user_id), Some(user_id), &properties).await?;

    Ok(())
}

/// `recordTwoFactorLoginFailed($ip, $agent, $reason, $userId)`.
pub async fn two_factor_login_failed(
    ip: Option<&str>,
    agent: Option<&str>,
    reason: &str,
    user_id: Option<&str>,
) -> laravel::Result<()> {
    let email = match user_id {
        Some(id) => user_email(id).await?,
        None => None,
    };
    let properties = Value::Object(pairs([
        ("ip_address", string(ip)),
        ("user_agent", string(agent)),
        ("reason", Value::String(reason.to_owned())),
        ("email", string(email.as_deref())),
    ]));

    record("auth", "two_factor_login_failed", user_id, None, &properties).await?;

    Ok(())
}

/// `recordPasswordChanged($userId, $ip, $method)`.
pub async fn password_changed(user_id: &str, ip: Option<&str>, method: &str) -> laravel::Result<()> {
    let properties = Value::Object(pairs([
        ("ip_address", string(ip)),
        ("method", Value::String(method.to_owned())),
    ]));

    record("auth", "password_changed", Some(user_id), Some(user_id), &properties).await?;

    Ok(())
}

/// `recordTwoFactorEnabled($userId, ...)`.
pub async fn two_factor_enabled(user_id: &str, ip: Option<&str>, agent: Option<&str>) -> laravel::Result<()> {
    let properties = Value::Object(pairs([("ip_address", string(ip)), ("user_agent", string(agent))]));

    record("auth", "two_factor_enabled", Some(user_id), Some(user_id), &properties).await?;

    Ok(())
}

/// `recordTwoFactorDisabled($userId, ...)`.
pub async fn two_factor_disabled(user_id: &str, ip: Option<&str>, agent: Option<&str>) -> laravel::Result<()> {
    let properties = Value::Object(pairs([("ip_address", string(ip)), ("user_agent", string(agent))]));

    record("auth", "two_factor_disabled", Some(user_id), Some(user_id), &properties).await?;

    Ok(())
}

/// `ALLOWED_PROPERTY_KEYS`: anything else the kernel passes is dropped before the insert.
const ALLOWED: [&str; 9] = [
    "resource_type",
    "resource_id",
    "field",
    "purpose",
    "kms_key_id",
    "ip_address",
    "cache_hit",
    "envelope_version",
    "legacy_ciphertext",
];

/// `recordFieldDecrypted(...)`: `log_name: crypto`, `performedOn: null`, `causedBy: null`.
///
/// The allow-list is a redaction net: a caller that already passed `plaintext` cannot leak it
/// into `activity_log.properties`, which the admin API later serves.
pub async fn field_decrypted(
    resource_type: &str,
    resource_id: Option<&str>,
    field: &str,
    purpose: Option<&str>,
    kms_key_id: Option<&str>,
    cache_hit: Option<bool>,
    envelope_version: Option<i64>,
    legacy_ciphertext: Option<bool>,
    extra: &Value,
) -> laravel::Result<()> {
    let mut object = pairs([
        ("resource_type", Value::String(resource_type.to_owned())),
        ("resource_id", string(resource_id)),
        ("field", Value::String(field.to_owned())),
        ("purpose", string(purpose)),
        ("kms_key_id", string(kms_key_id)),
        ("cache_hit", flag(cache_hit)),
        ("envelope_version", envelope_version.map_or(Value::Null, |value| Value::from(value))),
        ("legacy_ciphertext", flag(legacy_ciphertext)),
    ]);

    if let Value::Object(extra) = extra {
        for (key, value) in extra {
            if ALLOWED.contains(&key.as_str()) && !object.contains_key(key.as_str()) {
                object.insert(key.clone(), value.clone());
            }
        }
    }

    let properties = Value::Object(object);

    record("crypto", "field_decrypted", None, None, &properties).await?;

    Ok(())
}

async fn user_by_email(email: &str) -> laravel::Result<Option<String>> {
    let ids: Vec<String> = laravel::db::table("users")
        .select(["id"])
        .filter(laravel::db::col("email").eq(email))
        .pluck("id")
        .await?;

    Ok(ids.into_iter().next())
}

async fn user_email(user_id: &str) -> laravel::Result<Option<String>> {
    let emails: Vec<String> = laravel::db::table("users")
        .select(["email"])
        .filter(laravel::db::col("id").eq(user_id))
        .pluck("email")
        .await?;

    Ok(emails.into_iter().next())
}

fn pairs<const N: usize>(values: [(&str, Value); N]) -> Map<String, Value> {
    let mut object = Map::new();
    for (key, value) in values {
        object.insert(key.to_owned(), value);
    }

    object
}

fn string(value: Option<&str>) -> Value {
    value.map_or(Value::Null, |text| Value::String(text.to_owned()))
}

fn flag(value: Option<bool>) -> Value {
    value.map_or(Value::Null, Value::Bool)
}
