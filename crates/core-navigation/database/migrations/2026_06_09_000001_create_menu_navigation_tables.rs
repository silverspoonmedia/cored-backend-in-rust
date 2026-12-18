use laravel::db::Transaction;

/// The menu tree and its two audience pivots, as PHP's
/// `2026_06_09_000001_create_menu_navigation_tables.php`.
///
/// `name` and `description` are JSON translations (`{"en": .., "id": ..}`) so one row renders in
/// every locale. `layout` scopes a tree to `sidebar`/`topbar`-style slots, and the unique index on
/// (`layout`, `parent_id`, `type`, `order`) keeps siblings ordered per slot.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("menus", |table| {
            table.uuid("id").primary();
            table.uuid("parent_id").nullable();
            table.string("layout").length(32).default("sidebar");
            table.string("icon").nullable();
            table.string("route").nullable();
            table.string("hash").length(64).nullable();
            table.json("name").nullable();
            table.json("description").nullable();
            table.char("type").length(1);
            table.integer("order").nullable();
            table.string("audience").length(16).default("auth");
            table.soft_deletes();
            table.timestamps();

            table.unique(["layout", "parent_id", "type", "order"]);
            table.index("parent_id");
            table
                .foreign("parent_id").references("menus", "id")
                .cascade_on_delete();
        })
        .await?;

    tx.schema()
        .create("menu_roles", |table| {
            table.uuid("menu_id");
            table.uuid("role_id");

            table
                .foreign("menu_id").references("menus", "id")
                .cascade_on_delete();
            table
                .foreign("role_id").references("roles", "id")
                .cascade_on_delete();
            table.primary(["menu_id", "role_id"]);
        })
        .await?;

    tx.schema()
        .create("menu_user_includes", |table| {
            table.uuid("menu_id");
            table.uuid("user_id");

            table
                .foreign("menu_id").references("menus", "id")
                .cascade_on_delete();
            table
                .foreign("user_id").references("users", "id")
                .cascade_on_delete();
            table.primary(["menu_id", "user_id"]);
        })
        .await?;

    tx.schema()
        .create("menu_user_excludes", |table| {
            table.uuid("menu_id");
            table.uuid("user_id");

            table
                .foreign("menu_id").references("menus", "id")
                .cascade_on_delete();
            table
                .foreign("user_id").references("users", "id")
                .cascade_on_delete();
            table.primary(["menu_id", "user_id"]);
        })
        .await
}
