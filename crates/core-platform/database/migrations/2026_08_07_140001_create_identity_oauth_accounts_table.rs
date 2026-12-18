use laravel::db::Transaction;

/// `identity_oauth_accounts`, as PHP's `2026_08_07_140001_create_identity_oauth_accounts_table.php`.
///
/// One row per linked provider account. `provider` + `provider_user_id` is the lookup index
/// (not unique in PHP); a user links at most one account per provider.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("identity_oauth_accounts", |table| {
            table.uuid("id").primary();
            table.uuid("user_id");
            table.string("provider").length(32);
            table.string("provider_user_id").length(64);
            table.text("access_token");
            table.text("refresh_token").nullable();
            table.timestamp("token_expires_at").nullable();
            table.string("scopes").nullable();
            table.json("connections_snapshot").nullable();
            table.timestamp("connections_synced_at").nullable();
            table.timestamps();

            table.index(["provider", "provider_user_id"]);
            table.unique(["user_id", "provider"]);
            table
                .foreign("user_id").references("users", "id")
                .cascade_on_delete();
        })
        .await
}
