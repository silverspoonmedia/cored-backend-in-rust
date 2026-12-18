use laravel::db::Transaction;

/// `password_reset_tokens`, as PHP's published users migration.
///
/// `token_blind_index` is the blind index over the envelope-encrypted token; the raw token
/// stays searchable only through it.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("password_reset_tokens", |table| {
            table.string("email").primary();
            table.string("token");
            table.string("token_blind_index").length(64).nullable().index();
            table.timestamp("created_at").nullable();
        })
        .await
}
