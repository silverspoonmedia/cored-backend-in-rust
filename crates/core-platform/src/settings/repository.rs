use laravel::cache;
use serde_json::Value;

use super::catalog;

/// The `system_settings` row, as the repository reads and writes it.
///
/// PHP's `SystemSetting` model is a thin row under a string primary key. The Rust port
/// keeps it a plain struct with no table access of its own, so the repository is the only
/// code that names the table — which is what lets the reader and the service be tested
/// against a fake without a database.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemSettingRow {
    pub key: String,
    pub group: String,
    pub kind: String,
    /// PHP stores `value` as a JSON column, so a string is quoted on the way out and an
    /// integer is bare: `5` stays `5`, `"buyer"` becomes `"buyer"`.
    pub value: Value,
    pub is_locked: bool,
    pub updated_by: Option<String>,
}

/// `SystemSettingRepositoryInterface`: the snapshot the reader and the service share.
///
/// The snapshot is the whole `system_settings` table cast through the catalog, cached
/// forever under one key and rebuilt after every write — PHP's `rebuildCache()`. A read
/// that finds no cached array rebuilds it, and a missing table answers an empty snapshot
/// so an un-migrated install falls back to config literals instead of failing.
#[async_trait::async_trait]
pub trait SettingsStore: Send + Sync {
    /// Every stored setting, cast to its registry type.
    async fn snapshot(&self) -> laravel::Result<Snapshot>;

    /// Replace or insert the given keys, then rebuild the snapshot.
    async fn upsert_many(&self, values: &[(String, Value)], updated_by: Option<&str>) -> laravel::Result<()>;

    /// Drop the cached snapshot.
    async fn flush_cache(&self) -> laravel::Result<()>;
}

/// One key's cast value, keyed by registry key.
///
/// The value is `serde_json::Value` because PHP's default is `mixed`: the catalog has no
/// single Rust type that covers an int, a float, a bool, a string and a list. Callers that
/// know their key ask the catalog for the typed view.
pub type Snapshot = std::collections::BTreeMap<String, Value>;

/// The cache key PHP uses, so the vocabulary matches even though the stores differ.
pub const SNAPSHOT_CACHE_KEY: &str = "system_settings.snapshot";

/// The framework has no `forever`, so "forever" is a lifetime no deploy outlives.
const FOREVER: u64 = 60 * 60 * 24 * 365 * 100;

/// The Eloquent repository's Rust half: rows in `system_settings`, the snapshot in the cache.
///
/// `rebuildCache()` is `Cache::forever`, so the snapshot never expires on its own; every
/// write and every `flushCache()` is what makes it fresh. `CACHE_STORE=memory` therefore
/// behaves like a per-process cache, which is the same shape PHP's `array`-like store has
/// in a test.
pub struct CachedSettingsStore<S: SettingsTable> {
    pub table: S,
}

/// Row access, split from the cache so a test can use a fake table.
#[async_trait::async_trait]
pub trait SettingsTable: Send + Sync {
    async fn rows(&self) -> laravel::Result<Vec<SystemSettingRow>>;

    /// `updateOrCreate`: insert when the key is absent, otherwise update group, type, value
    /// and `updated_by` (Laravel's `updateOrCreate` touches `updated_at` on both paths).
    async fn upsert(&self, row: SystemSettingRow) -> laravel::Result<()>;

    /// `Schema::hasTable('system_settings')`.
    async fn exists(&self) -> laravel::Result<bool>;
}

#[async_trait::async_trait]
impl<S: SettingsTable> SettingsStore for CachedSettingsStore<S> {
    async fn snapshot(&self) -> laravel::Result<Snapshot> {
        if let Some(snapshot) = cache::get::<Snapshot>(SNAPSHOT_CACHE_KEY).await? {
            return Ok(snapshot);
        }

        if !self.table.exists().await? {
            return Ok(Snapshot::new());
        }

        self.rebuild_cache().await
    }

    async fn upsert_many(&self, values: &[(String, Value)], updated_by: Option<&str>) -> laravel::Result<()> {
        for (key, raw) in values {
            let Some(definition) = catalog::get(key) else {
                continue;
            };

            let value = definition.kind.cast(raw);
            self.table
                .upsert(SystemSettingRow {
                    key: key.clone(),
                    group: definition.group.clone(),
                    kind: definition.kind.as_str().to_owned(),
                    value,
                    is_locked: false,
                    updated_by: updated_by.map(str::to_owned),
                })
                .await?;
        }

        self.rebuild_cache().await?;

        Ok(())
    }

    async fn flush_cache(&self) -> laravel::Result<()> {
        cache::forget(SNAPSHOT_CACHE_KEY).await?;

        Ok(())
    }
}

impl<S: SettingsTable> CachedSettingsStore<S> {
    /// `buildSnapshot()` + `Cache::forever()`.
    pub async fn rebuild_cache(&self) -> laravel::Result<Snapshot> {
        let snapshot = self.build_snapshot().await?;
        cache::put(SNAPSHOT_CACHE_KEY, &snapshot, std::time::Duration::from_secs(FOREVER)).await?;

        Ok(snapshot)
    }

    /// Cast each row through the catalog; a row whose key has no definition falls back to
    /// the type stored in its own `type` column, then to `string` — PHP's exact order.
    async fn build_snapshot(&self) -> laravel::Result<Snapshot> {
        let mut snapshot = Snapshot::new();

        for row in self.table.rows().await? {
            let definition = catalog::get(&row.key);
            let kind = definition
                .map(|definition| definition.kind)
                .or_else(|| super::SettingType::parse(&row.kind))
                .unwrap_or(super::SettingType::String);

            snapshot.insert(row.key, kind.cast(&row.value));
        }

        Ok(snapshot)
    }
}
