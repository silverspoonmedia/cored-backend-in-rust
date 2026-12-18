use laravel::db::Transaction;

/// The notification feed and its audience pivots, as PHP's
/// `2026_06_12_000001_create_activity_notifications_tables.php`.
///
/// One row per published notification, fanning out to the roles and users that receive it. A
/// read is a row in `activity_notification_reads`, so "unread" is the absence of that row rather
/// than a nullable column on the feed.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("activity_notifications", |table| {
            table.uuid("id").primary();
            table.string("type");
            table.json("data").nullable();
            table.string("action_route").nullable();
            table.json("action_params").nullable();
            table.timestamps();

            table.index("created_at");
            table.index("type");
        })
        .await?;

    tx.schema()
        .create("activity_notification_roles", |table| {
            table.uuid("notification_id");
            table.uuid("role_id");

            table
                .foreign("notification_id").references("activity_notifications", "id")
                .cascade_on_delete();
            table
                .foreign("role_id").references("roles", "id")
                .cascade_on_delete();
            table.primary(["notification_id", "role_id"]);
        })
        .await?;

    tx.schema()
        .create("activity_notification_users", |table| {
            table.uuid("notification_id");
            table.uuid("user_id");

            table
                .foreign("notification_id").references("activity_notifications", "id")
                .cascade_on_delete();
            table
                .foreign("user_id").references("users", "id")
                .cascade_on_delete();
            table.primary(["notification_id", "user_id"]);
        })
        .await?;

    tx.schema()
        .create("activity_notification_reads", |table| {
            table.uuid("notification_id");
            table.uuid("user_id");
            table.timestamp("read_at").nullable();

            table
                .foreign("notification_id").references("activity_notifications", "id")
                .cascade_on_delete();
            table
                .foreign("user_id").references("users", "id")
                .cascade_on_delete();
            table.primary(["notification_id", "user_id"]);
        })
        .await
}
