use laravel::db::Transaction;

/// Per-type notification settings, as PHP's
/// `2026_06_22_000001_create_notification_type_settings_tables.php`.
///
/// `type` is unique: one setting row per notification type. `notify_subject_user` decides
/// whether the person the event is about also receives it; the role and user pivots widen or pin
/// the audience beyond that default.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("notification_type_settings", |table| {
            table.uuid("id").primary();
            table.string("type").unique();
            table.boolean("notify_subject_user").default(false);
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("notification_type_setting_roles", |table| {
            table.uuid("setting_id");
            table.uuid("role_id");

            table
                .foreign("setting_id").references("notification_type_settings", "id")
                .cascade_on_delete();
            table
                .foreign("role_id").references("roles", "id")
                .cascade_on_delete();
            table.primary(["setting_id", "role_id"]);
        })
        .await?;

    tx.schema()
        .create("notification_type_setting_users", |table| {
            table.uuid("setting_id");
            table.uuid("user_id");

            table
                .foreign("setting_id").references("notification_type_settings", "id")
                .cascade_on_delete();
            table
                .foreign("user_id").references("users", "id")
                .cascade_on_delete();
            table.primary(["setting_id", "user_id"]);
        })
        .await
}
