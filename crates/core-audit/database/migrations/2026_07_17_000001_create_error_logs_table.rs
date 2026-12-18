use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("error_logs", |table| {
            table.uuid("id").primary();
            table.string("fingerprint").length(64).unique();
            table.string("type").length(32);
            table.string("level").length(32);
            table.string("exception_class").nullable();
            table.text("message");
            table.string("file").nullable();
            table.integer("line").nullable();
            table.long_text("trace").nullable();
            table.json("context").nullable();
            table.integer("occurrence_count").default(1);
            table.timestamp("first_seen_at");
            table.timestamp("last_seen_at");
            table.string("status").length(32).default("open");
            table.timestamp("resolved_at").nullable();
            table.uuid("resolved_by").nullable();
            table.timestamps();

            table.index(["level", "last_seen_at"]);
            table.index(["type", "last_seen_at"]);
            table.index(["status", "last_seen_at"]);
            table
                .foreign("resolved_by").references("users", "id")
                .null_on_delete();
        })
        .await
}
