use laravel::db::Transaction;

/// `service_entitlements`, as PHP's `2026_07_16_100004_create_service_entitlements_table.php`.
///
/// The grant a fulfilled purchase produces: active until `ends_at`, then inside a grace window
/// until `grace_ends_at`. `unique(user_id, service_id)` is what makes "the current grant" a
/// single row, and `source_purchase_id` points back at the purchase that created it.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("service_entitlements", |table| {
            table.uuid("id").primary();
            table.uuid("user_id");
            table.uuid("service_id");
            table.string("status").length(32);
            table.integer("quantity").default(1);
            table.timestamp("starts_at").nullable();
            table.timestamp("ends_at").nullable();
            table.timestamp("grace_ends_at").nullable();
            table.timestamp("grace_notified_at").nullable();
            table.uuid("source_purchase_id").nullable();
            table.timestamps();

            table.index(["status", "ends_at"]);
            table.index(["status", "grace_ends_at"]);
            table.unique(["user_id", "service_id"]);
            table
                .foreign("user_id").references("users", "id")
                .cascade_on_delete();
            table
                .foreign("service_id").references("services", "id")
                .cascade_on_delete();
            table
                .foreign("source_purchase_id").references("service_purchases", "id")
                .null_on_delete();
        })
        .await
}
