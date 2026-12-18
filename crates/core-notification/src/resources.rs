//! `Http\Resources\NotificationResource`: one feed row as the bell renders it.
//!
//! The message is the type's localized template with the row's `data` interpolated, resolved
//! in the caller's locale at read time — a stored row never carries prose, so a locale switch
//! rewrites the whole feed. An unknown type yields an empty message and the generic bell icon
//! rather than an error: a row written by a newer release must not break the list.

use laravel::time::Timestamp;
use serde_json::{Map, Value};

use core_platform::localization;

use super::model::ActivityNotification;

/// `NotificationResource::toArray()`.
pub fn present(notification: &ActivityNotification, locale: &str) -> Value {
    let kind = notification.kind();

    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(notification.id.clone()));
    object.insert("type".to_owned(), Value::String(notification.r#type.clone()));
    object.insert("message".to_owned(), Value::String(message(kind, notification, locale)));
    object.insert(
        "icon".to_owned(),
        Value::String(kind.map_or("bi bi-bell", |kind| kind.icon()).to_owned()),
    );
    object.insert("action_route".to_owned(), option_string(&notification.action_route));
    object.insert("action_params".to_owned(), notification.action_params());
    object.insert("is_read".to_owned(), Value::Bool(notification.is_read));
    insert_dates(&mut object, notification.created_at, locale);

    Value::Object(object)
}

/// `resolveMessage()`: the template with only the row's string and numeric data substituted.
fn message(kind: Option<super::kind::NotificationType>, notification: &ActivityNotification, locale: &str) -> String {
    let Some(kind) = kind else {
        return String::new();
    };

    let owned = notification.replacements();
    let replacements: Vec<(&str, String)> =
        owned.iter().map(|(key, value)| (key.as_str(), value.clone())).collect();

    localization::get_with(locale, &kind.message_key(), &replacements)
}

/// `FormatsPresentation::dateFields()`: ISO, formatted, and human variants beside the raw key.
fn insert_dates(object: &mut Map<String, Value>, created_at: Option<Timestamp>, locale: &str) {
    object.insert("created_at".to_owned(), option_string(&created_at.map(|at| at.to_string())));
    object.insert(
        "created_at_formatted".to_owned(),
        option_string(&core_platform::support::presentation::date::formatted(created_at, locale)),
    );
    object.insert(
        "created_at_human".to_owned(),
        option_string(&core_platform::support::presentation::date::human(created_at, locale)),
    );
}

fn option_string(value: &Option<String>) -> Value {
    value.clone().map_or(Value::Null, Value::String)
}

#[cfg(test)]
mod tests {
    use super::*;

    use laravel::foundation::Application;

    use super::super::kind::NotificationType;

    fn create() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_env("DATABASE_URL", "sqlite::memory:")
            .with_providers(|providers| {
                providers.add(core_platform::PlatformServiceProvider);
                providers.add(crate::NotificationServiceProvider);
            })
            .refresh_database()
            .create()
    }
    fn row(r#type: &str, data: Option<Value>) -> ActivityNotification {
        ActivityNotification {
            id: "n-1".into(),
            r#type: r#type.into(),
            data,
            action_route: None,
            action_params: None,
            created_at: Some("2026-01-01T00:00:00Z".parse().expect("instant")),
            updated_at: None,
            roles: Vec::new(),
            target_users: Vec::new(),
            is_read: true,
        }
    }

    #[laravel::test(app = create)]
    fn a_known_type_interpolates_its_template(_app: Application) {
        localization::ensure_loaded();
        let notification = row(
            "user_created",
            Some(serde_json::json!({ "name": "Ayu", "email": "ayu@example.test", "actor": "Root" })),
        );

        let presented = present(&notification, "en");

        assert_eq!(
            presented["message"],
            "A new user Ayu (ayu@example.test) was added by Root."
        );
        assert_eq!(presented["icon"], "bi bi-person-plus");
        assert_eq!(presented["is_read"], true);
        assert_eq!(presented["action_params"], serde_json::json!([]));
    }

    #[laravel::test(app = create)]
    fn an_unknown_type_is_an_empty_message_and_the_generic_bell(_app: Application) {
        localization::ensure_loaded();
        let presented = present(&row("from_a_newer_release", None), "en");

        assert_eq!(presented["message"], "");
        assert_eq!(presented["icon"], "bi bi-bell");
    }

    #[laravel::test(app = create)]
    fn the_message_follows_the_callers_locale(_app: Application) {
        localization::ensure_loaded();
        let notification = row(
            "user_deleted",
            Some(serde_json::json!({ "name": "Budi", "email": "budi@example.test", "actor": "Admin" })),
        );

        assert_eq!(
            present(&notification, "id")["message"],
            "Admin menghapus pengguna Budi (budi@example.test)."
        );
        assert_ne!(NotificationType::UserCreated.icon(), "bi bi-bell");
    }
}
