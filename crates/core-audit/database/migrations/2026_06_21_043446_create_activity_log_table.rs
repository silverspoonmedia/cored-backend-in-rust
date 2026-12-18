use laravel::db::Transaction;

/// `activity_log` (spatie-style, subject/causer morphs), as PHP's
/// `2026_06_21_043446_create_activity_log_table.php`.
///
/// The table keeps its auto-incrementing `id` from PHP: the log is append-only and its ids are
/// never shared with the hub, so the UUID v7 rule the kernel's own tables follow does not apply.
/// The morph columns are indexed as pairs, which is how every list filter reads them.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("activity_log", |table| {
            table.id();
            table.string("log_name").nullable();
            table.text("description");
            table.string("subject_type").nullable();
            table.uuid("subject_id").nullable();
            table.string("event").nullable();
            table.string("causer_type").nullable();
            table.uuid("causer_id").nullable();
            table.json("attribute_changes").nullable();
            table.json("properties").nullable();
            table.timestamps();

            table.index("log_name");
            table.index(["subject_type", "subject_id"]);
            table.index(["causer_type", "causer_id"]);
        })
        .await
}
