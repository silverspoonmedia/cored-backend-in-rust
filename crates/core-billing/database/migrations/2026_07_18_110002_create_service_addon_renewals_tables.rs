use laravel::db::Transaction;

/// `service_addon_renewals` and their lines, as PHP's
/// `2026_07_18_110002_create_service_addon_renewals_tables.php`.
///
/// A renewal groups the add-on lines bought together under one price picture: the display and
/// settlement amounts, the `fx_*` quote between them, and the billing end it extends from.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("service_addon_renewals", |table| {
            table.uuid("id").primary();
            table.uuid("user_id");
            table.string("status").length(32).default("pending");
            table.string("display_currency").length(3);
            table.decimal("display_amount", 15, 2);
            table.string("settlement_currency").length(3);
            table.decimal("settlement_amount", 15, 2);
            table.decimal("fx_rate", 18, 8).nullable();
            table.string("fx_provider").nullable();
            table.timestamp("fx_fetched_at").nullable();
            table.uuid("fx_rate_snapshot_id").nullable();
            table.timestamp("billing_ends_at_before").nullable();
            table.timestamp("period_start").nullable();
            table.timestamp("period_end").nullable();
            table.timestamps();

            table.index(["user_id", "status"]);
            table
                .foreign("user_id").references("users", "id")
                .cascade_on_delete();
        })
        .await?;

    tx.schema()
        .create("service_addon_renewal_lines", |table| {
            table.uuid("id").primary();
            table.uuid("service_addon_renewal_id");
            table.uuid("service_id");
            table.integer("quantity").default(1);
            table.decimal("unit_amount", 15, 2);
            table.decimal("line_amount", 15, 2);
            table.timestamps();

            table
                .foreign("service_addon_renewal_id").references("service_addon_renewals", "id")
                .cascade_on_delete();
            table
                .foreign("service_id").references("services", "id")
                .cascade_on_delete();
        })
        .await
}
