use laravel::db::Transaction;

/// `users`, as PHP's squashed `0001_01_01_000001_create_users_table.php` plus the consumer's
/// core-hub link migration, in the column order the blueprint declares.
///
/// `users` is the kernel's table even though the app owns the file: PHP publishes this
/// migration from `silverspoonmedia/platform`, and the core-hub columns arrive in their own
/// migration, both before any domain runs. Keeping it in `app/database/migrations` follows the
/// published-file path, so a domain crate never has to reach back to the host's user table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("users", |table| {
            table.uuid("id").primary();
            table.uuid("external_id").nullable().unique();
            table.big_integer("identity_version").default(0);
            table.json("identity_snapshot").nullable();
            table.timestamp("identity_synced_at").nullable();
            table.timestamp("disabled_at").nullable();
            table.string("name");
            table.string("email").unique();
            table.string("locale").length(10).nullable();
            table.timestamp("email_verified_at").nullable();
            table.string("password");
            table.text("two_factor_secret").nullable();
            table.timestamp("two_factor_confirmed_at").nullable();
            table.remember_token();
            table.timestamps();
            table.soft_deletes();
        })
        .await
}
