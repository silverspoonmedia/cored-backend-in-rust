use laravel::db::Transaction;

/// Payment gateways, as PHP's `2026_07_10_000001_create_payment_gateways_table.php`.
///
/// `name` is the driver key (`midtrans`, `ipaymu`); `priority` orders the fallback chain a
/// channel walks when its primary route fails.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("payment_gateways", |table| {
            table.uuid("id").primary();
            table.string("name").unique();
            table.string("display_name");
            table.boolean("is_active").default(true).index();
            table.integer("priority").default(0);
            table.timestamps();
        })
        .await
}
