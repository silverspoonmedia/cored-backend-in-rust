//! `NotificationTypeSettingRepository`: per-type audiences, with the cached snapshot
//! `resolveAudience()` reads at emit time.
//!
//! The snapshot caches plain primitives keyed by type, never hydrated rows: a persistent store
//! serializes whatever it is handed, and a model graph that outlives a relation change is the
//! bug the oracle's comment warns about. Primitives are immune.

use std::collections::BTreeMap;

use laravel::db::{self, col, values};
use laravel::str;
use serde::{Deserialize, Serialize};

use super::kind::NotificationType;

/// `private const CACHE_KEY`.
pub const SNAPSHOT_CACHE_KEY: &str = "notification_type_settings.snapshot";

/// One type's stored audience, as the cache holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Audience {
    pub notify_subject_user: bool,
    pub roles: Vec<String>,
    pub users: Vec<String>,
}

/// `NotificationTypeSettingRepository`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DatabaseTypeSettingStore;

impl DatabaseTypeSettingStore {
    /// `freshSettings()`: every setting row with its audiences, keyed by type.
    pub async fn fresh(&self) -> laravel::Result<BTreeMap<String, Audience>> {
        let types: Vec<String> = db::table("notification_type_settings")
            .select(["type"])
            .pluck("type")
            .await?;

        let mut settings = BTreeMap::new();
        for setting in types {
            settings.insert(setting.clone(), self.audience_of(&setting).await?);
        }

        Ok(settings)
    }

    /// `findByType()`: one row's audience, or `None`.
    pub async fn find(&self, setting: &str) -> laravel::Result<Option<Audience>> {
        let exists: Option<String> = db::table("notification_type_settings")
            .select(["type"])
            .filter(col("type").eq(setting))
            .value("type")
            .await?;

        match exists {
            Some(_) => Ok(Some(self.audience_of(setting).await?)),
            None => Ok(None),
        }
    }

    /// `syncRoles($setting, $idsOrNames)`: replace the role audience on the `api` guard.
    pub async fn sync_roles(&self, setting: &str, ids_or_names: &[String]) -> laravel::Result<()> {
        let setting_id = self.setting_id(setting).await?;
        db::table("notification_type_setting_roles")
            .filter(col("setting_id").eq(setting_id.as_str()))
            .delete()
            .await?;

        if ids_or_names.is_empty() {
            return self.flush().await;
        }

        let list = ids_or_names.to_vec();
        let role_ids: Vec<String> = db::table("roles")
            .select(["id"])
            .filter(col("guard_name").eq(core_platform::identity::GUARD))
            .filter(col("id").is_in(list.clone()) | col("name").is_in(list))
            .pluck("id")
            .await?;

        for role_id in role_ids {
            db::table("notification_type_setting_roles")
                .insert(values! { setting_id: setting_id.as_str(), role_id: role_id.as_str() })
                .await?;
        }

        self.flush().await
    }

    /// `syncUsers($setting, $userIds)`.
    pub async fn sync_users(&self, setting: &str, user_ids: &[String]) -> laravel::Result<()> {
        let setting_id = self.setting_id(setting).await?;
        db::table("notification_type_setting_users")
            .filter(col("setting_id").eq(setting_id.as_str()))
            .delete()
            .await?;

        let mut user_ids = user_ids.to_vec();
        user_ids.sort();
        user_ids.dedup();
        for user_id in &user_ids {
            db::table("notification_type_setting_users")
                .insert(values! { setting_id: setting_id.as_str(), user_id: user_id.as_str() })
                .await?;
        }

        self.flush().await
    }

    /// `resolveAudience()`: the roles and users an emit fans out to.
    ///
    /// An explicit `override_roles` wins; otherwise the stored audience's roles; otherwise the
    /// type's defaults. Users are the caller's list plus the stored targets, plus the subject
    /// user when the type says so and `data` names one.
    pub async fn resolve_audience(
        &self,
        kind: NotificationType,
        data: &serde_json::Value,
        override_roles: Option<&[String]>,
        override_users: &[String],
    ) -> laravel::Result<Audience> {
        let snapshot = self.snapshot().await?;
        let setting = snapshot.get(kind.value());

        let roles = match (override_roles, setting) {
            (Some(roles), _) => roles.to_vec(),
            (None, Some(audience)) => audience.roles.clone(),
            (None, None) => kind.default_roles().iter().map(|role| (*role).to_owned()).collect(),
        };

        let mut users = override_users.to_vec();
        if let Some(audience) = setting {
            users.extend(audience.users.iter().cloned());

            if audience.notify_subject_user
                && let Some(subject) = data.get("subject_user_id").and_then(serde_json::Value::as_str)
                && !subject.is_empty()
            {
                users.push(subject.to_owned());
            }
        }

        users.sort();
        users.dedup();

        Ok(Audience {
            notify_subject_user: setting.is_some_and(|audience| audience.notify_subject_user),
            roles,
            users,
        })
    }

    /// `snapshot()`: `Cache::rememberForever(CACHE_KEY, …)` over primitives keyed by type.
    pub async fn snapshot(&self) -> laravel::Result<BTreeMap<String, Audience>> {
        if let Some(cached) = laravel::cache::get::<BTreeMap<String, Audience>>(SNAPSHOT_CACHE_KEY).await? {
            return Ok(cached);
        }

        let fresh = self.fresh().await?;
        laravel::cache::put(SNAPSHOT_CACHE_KEY, &fresh, std::time::Duration::from_secs(FOREVER_SECONDS)).await?;

        Ok(fresh)
    }

    /// `flushCache()`.
    pub async fn flush(&self) -> laravel::Result<()> {
        laravel::cache::forget(SNAPSHOT_CACHE_KEY).await.map(|_| ())
    }

    /// `firstOrCreate(['type' => …], …)`, keeping an existing row's flag as it was.
    pub async fn first_or_create(&self, setting: &str, notify_subject_user: bool) -> laravel::Result<String> {
        if let Some(id) = db::table("notification_type_settings")
            .select(["id"])
            .filter(col("type").eq(setting))
            .value::<String>("id")
            .await?
        {
            return Ok(id);
        }

        let id = str::uuid7().to_string();
        let now = core_platform::support::instant();
        db::table("notification_type_settings")
            .insert(values! {
                id: id.as_str(),
                "type": setting,
                notify_subject_user: notify_subject_user,
                created_at: now,
                updated_at: now,
            })
            .await?;

        Ok(id)
    }

    /// `forceFill(['notify_subject_user' => …])->save()`.
    pub async fn set_notify_subject_user(&self, setting: &str, enabled: bool) -> laravel::Result<()> {
        db::table("notification_type_settings")
            .filter(col("type").eq(setting))
            .update(values! { notify_subject_user: enabled, updated_at: core_platform::support::instant() })
            .await?;

        self.flush().await
    }

    async fn audience_of(&self, setting: &str) -> laravel::Result<Audience> {
        let row: Option<Row> = db::table("notification_type_settings")
            .select(["notify_subject_user"])
            .filter(col("type").eq(setting))
            .first()
            .await?;

        let Some(row) = row else {
            return Ok(Audience::default());
        };

        let setting_id = self.setting_id(setting).await?;

        let roles: Vec<String> = db::table("notification_type_setting_roles")
            .join("roles", col("roles.id").eq(col("notification_type_setting_roles.role_id")))
            .select(["roles.name"])
            .filter(col("notification_type_setting_roles.setting_id").eq(setting_id.as_str()))
            .pluck("name")
            .await?;

        let users: Vec<String> = db::table("notification_type_setting_users")
            .select(["user_id"])
            .filter(col("setting_id").eq(setting_id.as_str()))
            .pluck("user_id")
            .await?;

        Ok(Audience { notify_subject_user: row.notify_subject_user, roles, users })
    }

    async fn setting_id(&self, setting: &str) -> laravel::Result<String> {
        db::table("notification_type_settings")
            .select(["id"])
            .filter(col("type").eq(setting))
            .value::<String>("id")
            .await?
            .ok_or_else(|| laravel::Error::msg("Resource not found."))
    }
}

#[derive(Debug, laravel::db::FromRow)]
struct Row {
    notify_subject_user: bool,
}

/// `rememberForever` sits on the same horizon the settings snapshot uses.
const FOREVER_SECONDS: u64 = 60 * 60 * 24 * 365;
