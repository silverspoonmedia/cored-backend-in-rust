use laravel::db::Transaction;

/// `payment_channels`, as PHP's `2026_07_11_120001_create_payment_channels_table.php`.
///
/// A channel is what the buyer picks (virtual account, e-wallet); `routing_type` says whether it
/// walks a dual provider chain (`dual`) or a single route, and `policy_key` names the
/// routing-policy rule that can move it.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("payment_channels", |table| {
            table.uuid("id").primary();
            table.string("code").unique();
            table.string("display_name");
            table.string("kind").length(32);
            table.boolean("is_active").default(true);
            table.integer("sort_order").default(0);
            table.string("provider_bank_code").length(64).nullable();
            table.string("cheap_alt_code").length(64).nullable();
            table.string("routing_type").length(32).default("dual");
            table.string("policy_key").length(64).nullable();
            table.timestamps();

            table.index(["is_active", "sort_order"]);
        })
        .await
}
