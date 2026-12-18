use laravel::db::Transaction;

/// `product_domain_visibilities`, as PHP's
/// `2026_07_24_100000_create_product_domain_visibilities_table.php`.
///
/// One visibility (`public`, `members`, …) per product; the unique `product_key` is the policy
/// the domain-access gate reads.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("product_domain_visibilities", |table| {
            table.uuid("id").primary();
            table.string("product_key").length(64).unique();
            table.string("visibility").length(16).default("public");
            table.timestamps();
        })
        .await
}
