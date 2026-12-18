use laravel::db::Transaction;

/// `product_analytics`, as PHP's `2026_07_21_200000_create_product_analytics_table.php`.
///
/// One counter per (product, tier, metric). `tier` defaults to `n/a` so a product that has no
/// tiers still counts, and the unique triple makes an increment an upsert.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("product_analytics", |table| {
            table.uuid("id").primary();
            table.string("product_key").length(64);
            table.string("tier").length(16).default("n/a");
            table.string("metric_key").length(64);
            table.big_integer("metric_value").default(0);
            table.timestamps();

            table.index(["product_key", "metric_key"]);
            table.unique(["product_key", "tier", "metric_key"]);
        })
        .await
}
