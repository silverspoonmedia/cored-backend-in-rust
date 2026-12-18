use laravel::db::Transaction;

/// `exchange_rate_snapshots`, as PHP's `2026_07_16_100002_create_exchange_rate_snapshots_table.php`.
///
/// A rate is frozen with its provider and fetch instant so a purchase can point back at the
/// exact quote it was priced with, even after the next fetch moves the live rate.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("exchange_rate_snapshots", |table| {
            table.uuid("id").primary();
            table.char("base_currency").length(3);
            table.char("quote_currency").length(3);
            table.decimal("rate", 18, 8);
            table.string("provider").length(64);
            table.date("as_of_date").nullable();
            table.timestamp("fetched_at");
            table.json("source_payload").nullable();
            table.timestamps();

            table
                .index(["base_currency", "quote_currency", "provider", "fetched_at"])
                .name("fx_snapshots_pair_provider_fetched_idx");
            table
                .foreign("base_currency").references("currencies", "code")
                .cascade_on_update();
            table
                .foreign("quote_currency").references("currencies", "code")
                .cascade_on_update();
        })
        .await
}
