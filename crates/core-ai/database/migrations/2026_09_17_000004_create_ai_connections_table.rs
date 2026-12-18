use laravel::db::Transaction;

/// `ai_connections`, as PHP's `2026_09_17_000004_create_ai_connections_table.php`.
///
/// A connection is an OpenAI-compatible endpoint plus its envelope-encrypted credential: the
/// `secret_payload` holds the ciphertext, `secret_fingerprint` is the blind index used to spot
/// duplicates, and `secret_hint` is the redacted tail shown in the UI.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("ai_connections", |table| {
            table.uuid("id").primary();
            table.string("slug").length(64).unique();
            table.string("label").length(128);
            table.string("driver").length(32).default("openai_compatible");
            table.string("endpoint");
            table.text("secret_payload");
            table.string("secret_fingerprint").length(64);
            table.string("secret_hint").length(16).nullable();
            table.string("test_model").length(128);
            table.integer("timeout_seconds").nullable();
            table.integer("connect_timeout_seconds").nullable();
            table.integer("max_retries").nullable();
            table.json("extra_headers").nullable();
            table.boolean("is_default").default(false);
            table.string("status").length(32).default("pending");
            table.timestamp("verified_at").nullable();
            table.timestamp("last_used_at").nullable();
            table.timestamp("last_error_at").nullable();
            table.string("last_error_message").nullable();
            table.uuid("created_by").nullable();
            table.timestamps();

            table.index(["status", "is_default"]).name("ai_connections_status_default_idx");
            table
                .foreign("created_by").references("users", "id")
                .null_on_delete();
        })
        .await
}
