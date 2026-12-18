//! Settings: the catalog, the snapshot chain, the reader, and the admin write path.
//!
//! Ported from `App\Support\Settings` in `silverspoonmedia/platform`. The chain is the
//! point of the subsystem:
//!
//! | Tier | Lives in | Read by | Changed by |
//! | --- | --- | --- | --- |
//! | A | the config literal / a secret in env | `catalog::config_default` | a deploy |
//! | B | the `system_settings` row | [`SettingsStore::snapshot`] | the admin form |
//! | C | a secret column the encryption module owns | — (F1d) | — |
//!
//! A reader walks B, then A, and never the other way: an operator's edit outranks a deploy
//! literal, which is why `SettingsSeeder` only `firstOrCreate`s and never overwrites.
//!
//! The catalog is the registry the admin form is built from — a key the catalog does not
//! name is a 422, not a stored row, so a typo cannot become a setting.

mod catalog;
mod database;
mod form;
mod kind;
mod repository;
pub mod seed;
mod service;

pub use catalog::{
    Contributor, Definition, config_default, config_path_index, definitions, for_group, get, groups, register,
};
pub use database::DatabaseSettingsTable;
pub use form::{PayloadField, Rule, RuleKind, alias, normalize_arrays, payload_for, rules_for, validate_group};
pub use kind::{Incoming, SettingType, is_boolean, is_integer, is_numeric};
pub use repository::{
    CachedSettingsStore, SNAPSHOT_CACHE_KEY, SettingsStore, SettingsTable, Snapshot, SystemSettingRow,
};
pub use seed as settings_seeder;
pub use service::{PresentedSetting, SettingsReader, SettingsService};

/// `setting($key, $default)` — the helper handlers call.
pub async fn setting<S: SettingsStore>(
    store: &S,
    key: &str,
    default: Option<serde_json::Value>,
) -> laravel::Result<Option<serde_json::Value>> {
    SettingsReader::new(store).get(key, default).await
}

/// `setting_config($path, $default)` — the helper for a config path the registry knows.
pub async fn setting_config<S: SettingsStore>(
    store: &S,
    path: &str,
    default: Option<serde_json::Value>,
) -> laravel::Result<Option<serde_json::Value>> {
    SettingsReader::new(store).config(path, default).await
}

/// `SettingsSeeder`: fill every unset key from its config literal on first deploy.
/// `firstOrCreate` semantics is what makes the seeder idempotent without reverting an
/// operator's change: a key that already has a row is left alone on every re-run.
pub async fn seed_defaults<S: SettingsStore>(store: &S) -> laravel::Result<usize> {
    let snapshot = store.snapshot().await?;
    let mut written = Vec::new();

    for (key, definition) in catalog::definitions() {
        if snapshot.contains_key(&key) {
            continue;
        }

        let value = definition
            .kind
            .cast(&catalog::config_default(&definition.config).unwrap_or(serde_json::Value::Null));

        written.push((key, value));
    }

    let count = written.len();
    if count > 0 {
        store.upsert_many(&written, None).await?;
    }

    Ok(count)
}
