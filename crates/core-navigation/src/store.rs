//! `Repositories\Contracts\MenuRepositoryInterface`: the table seam.
//!
//! Every method names what PHP's `MenuRepository` does to `menus` (and its three pivots) and
//! nothing about caching — [`MenuRepository`](crate::repository::MenuRepository) owns the
//! snapshot, the presented-tree epoch and the ordering rules, so a fake store can prove the
//! tree without a database.

use crate::model::MenuRow;

/// The two columns `adminFlatList` orders roots by when no layout is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuScope {
    Active,
    Trashed,
}

#[async_trait::async_trait]
pub trait MenuStore: Send + Sync {
    /// `Menu::query()->with(['roles', 'includedUsers', 'excludedUsers'])`: every row of the
    /// scope, unpivoted rows already folded in.
    async fn all(&self, scope: MenuScope) -> laravel::Result<Vec<MenuRow>>;

    /// `Menu::query()->with(...)->withCount('children')->get()`, optionally filtered by `type`
    /// and `layout` — what `adminFlatList` and `trashedList` read.
    async fn list(
        &self,
        scope: MenuScope,
        load_type: Option<&str>,
        layout: Option<&str>,
    ) -> laravel::Result<Vec<MenuRow>>;

    /// `Menu::query()->with([...])->findOrFail($id)`; an unknown id is `None`.
    async fn find(&self, id: &str) -> laravel::Result<Option<MenuRow>>;

    /// `Menu::query()->findOrFail($id)`; an unknown id is [`MenuError::NotFound`].
    async fn find_for_position(&self, id: &str) -> laravel::Result<Option<MenuRow>>;

    /// `$menu->roles()->exists()`.
    async fn has_roles(&self, menu_id: &str) -> laravel::Result<bool>;

    /// `Menu::create([...])` with `order` parked at `NULL`; the caller re-sequences the group.
    async fn insert(&self, row: NewMenu<'_>) -> laravel::Result<()>;

    /// `$menu->save()` over the columns `updateMenu` touches.
    async fn save(&self, row: &MenuRow) -> laravel::Result<()>;

    /// `Menu::query()->whereIn('id', $ids)->update(['order' => null])`.
    async fn park_orders(&self, ids: &[String]) -> laravel::Result<()>;

    /// `Menu::query()->whereKey($id)->update(['order' => $position])`.
    async fn set_order(&self, id: &str, order: i64) -> laravel::Result<()>;

    /// Soft delete: PHP parks the order at `NULL` first and the store writes `deleted_at`.
    async fn soft_delete(&self, ids: &[String]) -> laravel::Result<()>;

    /// `Menu::onlyTrashed()`: the trashed rows and their `parent_id`s, subtree discovery only.
    async fn trashed_ids(&self) -> laravel::Result<Vec<(String, Option<String>)>>;

    /// `restore()`: clear `deleted_at` and write the order, per row.
    async fn restore(&self, id: &str, order: Option<i64>) -> laravel::Result<()>;

    /// `$menu->roles()->sync($ids)`.
    async fn sync_roles(&self, menu_id: &str, role_ids: &[String]) -> laravel::Result<()>;

    /// `Role::query()->whereIn('id', $ids)->pluck('id')` when the submitted values are ids:
    /// an id that names a role comes back as itself, a name is resolved to its row.
    async fn role_ids_for(&self, ids_or_names: &[String]) -> laravel::Result<Vec<String>>;

    /// `$menu->includedUsers()->sync($ids)`.
    async fn sync_user_includes(&self, menu_id: &str, user_ids: &[String]) -> laravel::Result<()>;

    /// `$menu->excludedUsers()->sync($ids)`.
    async fn sync_user_excludes(&self, menu_id: &str, user_ids: &[String]) -> laravel::Result<()>;

    /// `users` ids that exist and are not soft-deleted, for the request's `exists` rule.
    async fn existing_user_ids(&self, ids: &[String]) -> laravel::Result<Vec<String>>;

    /// `menus` ids that exist and are not soft-deleted, for the request's `exists` rule.
    async fn existing_menu_ids(&self, ids: &[String]) -> laravel::Result<Vec<String>>;
}

/// The row a create writes: `order` and timestamps are the store's own.
#[derive(Debug, Clone)]
pub struct NewMenu<'a> {
    pub id: &'a str,
    pub parent_id: Option<&'a str>,
    pub layout: &'a str,
    pub name: &'a serde_json::Value,
    pub description: Option<&'a serde_json::Value>,
    pub icon: Option<&'a str>,
    pub route: Option<&'a str>,
    pub hash: Option<&'a str>,
    pub kind: &'a str,
    pub audience: &'a str,
}
