//! `Repositories\Eloquent\MenuRepository`: the table side of navigation.
//!
//! PHP's repository is the class the kernel binds, and it owns both the database writes
//! (ordering, subtree delete/restore, pivots) and the cache the presented tree is built
//! from. The port splits the two: [`DatabaseMenuStore`] is the tables, and [`MenuRepository`]
//! is the rules — the sibling order, the depth-first admin list, the trashed subtree, and the
//! snapshot/epoch pair PHP caches.
//!
//! Sibling order is `h` < `p` < `c`, then `order`, and only ever re-sequenced through
//! [`MenuRepository::persist_order_sequence`]: a group is parked at `NULL` first because the
//! unique index on (`layout`, `parent_id`, `type`, `order`) forbids a straight rewrite.

use async_trait::async_trait;
use laravel::db::{self, FromRow, Json, col, values};
use serde_json::Value;

use crate::model::{MenuAudience, MenuRow, MenuRole};
use crate::repository::MenuRepository;
use crate::store::{MenuScope, MenuStore, NewMenu};

/// `TYPE_RANK`: headers, then parents, then children.
pub fn type_rank(kind: &str) -> u8 {
    match kind {
        "h" => 0,
        "p" => 1,
        "c" => 2,
        _ => 99,
    }
}

/// `compareModels()` / `compareNodes()`.
pub fn compare_siblings(left_kind: &str, left_order: Option<i64>, right_kind: &str, right_order: Option<i64>) -> i64 {
    let rank = type_rank(left_kind).cmp(&type_rank(right_kind));

    match rank {
        std::cmp::Ordering::Equal => left_order.unwrap_or(0).cmp(&right_order.unwrap_or(0)) as i64,
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Greater => 1,
    }
}

/// The `menus` table, its three pivots, and the two lookups the requests need.
#[derive(Debug, Clone, Copy, Default)]
pub struct DatabaseMenuStore;

#[derive(FromRow)]
struct MenuRecord {
    id: String,
    parent_id: Option<String>,
    layout: String,
    icon: Option<String>,
    route: Option<String>,
    hash: Option<String>,
    #[db(json)]
    name: Option<Value>,
    #[db(json)]
    description: Option<Value>,
    #[db(rename = "type")]
    kind: String,
    #[db(rename = "order")]
    position: Option<i64>,
    audience: String,
    deleted_at: Option<laravel::time::Timestamp>,
    created_at: Option<laravel::time::Timestamp>,
    updated_at: Option<laravel::time::Timestamp>,
}

impl MenuRecord {
    fn into_row(self) -> MenuRow {
        MenuRow {
            id: self.id,
            parent_id: self.parent_id,
            layout: self.layout,
            icon: self.icon,
            route: self.route,
            hash: self.hash,
            name: self.name.unwrap_or(Value::Null),
            description: self.description.unwrap_or(Value::Null),
            kind: self.kind,
            order: self.position,
            audience: MenuAudience::parse(&self.audience).unwrap_or_default(),
            deleted_at: self.deleted_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
            roles: Vec::new(),
            included_users: Vec::new(),
            excluded_users: Vec::new(),
            children_count: None,
        }
    }
}

const MENU_COLUMNS: [&str; 14] = [
    "id",
    "parent_id",
    "layout",
    "icon",
    "route",
    "hash",
    "name",
    "description",
    "type",
    "order",
    "audience",
    "deleted_at",
    "created_at",
    "updated_at",
];

#[derive(FromRow)]
struct RoleRecord {
    menu_id: String,
    id: String,
    name: String,
    guard_name: String,
}

#[derive(FromRow)]
struct PivotRecord {
    menu_id: String,
    user_id: String,
}

#[derive(FromRow)]
struct ParentRecord {
    id: String,
    parent_id: Option<String>,
}

impl DatabaseMenuStore {
    /// Fold the roles and the two user pivots into the rows, in one query each.
    async fn with_relations(&self, mut rows: Vec<MenuRow>) -> laravel::Result<Vec<MenuRow>> {
        if rows.is_empty() {
            return Ok(rows);
        }

        let ids: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();

        let roles: Vec<RoleRecord> = db::table("menu_roles")
            .join("roles", col("roles.id").eq(col("menu_roles.role_id")))
            .filter(col("menu_roles.menu_id").is_in(ids.clone()))
            .select([
                "menu_roles.menu_id",
                "roles.id",
                "roles.name",
                "roles.guard_name",
            ])
            .get()
            .await?;

        let includes: Vec<PivotRecord> = db::table("menu_user_includes")
            .filter(col("menu_id").is_in(ids.clone()))
            .select(["menu_id", "user_id"])
            .get()
            .await?;

        let excludes: Vec<PivotRecord> = db::table("menu_user_excludes")
            .filter(col("menu_id").is_in(ids))
            .select(["menu_id", "user_id"])
            .get()
            .await?;

        for row in &mut rows {
            row.roles = roles
                .iter()
                .filter(|role| role.menu_id == row.id)
                .map(|role| MenuRole {
                    id: role.id.clone(),
                    name: role.name.clone(),
                    guard_name: role.guard_name.clone(),
                })
                .collect();
            row.included_users = includes
                .iter()
                .filter(|pivot| pivot.menu_id == row.id)
                .map(|pivot| pivot.user_id.clone())
                .collect();
            row.excluded_users = excludes
                .iter()
                .filter(|pivot| pivot.menu_id == row.id)
                .map(|pivot| pivot.user_id.clone())
                .collect();
        }

        Ok(rows)
    }
}

#[async_trait]
impl MenuStore for DatabaseMenuStore {
    async fn all(&self, scope: MenuScope) -> laravel::Result<Vec<MenuRow>> {
        let mut query = db::table("menus").select(MENU_COLUMNS);
        query = match scope {
            MenuScope::Active => query.filter(col("deleted_at").is_null()),
            MenuScope::Trashed => query.filter(col("deleted_at").is_not_null()),
        };

        let rows: Vec<MenuRecord> = query.get().await?;
        let rows: Vec<MenuRow> = rows.into_iter().map(MenuRecord::into_row).collect();

        self.with_relations(rows).await
    }

    async fn list(
        &self,
        scope: MenuScope,
        load_type: Option<&str>,
        layout: Option<&str>,
    ) -> laravel::Result<Vec<MenuRow>> {
        let mut query = db::table("menus").select(MENU_COLUMNS);
        query = match scope {
            MenuScope::Active => query.filter(col("deleted_at").is_null()),
            MenuScope::Trashed => query.filter(col("deleted_at").is_not_null()),
        };
        if let Some(kind) = load_type.filter(|kind| !kind.is_empty()) {
            query = query.filter(col("type").eq(kind));
        }
        if let Some(layout) = layout.filter(|layout| !layout.is_empty()) {
            query = query.filter(col("layout").eq(layout));
        }

        let records: Vec<MenuRecord> = query.get().await?;
        let rows: Vec<MenuRow> = records.into_iter().map(MenuRecord::into_row).collect();
        let mut rows = self.with_relations(rows).await?;

        // `withCount('children')`: one grouped count, folded onto each row (`0` when none).
        // `withCount('children')`: one grouped aggregate per parent, folded onto each row.
        let parents: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();
        let counts: Vec<CountRecord> = if parents.is_empty() {
            Vec::new()
        } else {
            db::table("menus")
                .select(("parent_id", col("*").count().alias("total")))
                .filter(col("deleted_at").is_null() & col("parent_id").is_in(parents))
                .group_by(["parent_id"])
                .get()
                .await?
        };

        for row in &mut rows {
            row.children_count = Some(
                counts
                    .iter()
                    .find(|count| count.parent_id == row.id)
                    .map(|count| count.total)
                    .unwrap_or(0),
            );
        }

        Ok(rows)
    }

    async fn find(&self, id: &str) -> laravel::Result<Option<MenuRow>> {
        let record: Option<MenuRecord> = db::table("menus")
            .filter(col("id").eq(id))
            .select(MENU_COLUMNS)
            .first()
            .await?;

        let Some(record) = record else {
            return Ok(None);
        };

        let mut rows = self.with_relations(vec![record.into_row()]).await?;
        let Some(mut row) = rows.pop() else {
            return Ok(None);
        };

        row.children_count = Some(
            db::table("menus")
                .filter(col("parent_id").eq(id) & col("deleted_at").is_null())
                .count()
                .await? as i64,
        );

        Ok(Some(row))
    }

    async fn find_for_position(&self, id: &str) -> laravel::Result<Option<MenuRow>> {
        self.find(id).await
    }

    async fn has_roles(&self, menu_id: &str) -> laravel::Result<bool> {
        db::table("menu_roles").filter(col("menu_id").eq(menu_id)).exists().await
    }

    async fn insert(&self, row: NewMenu<'_>) -> laravel::Result<()> {
        let now = core_platform::support::instant();

        db::table("menus")
            .insert(values! {
                id: row.id,
                parent_id: row.parent_id,
                layout: row.layout,
                name: Json(row.name.clone()),
                description: Json(row.description.cloned().unwrap_or(Value::Null)),
                icon: row.icon,
                route: row.route,
                hash: row.hash,
                "type": row.kind,
                "order": Option::<i64>::None,
                audience: row.audience,
                created_at: now,
                updated_at: now,
            })
            .await?;

        Ok(())
    }

    async fn save(&self, row: &MenuRow) -> laravel::Result<()> {
        db::table("menus")
            .filter(col("id").eq(row.id.as_str()))
            .update(values! {
                parent_id: row.parent_id.clone(),
                name: Json(row.name.clone()),
                description: Json(row.description.clone()),
                icon: row.icon.clone(),
                route: row.route.clone(),
                "type": row.kind.as_str(),
                audience: row.audience.as_str(),
                updated_at: core_platform::support::instant(),
            })
            .await?;

        Ok(())
    }

    async fn park_orders(&self, ids: &[String]) -> laravel::Result<()> {
        if ids.is_empty() {
            return Ok(());
        }

        db::table("menus")
            .filter(col("id").is_in(ids.to_vec()))
            .update(values! { "order": Option::<i64>::None })
            .await?;

        Ok(())
    }

    async fn set_order(&self, id: &str, order: i64) -> laravel::Result<()> {
        db::table("menus")
            .filter(col("id").eq(id))
            .update(values! { "order": order })
            .await?;

        Ok(())
    }

    async fn soft_delete(&self, ids: &[String]) -> laravel::Result<()> {
        if ids.is_empty() {
            return Ok(());
        }

        db::table("menus")
            .filter(col("id").is_in(ids.to_vec()))
            .update(values! { "order": Option::<i64>::None, deleted_at: core_platform::support::instant() })
            .await?;

        Ok(())
    }

    async fn trashed_ids(&self) -> laravel::Result<Vec<(String, Option<String>)>> {
        let rows: Vec<ParentRecord> = db::table("menus")
            .filter(col("deleted_at").is_not_null())
            .select(["id", "parent_id"])
            .get()
            .await?;

        Ok(rows.into_iter().map(|row| (row.id, row.parent_id)).collect())
    }

    async fn restore(&self, id: &str, order: Option<i64>) -> laravel::Result<()> {
        db::table("menus")
            .filter(col("id").eq(id))
            .update(values! { deleted_at: Option::<laravel::time::Timestamp>::None, "order": order })
            .await?;

        Ok(())
    }

    async fn sync_roles(&self, menu_id: &str, role_ids: &[String]) -> laravel::Result<()> {
        db::table("menu_roles")
            .filter(col("menu_id").eq(menu_id))
            .delete()
            .await?;

        for role_id in role_ids {
            db::table("menu_roles")
                .insert(values! { menu_id: menu_id, role_id: role_id.as_str() })
                .await?;
        }

        Ok(())
    }

    async fn sync_user_includes(&self, menu_id: &str, user_ids: &[String]) -> laravel::Result<()> {
        Self::sync_pivot("menu_user_includes", menu_id, user_ids).await
    }

    async fn sync_user_excludes(&self, menu_id: &str, user_ids: &[String]) -> laravel::Result<()> {
        Self::sync_pivot("menu_user_excludes", menu_id, user_ids).await
    }

    /// `Role::query()->whereKey($ids)`; an id that names a role stays, a name is resolved.
    async fn role_ids_for(&self, ids_or_names: &[String]) -> laravel::Result<Vec<String>> {
        let ids: Vec<String> = db::table("roles")
            .filter(col("id").is_in(ids_or_names.to_vec()))
            .pluck("id")
            .await?;

        let names: Vec<String> = ids_or_names
            .iter()
            .filter(|value| !ids.contains(value))
            .cloned()
            .collect();

        let mut resolved = ids;
        if !names.is_empty() {
            let by_name: Vec<String> = db::table("roles")
                .filter(col("name").is_in(names))
                .pluck("id")
                .await?;
            resolved.extend(by_name);
        }

        Ok(resolved)
    }

    async fn existing_user_ids(&self, ids: &[String]) -> laravel::Result<Vec<String>> {
        let rows: Vec<String> = db::table("users")
            .filter(col("id").is_in(ids.to_vec()) & col("deleted_at").is_null())
            .pluck("id")
            .await?;

        Ok(rows)
    }

    async fn existing_menu_ids(&self, ids: &[String]) -> laravel::Result<Vec<String>> {
        let rows: Vec<String> = db::table("menus")
            .filter(col("id").is_in(ids.to_vec()) & col("deleted_at").is_null())
            .pluck("id")
            .await?;

        Ok(rows)
    }
}

impl DatabaseMenuStore {
    async fn sync_pivot(table: &str, menu_id: &str, ids: &[String]) -> laravel::Result<()> {
        db::table(table)
            .filter(col("menu_id").eq(menu_id))
            .delete()
            .await?;

        for id in ids {
            db::table(table)
                .insert(values! { menu_id: menu_id, user_id: id.as_str() })
                .await?;
        }

        Ok(())
    }
}

#[derive(FromRow)]
struct CountRecord {
    parent_id: String,
    total: i64,
}

/// The repository over one store, as a handler reads it.
pub type MenuRepositoryOver<'a> = MenuRepository<'a>;

/// The rules over the tables, for a handler that has no store of its own to name.
pub fn database_repository() -> MenuRepositoryOver<'static> {
    static STORE: DatabaseMenuStore = DatabaseMenuStore;

    MenuRepository::new(&STORE)
}

/// `MenuRuleCatalog` over `menus`: the hierarchy reads the request rules need.
#[async_trait::async_trait]
impl crate::requests::MenuRuleCatalog for DatabaseMenuStore {
    async fn parent_type(&self, menu_id: &str) -> laravel::Result<Option<String>> {
        let rows: Vec<String> = db::table("menus")
            .filter(col("id").eq(menu_id))
            .pluck("type")
            .await?;

        Ok(rows.into_iter().next())
    }

    async fn parent_layout(&self, menu_id: &str) -> laravel::Result<Option<String>> {
        let rows: Vec<String> = db::table("menus")
            .filter(col("id").eq(menu_id))
            .pluck("layout")
            .await?;

        Ok(rows.into_iter().next())
    }

    async fn child_pairs(&self) -> laravel::Result<Vec<(String, Option<String>)>> {
        #[derive(FromRow)]
        struct Pair {
            id: String,
            parent_id: Option<String>,
        }

        let rows: Vec<Pair> = db::table("menus").select(["id", "parent_id"]).get().await?;

        Ok(rows.into_iter().map(|row| (row.id, row.parent_id)).collect())
    }

    async fn has_roles(&self, menu_id: &str) -> laravel::Result<bool> {
        <DatabaseMenuStore as MenuStore>::has_roles(self, menu_id).await
    }

    async fn existing_menu_ids(&self, ids: &[String]) -> laravel::Result<Vec<String>> {
        <DatabaseMenuStore as MenuStore>::existing_menu_ids(self, ids).await
    }

    async fn existing_user_ids(&self, ids: &[String]) -> laravel::Result<Vec<String>> {
        <DatabaseMenuStore as MenuStore>::existing_user_ids(self, ids).await
    }
}

impl DatabaseMenuStore {
    /// `MenuAncestorChain::catalog()`: every row, trashed included, for the breadcrumb.
    pub async fn catalog(&self) -> laravel::Result<Vec<MenuRow>> {
        self.all(MenuScope::Trashed).await
    }
}
