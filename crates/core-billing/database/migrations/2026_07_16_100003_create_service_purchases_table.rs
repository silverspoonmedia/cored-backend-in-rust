use laravel::db::Transaction;

/// `service_purchases`, as PHP's `2026_07_16_100003_create_service_purchases_table.php`.
///
/// The immutable price record of one checkout: what the buyer saw (`display_*`), what settles
/// (`settlement_*`), the `fx_*` quote that bridged them, and the credit and surplus arithmetic.
/// `fx_rate_snapshot_id` points at the frozen rate, and `previous_entitlement_id` at the grant a
/// change-type purchase replaces.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("service_purchases", |table| {
            table.uuid("id").primary();
            table.uuid("user_id");
            table.uuid("service_id");
            table.small_integer("quantity").default(1);
            table.char("display_currency").length(3);
            table.decimal("display_amount", 15, 2);
            table.decimal("list_amount", 15, 2).nullable();
            table.decimal("credit_amount", 15, 2).default(0);
            table.decimal("charge_amount", 15, 2).nullable();
            table.integer("surplus_days").default(0);
            table.uuid("previous_entitlement_id").nullable();
            table.char("settlement_currency").length(3).default("IDR");
            table.decimal("settlement_amount", 15, 2);
            table.decimal("fx_rate", 18, 8).nullable();
            table.string("fx_provider").length(64).nullable();
            table.timestamp("fx_fetched_at").nullable();
            table.uuid("fx_rate_snapshot_id").nullable();
            table.string("status").length(32).default("pending");
            table.string("change_type").length(32).nullable();
            table.timestamp("period_start").nullable();
            table.timestamp("period_end").nullable();
            table.timestamps();

            table.index("status");
            table.index(["user_id", "service_id"]);
            table
                .foreign("user_id").references("users", "id")
                .cascade_on_delete();
            table
                .foreign("service_id").references("services", "id")
                .restrict_on_delete();
            table
                .foreign("fx_rate_snapshot_id").references("exchange_rate_snapshots", "id")
                .null_on_delete();
        })
        .await
}
