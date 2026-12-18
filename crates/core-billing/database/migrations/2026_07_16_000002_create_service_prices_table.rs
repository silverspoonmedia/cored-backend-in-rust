use laravel::db::Transaction;

/// `service_prices`, as PHP's `2026_07_16_000002_create_service_prices_table.php`.
///
/// One price per (service, currency); the unique pair is what makes a currency lookup a single
/// row instead of a search.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("service_prices", |table| {
            table.uuid("id").primary();
            table.uuid("service_id");
            table.char("currency").length(3);
            table.decimal("amount", 15, 2);
            table.timestamps();

            table.index("currency");
            table.unique(["service_id", "currency"]);
            table
                .foreign("service_id").references("services", "id")
                .cascade_on_delete();
        })
        .await
}
