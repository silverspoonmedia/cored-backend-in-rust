use laravel::db::Transaction;

/// `services`, as PHP's `2026_07_16_000001_create_services_table.php`.
///
/// The sellable catalog entry: `code` is unique, `billing_interval` drives renewal math,
/// `fulfillment_target` names the product a purchase activates, `entitlement` names the grant
/// key, and `storage_bytes` carries the quota an add-on plan scales.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("services", |table| {
            table.uuid("id").primary();
            table.string("code").length(128).unique();
            table.string("name");
            table.text("description").nullable();
            table.string("billing_interval").length(32).default("monthly");
            table.string("fulfillment_target").length(64).nullable();
            table.string("entitlement").length(64).nullable();
            table.string("plan_kind").length(32).nullable();
            table.big_integer("storage_bytes").default(0);
            table.string("status").length(32).default("draft");
            table.timestamps();
            table.soft_deletes();

            table.index("fulfillment_target");
            table.index("status");
        })
        .await
}
