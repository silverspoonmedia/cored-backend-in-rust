use laravel::db::Transaction;

/// `core_hub_entitlements`, as PHP's `2026_09_01_000001_create_core_hub_entitlements_table.php`.
///
/// The hub's mirror of one product grant. `external_id` + `product` is the lookup key,
/// `version` makes a retried push idempotent (a snapshot that is not newer is dropped), and
/// `synced_at` records when the hub last spoke.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("core_hub_entitlements", |table| {
            table.uuid("id").primary();
            table.string("external_id").length(64);
            table.string("product").length(64);
            table.string("code").length(128).default("");
            table.string("tier").length(16).default("free");
            table.string("status").length(16).default("expired");
            table.timestamp("valid_from").nullable();
            table.timestamp("valid_to").nullable();
            table.integer("quantity").default(1);
            table.json("features").nullable();
            table.json("metadata").nullable();
            table.big_integer("version").default(0);
            table.timestamp("synced_at").nullable();
            table.timestamps();

            table.unique(["external_id", "product"]);
            table.index(["product", "status"]);
        })
        .await
}
