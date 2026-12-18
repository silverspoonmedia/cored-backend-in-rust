use laravel::db::Transaction;

/// `payment_channel_route_snapshots`, as PHP's
/// `2026_08_01_100001_create_payment_channel_route_snapshots_table.php`.
///
/// The fee picture of a channel route frozen at checkout time: an invoice keeps pointing at this
/// row after routing moves the live route, so the customer's fee cannot change retroactively.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("payment_channel_route_snapshots", |table| {
            table.uuid("id").primary();
            table.string("payment_channel_code").length(64);
            table.uuid("payment_gateway_id");
            table.string("provider_payment_type").length(64);
            table.string("provider_payment_channel").length(64).nullable();
            table.string("route_role").length(16);
            table.tiny_integer("settlement_days");
            table.integer("fee_flat").nullable();
            table.decimal("fee_percent", 5, 3).nullable();
            table.boolean("fee_vat_inclusive").default(false);
            table.string("policy_tag").length(64).nullable();
            table.timestamp("captured_at");
            table.timestamps();

            table.index(["payment_channel_code", "captured_at"]).name("pcrs_channel_captured_idx");
            table
                .foreign("payment_gateway_id").references("payment_gateways", "id")
                .restrict_on_delete();
        })
        .await
}
