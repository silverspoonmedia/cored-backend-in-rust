use laravel::db::Transaction;

/// The spatie permission tables, squashed as PHP's `2026_06_02_083740_create_permission_tables.php`.
///
/// `domain_kind` (core vs product RBAC catalog) and `level` (the H-RBAC ladder) are part of the
/// baseline. `level` is only unique inside a `domain_kind`, so a null level — a beta-tester role
/// — stays out of the ladder.
///
/// Teams are off in PHP (`config('permission.teams')` is `false`), so no `team_id` column exists
/// here either: the pivots key on (`permission_id`|`role_id`, `model_id`, `model_type`).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("permissions", |table| {
            table.uuid("id").primary();
            table.string("name");
            table.string("guard_name");
            table.string("domain_kind").length(32).default("core");
            table.timestamps();

            table.index("domain_kind");
            table.unique(["name", "guard_name"]);
        })
        .await?;

    tx.schema()
        .create("roles", |table| {
            table.uuid("id").primary();
            table.string("name");
            table.string("guard_name");
            table.string("domain_kind").length(32).default("core");
            table.integer("level").nullable();
            table.timestamps();

            table.index("domain_kind");
            table.unique(["name", "guard_name"]);
            table.unique(["domain_kind", "level"]);
        })
        .await?;

    tx.schema()
        .create("model_has_permissions", |table| {
            table.uuid("permission_id");
            table.string("model_type");
            table.uuid("model_id");

            table.index(["model_id", "model_type"]);
            table
                .foreign("permission_id").references("permissions", "id")
                .cascade_on_delete();
            table.primary(["permission_id", "model_id", "model_type"]);
        })
        .await?;

    tx.schema()
        .create("model_has_roles", |table| {
            table.uuid("role_id");
            table.string("model_type");
            table.uuid("model_id");

            table.index(["model_id", "model_type"]);
            table
                .foreign("role_id").references("roles", "id")
                .cascade_on_delete();
            table.primary(["role_id", "model_id", "model_type"]);
        })
        .await?;

    tx.schema()
        .create("role_has_permissions", |table| {
            table.uuid("permission_id");
            table.uuid("role_id");

            table
                .foreign("permission_id").references("permissions", "id")
                .cascade_on_delete();
            table
                .foreign("role_id").references("roles", "id")
                .cascade_on_delete();
            table.primary(["permission_id", "role_id"]);
        })
        .await
}
