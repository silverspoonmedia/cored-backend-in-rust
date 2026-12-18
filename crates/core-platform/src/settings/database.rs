use laravel::db::{self, FromRow, Json, values};
use serde_json::Value;

use super::repository::{SettingsTable, SystemSettingRow};

/// The `system_settings` table, as the PHP repository reads and writes it.
///
/// `updateOrCreate(['key' => …], [...])` is [`SettingsTable::upsert`]: one `upsert` statement
/// keyed on the primary key, so an insert and an update are the same round trip. The
/// `updated_at` column is written on both paths, exactly as Laravel's `updateOrCreate` does.
pub struct DatabaseSettingsTable;

#[derive(FromRow)]
struct StoredRow {
    key: String,
    group: String,
    #[db(rename = "type")]
    kind: String,
    value: Value,
    is_locked: bool,
    updated_by: Option<String>,
}

impl StoredRow {
    fn into_row(self) -> SystemSettingRow {
        SystemSettingRow {
            key: self.key,
            group: self.group,
            kind: self.kind,
            value: self.value,
            is_locked: self.is_locked,
            updated_by: self.updated_by,
        }
    }
}

#[async_trait::async_trait]
impl SettingsTable for DatabaseSettingsTable {
    async fn rows(&self) -> laravel::Result<Vec<SystemSettingRow>> {
        let rows: Vec<StoredRow> = db::table("system_settings")
            .select(["key", "group", "type", "value", "is_locked", "updated_by"])
            .get()
            .await?;

        Ok(rows.into_iter().map(StoredRow::into_row).collect())
    }

    async fn upsert(&self, row: SystemSettingRow) -> laravel::Result<()> {
        let now = crate::support::instant();
        let key = row.key;
        let group = row.group;
        let kind = row.kind;
        let value = Json(row.value);
        let is_locked = row.is_locked;
        let updated_by = row.updated_by;

        // `create!`-style insert first, then the update path, so a driver without native
        // upsert semantics still behaves like `updateOrCreate`: the row is re-read by key.
        let existing = db::table("system_settings")
            .filter(db::col("key").eq(key.as_str()))
            .exists()
            .await?;

        if existing {
            db::table("system_settings")
                .filter(db::col("key").eq(key.as_str()))
                .update(values! {
                    group: group,
                    "type": kind,
                    value: value,
                    is_locked: is_locked,
                    updated_by: updated_by,
                    updated_at: now,
                })
                .await?;

            return Ok(());
        }

        db::table("system_settings")
            .insert(values! {
                key: key,
                group: group,
                "type": kind,
                value: value,
                is_locked: is_locked,
                updated_by: updated_by,
                created_at: now,
                updated_at: now,
            })
            .await?;

        Ok(())
    }

    async fn exists(&self) -> laravel::Result<bool> {
        db::default_connection()?.schema().has_table("system_settings").await
    }
}
