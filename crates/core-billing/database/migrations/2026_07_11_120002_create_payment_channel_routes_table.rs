use laravel::db::Transaction;

/// `payment_channel_routes`, as PHP's `2026_07_11_120002_create_payment_channel_routes_table.php`.
///
/// One row per (channel, gateway) path. `fee_flat` is whole rupiah (`int`) while `fee_percent`
/// keeps three decimals, and `fee_vat_inclusive` says whether the VAT is already inside
/// `fee_flat`. `route_role` marks the primary and the fallback member of a dual chain.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("payment_channel_routes", |table| {
            table.uuid("id").primary();
            table.uuid("payment_channel_id");
            table.uuid("payment_gateway_id");
            table.string("provider_payment_type").length(64);
            table.string("provider_payment_channel").length(64).nullable();
            table.integer("priority").default(0);
            table.string("route_role").length(16).default("primary");
            table.tiny_integer("settlement_days").default(2);
            table.integer("fee_flat").nullable();
            table.decimal("fee_percent", 5, 3).nullable();
            table.boolean("fee_vat_inclusive").default(false);
            table.string("policy_tag").length(64).nullable();
            table.boolean("is_policy_managed").default(true);
            table.boolean("is_active").default(true);
            table.timestamps();

            table.index(["payment_channel_id", "is_active", "priority"]).name("pcr_channel_active_priority_idx");
            table.unique(["payment_channel_id", "payment_gateway_id"]).name("pcr_channel_gateway_unique");
            table
                .foreign("payment_channel_id").references("payment_channels", "id")
                .cascade_on_delete();
            table
                .foreign("payment_gateway_id").references("payment_gateways", "id")
                .restrict_on_delete();
        })
        .await
}
