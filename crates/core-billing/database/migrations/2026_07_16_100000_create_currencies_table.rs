use laravel::db::Transaction;

/// `currencies`, as PHP's `2026_07_16_100000_create_currencies_table.php`.
///
/// `code` is the ISO-4217 primary key. `decimal_places` drives display rounding (IDR keeps
/// whole rupiah), `is_active` gates the catalog, and `is_settlement` marks the currency money
/// actually settles in.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("currencies", |table| {
            table.char("code").length(3).primary();
            table.string("name");
            table.string("symbol").length(16).nullable();
            table.tiny_integer("decimal_places").default(2);
            table.boolean("is_active").default(true);
            table.boolean("is_settlement").default(false);
            table.timestamps();
        })
        .await
}
