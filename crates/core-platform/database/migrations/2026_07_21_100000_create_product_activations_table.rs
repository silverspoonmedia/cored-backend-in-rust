use laravel::db::Transaction;

/// `product_activations`, as PHP's `2026_07_21_100000_create_product_activations_table.php`.
///
/// One row per (user, product) activation with its lifecycle state. `provisioning_payload` keeps
/// whatever the product needs to provision the account, and the three stamps record the
/// transition instants instead of a single mutable `status` column.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("product_activations", |table| {
            table.uuid("id").primary();
            table.uuid("user_id");
            table.string("product_key").length(64);
            table.string("activation_type").length(16);
            table.string("state").length(16);
            table.json("provisioning_payload").nullable();
            table.timestamp("activated_at").nullable();
            table.timestamp("suspended_at").nullable();
            table.timestamp("expired_at").nullable();
            table.string("source").length(64).nullable();
            table.timestamps();

            table.index(["product_key", "state"]);
            table.unique(["user_id", "product_key"]);
            table.index(["user_id", "state"]);
            table
                .foreign("user_id").references("users", "id")
                .cascade_on_delete();
        })
        .await
}
