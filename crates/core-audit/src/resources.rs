//! `Http\Resources\ActivityLogResource` and `ErrorLogResource`: the two admin lists' row shape.
//!
//! Both are `FormatsPresentation` consumers: every instant prints three keys (`created_at`,
//! `created_at_formatted`, `created_at_human`) in the request's locale. The activity resource
//! redacts nothing itself — the crypto presenter in `App\Support\Encryption` already redacted
//! `properties` when the row was written, and `attribute_changes` carries only non-sensitive
//! columns — so the port prints both JSON columns as stored.

use laravel::time::Timestamp;
use serde_json::{Map, Value};

use core_platform::localization;
use core_platform::support::presentation::date;

use crate::activity::Activity;
use crate::error::ErrorLog;

/// `ActivityLogResource::toArray()`.
pub fn present_activity(entry: &Activity, causer: Option<Value>, subject_label: Option<String>, locale: &str) -> Value {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::from(entry.id));
    object.insert("log_name".to_owned(), option(entry.log_name.clone()));
    object.insert("description".to_owned(), Value::String(entry.description.clone()));
    object.insert("event".to_owned(), option(entry.event.clone()));
    object.insert("event_label".to_owned(), event_label(entry.event.as_deref(), locale));
    object.insert("subject_type".to_owned(), option(entry.subject_type.clone()));
    object.insert("subject_id".to_owned(), option(entry.subject_id.clone()));
    object.insert("subject_label".to_owned(), option(subject_label));
    object.insert("causer".to_owned(), causer.unwrap_or(Value::Null));
    object.insert("attribute_changes".to_owned(), entry.attribute_changes.clone());
    object.insert("properties".to_owned(), entry.properties.clone());
    insert_dates(&mut object, "created_at", entry.created_at, locale);

    Value::Object(object)
}

/// `ErrorLogResource::toArray()`.
pub fn present_error(entry: &ErrorLog, locale: &str) -> Value {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(entry.id.clone()));
    object.insert("fingerprint".to_owned(), Value::String(entry.fingerprint.clone()));
    object.insert("type".to_owned(), Value::String(entry.r#type.clone()));
    object.insert("level".to_owned(), Value::String(entry.level.clone()));
    object.insert("exception_class".to_owned(), option(entry.exception_class.clone()));
    object.insert("message".to_owned(), Value::String(entry.message.clone()));
    object.insert("file".to_owned(), option(entry.file.clone()));
    object.insert(
        "line".to_owned(),
        entry.line.map_or(Value::Null, |line| Value::from(line)),
    );
    object.insert("trace".to_owned(), option(entry.trace.clone()));
    object.insert(
        "context".to_owned(),
        entry.context.clone().unwrap_or_else(|| Value::Object(Map::new())),
    );
    object.insert("occurrence_count".to_owned(), Value::from(entry.occurrence_count));
    insert_dates(&mut object, "first_seen_at", entry.first_seen_at, locale);
    insert_dates(&mut object, "last_seen_at", entry.last_seen_at, locale);
    object.insert("status".to_owned(), Value::String(entry.status.clone()));
    object.insert("status_label".to_owned(), Value::String(status_label(&entry.status, locale)));
    insert_dates(&mut object, "resolved_at", entry.resolved_at, locale);
    object.insert("resolved_by".to_owned(), resolver_value(entry));
    insert_dates(&mut object, "created_at", entry.created_at, locale);
    insert_dates(&mut object, "updated_at", entry.updated_at, locale);

    Value::Object(object)
}

/// `"api/activity-log.events.{$event}"`, or `null` when the trail has no label for it.
fn event_label(event: Option<&str>, locale: &str) -> Value {
    let Some(event) = event else {
        return Value::Null;
    };
    let key = format!("api/activity-log.events.{event}");
    let label = localization::get(locale, &key);

    if label == key {
        return Value::Null;
    }

    Value::String(label)
}

/// `"api/error-log.statuses.{$status}"`, falling back to the raw status.
fn status_label(status: &str, locale: &str) -> String {
    let key = format!("api/error-log.statuses.{status}");
    let label = localization::get(locale, &key);

    if label == key { status.to_owned() } else { label }
}

/// `resolveResolver()`: `{id, name, email}`, or `null` when the resolver was deleted.
fn resolver_value(entry: &ErrorLog) -> Value {
    let Some(resolver) = &entry.resolver else {
        return Value::Null;
    };

    serde_json::json!({ "id": resolver.id, "name": resolver.name, "email": resolver.email })
}

/// `FormatsPresentation::dateFields()`: the raw instant beside its formatted and human forms.
fn insert_dates(object: &mut Map<String, Value>, key: &str, value: Option<Timestamp>, locale: &str) {
    let (iso, formatted, human) = date::pack(value, locale);

    object.insert(key.to_owned(), option(iso));
    object.insert(format!("{key}_formatted"), option(formatted));
    object.insert(format!("{key}_human"), option(human));
}

fn option(value: Option<String>) -> Value {
    value.map_or(Value::Null, Value::String)
}

#[cfg(test)]
mod tests {
    use laravel::prelude::*;
    use laravel::testing::prelude::*;

    use super::*;
    use crate::error::Resolver;

    /// `#[laravel::test]` boots the application, so `laravel::now()` (read by the human
    /// relative companion) has the clock a request would give it.
    fn create() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create()
    }

    fn sample_error() -> ErrorLog {
        ErrorLog {
            id: "019b76da-3b39-77b1-aaa2-40e51ab1f388".to_owned(),
            fingerprint: "a".repeat(40),
            r#type: "exception".to_owned(),
            level: "error".to_owned(),
            exception_class: Some("RuntimeException".to_owned()),
            message: "boom".to_owned(),
            file: Some("/app/a.php".to_owned()),
            line: Some(7),
            trace: None,
            context: None,
            occurrence_count: 3,
            first_seen_at: Some(Timestamp::UNIX_EPOCH),
            last_seen_at: Some(Timestamp::UNIX_EPOCH),
            status: "resolved".to_owned(),
            resolved_at: Some(Timestamp::UNIX_EPOCH),
            resolved_by: Some("u-1".to_owned()),
            created_at: Some(Timestamp::UNIX_EPOCH),
            updated_at: Some(Timestamp::UNIX_EPOCH),
            resolver: Some(Resolver {
                id: "u-1".to_owned(),
                name: "Root User".to_owned(),
                email: "root@example.com".to_owned(),
            }),
        }
    }

    #[laravel::test(app = create)]
    fn the_error_resource_prints_the_resolver_and_a_localized_status() {
        let presented = present_error(&sample_error(), "id");

        assert_eq!(presented["status"], json!("resolved"));
        assert_eq!(presented["status_label"], json!("Terselesaikan"));
        assert_eq!(presented["resolved_by"], json!({ "id": "u-1", "name": "Root User", "email": "root@example.com" }));
        assert_eq!(presented["context"], json!({}));
        assert_eq!(presented["created_at"], json!("1970-01-01T00:00:00+00:00"));
        assert!(presented["created_at_formatted"].is_string());
        assert!(presented["created_at_human"].is_string());
    }

    #[laravel::test(app = create)]
    fn a_missing_resolver_prints_null() {
        let mut sample = sample_error();
        sample.resolver = None;

        assert_eq!(present_error(&sample, "en")["resolved_by"], json!(null));
    }

    #[test]
    fn an_unknown_status_keeps_its_raw_value() {
        assert_eq!(status_label("archived", "en"), "archived");
    }
}
