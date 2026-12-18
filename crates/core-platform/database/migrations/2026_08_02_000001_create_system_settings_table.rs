use laravel::db::Transaction;

/// `system_settings`, as PHP's `2026_08_02_000001_create_system_settings_table.php`.
///
/// One row per key: `group` scopes the settings screen, `type` drives the stored shape's
/// read-back, `is_locked` pins a Tier B value that no contributor may overwrite, and
/// `updated_by` names the user behind the last write.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("system_settings", |table| {
            table.string("key").primary();
            table.string("group");
            table.string("type");
            table.json("value");
            table.boolean("is_locked").default(false);
            table.uuid("updated_by").nullable();
            table.timestamps();

            table.index("group");
            table
                .foreign("updated_by").references("users", "id")
                .null_on_delete();
        })
        .await
}
