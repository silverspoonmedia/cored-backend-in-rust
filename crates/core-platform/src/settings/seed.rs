//! `SettingsSeeder` and `LocalSettingsSeeder`: the two passes `DatabaseSeeder` runs.
//!
//! `SettingsSeeder` fills every key the catalog names and the table does not hold yet, so a
//! deploy literal becomes a row on first boot and an operator's later edit is never reverted.
//! `LocalSettingsSeeder` then upserts the Tier B overrides `config/settings-local.php` declares,
//! and only under `APP_ENV=local` — the overrides are developer ergonomics, not a deploy default.

use laravel::db::{self, col, values};
use serde_json::Value;

use super::catalog::definitions;
use super::database::DatabaseSettingsTable;
use super::repository::{CachedSettingsStore, SettingsStore};

/// `LocalSettingsSeeder`: the dev-only overrides, verbatim from `config/settings-local.php`.
pub const LOCAL_OVERRIDES: [(&str, &str); 1] = [("platform.notifications.delivery", "realtime")];

/// `SettingsSeeder::run()` over the host's `system_settings` table.
///
/// `firstOrCreate(['key' => …], [...])` writes `group`, `type` and the config cast value once
/// per key; the snapshot the reader serves is rebuilt afterward, which is what makes the seeded
/// values visible without a second request.
pub async fn seed() -> laravel::Result<()> {
    let store = CachedSettingsStore {
        table: DatabaseSettingsTable,
    };
    let now = crate::support::instant();

    for (key, definition) in definitions() {
        let exists = db::table("system_settings")
            .filter(col("key").eq(key.as_str()))
            .exists()
            .await?;

        if exists {
            continue;
        }

        db::table("system_settings")
            .insert(values! {
                key: key.as_str(),
                group: definition.group.as_str(),
                "type": definition.kind.as_str(),
                value: laravel::db::Json(definition.kind.cast(&super::catalog::config_default(&definition.config).unwrap_or(Value::Null))),
                is_locked: false,
                created_at: now,
                updated_at: now,
            })
            .await?;
    }

    store.rebuild_cache().await?;

    Ok(())
}

/// `LocalSettingsSeeder::run()`: `upsertMany($overrides)` when the environment is `local`.
///
/// Returns whether the overrides were applied, so the caller can log the same skip warning the
/// PHP seeder prints when `APP_ENV` is anything else.
pub async fn seed_local(environment: &str) -> laravel::Result<bool> {
    if environment != "local" {
        return Ok(false);
    }

    let store = CachedSettingsStore {
        table: DatabaseSettingsTable,
    };
    let rows: Vec<(String, Value)> = LOCAL_OVERRIDES
        .iter()
        .map(|(key, value)| ((*key).to_owned(), Value::String((*value).to_owned())))
        .collect();

    store.upsert_many(&rows, None).await?;

    Ok(true)
}
