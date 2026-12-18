//! `Services\NotificationAudienceService`: the admin's per-type audience form.
//!
//! `list_presented()` answers one row per catalogue type in declaration order — a type with no
//! stored setting renders the enum's defaults, so the form is complete before anything is
//! seeded. `update()` is first-or-create: the flag is forced, both pivots replaced, and the
//! cached snapshot flushed, so the next emit sees the new audience.

use laravel::db::{self, col};
use serde_json::{Map, Value};

use core_platform::identity::GUARD;
use core_platform::localization;

use super::kind::NotificationType;
use super::repository::DatabaseTypeSettingStore;

/// `NotificationAudienceService`.
#[derive(Debug, Clone, Copy, Default)]
pub struct NotificationAudienceService {
    settings: DatabaseTypeSettingStore,
}

impl NotificationAudienceService {
    pub fn new() -> Self {
        Self::default()
    }

    /// `listPresented()`: every catalogue type, in declaration order.
    pub async fn list_presented(&self, locale: &str) -> laravel::Result<Vec<Value>> {
        let stored = self.settings.fresh().await?;

        Ok(NotificationType::ALL
            .iter()
            .map(|kind| present(*kind, stored.get(kind.value()), locale))
            .collect())
    }

    /// `presentType()`: one type, or `None` when the string is not a catalogue type.
    pub async fn present_type(&self, r#type: &str, locale: &str) -> laravel::Result<Option<Value>> {
        let Some(kind) = NotificationType::parse(r#type) else {
            return Ok(None);
        };

        Ok(Some(present(kind, self.settings.find(r#type).await?.as_ref(), locale)))
    }

    /// `update()`: force the flag, sync both audiences, and present the fresh row.
    pub async fn update(
        &self,
        r#type: &str,
        notify_subject_user: bool,
        role_names: &[String],
        user_ids: &[String],
        locale: &str,
    ) -> laravel::Result<Option<Value>> {
        let Some(kind) = NotificationType::parse(r#type) else {
            return Ok(None);
        };

        self.settings.first_or_create(r#type, notify_subject_user).await?;
        self.settings.set_notify_subject_user(r#type, notify_subject_user).await?;
        self.settings.sync_roles(r#type, role_names).await?;
        self.settings.sync_users(r#type, user_ids).await?;

        Ok(Some(present(kind, self.settings.find(r#type).await?.as_ref(), locale)))
    }

    /// `assignableRoles()`: the `api` guard's roles, by level, `{id, name}`.
    pub async fn assignable_roles(&self) -> laravel::Result<Vec<Value>> {
        #[derive(laravel::db::FromRow)]
        struct Role {
            id: String,
            name: String,
        }

        let roles: Vec<Role> = db::table("roles")
            .select(["id", "name"])
            .filter(col("guard_name").eq(GUARD))
            .order_by(col("level").asc())
            .get()
            .await?;

        Ok(roles
            .into_iter()
            .map(|role| {
                let mut object = Map::new();
                object.insert("id".to_owned(), Value::String(role.id));
                object.insert("name".to_owned(), Value::String(role.name));
                Value::Object(object)
            })
            .collect())
    }
}

/// `present()`: the form row — defaults when no setting row exists yet.
fn present(kind: NotificationType, stored: Option<&super::repository::Audience>, locale: &str) -> Value {
    let mut object = Map::new();
    object.insert("type".to_owned(), Value::String(kind.value().to_owned()));
    object.insert("label".to_owned(), Value::String(localization::get(locale, &kind.message_key())));
    object.insert("icon".to_owned(), Value::String(kind.icon().to_owned()));
    object.insert(
        "notify_subject_user".to_owned(),
        Value::Bool(stored.is_some_and(|audience| audience.notify_subject_user)),
    );
    object.insert(
        "roles".to_owned(),
        match stored {
            Some(audience) => strings(&audience.roles),
            None => strings(&kind.default_roles().iter().map(|role| (*role).to_owned()).collect::<Vec<_>>()),
        },
    );
    object.insert(
        "users".to_owned(),
        strings(&stored.map(|audience| audience.users.clone()).unwrap_or_default()),
    );

    Value::Object(object)
}

fn strings(values: &[String]) -> Value {
    Value::Array(values.iter().cloned().map(Value::String).collect())
}
