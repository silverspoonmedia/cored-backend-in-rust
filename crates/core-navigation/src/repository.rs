//! `Repositories\Eloquent\MenuRepository`: the rules, the presented tree, and the cache.
//!
//! Four decisions live here, quoted from PHP:
//!
//! * **Sibling order** — `h` then `p` then `c`, then `order`. A group is re-sequenced only
//!   through [`MenuRepository::persist_order_sequence`], which parks every affected row at
//!   `NULL` first so the unique (`layout`, `parent_id`, `type`, `order`) index never sees a
//!   transient collision.
//! * **Insert/move** — a create is parked at `NULL` and spliced into the sibling list at
//!   `before`/`after` its reference (or appended); a move across parents compacts the old
//!   group and appends to the new one.
//! * **Delete/restore** — a branch delete without `cascade` is `409`; a restore refuses a
//!   still-trashed parent, then appends the returned rows per group.
//! * **Presentation** — the raw rows are cached as scalars (never models, so any store can
//!   round-trip them), each viewer's filtered tree is cached under the tree epoch, and every
//!   mutation flushes both. A leaf is visible only when it and every ancestor pass the
//!   audience, include/exclude, product-activation and role rules.

use std::collections::BTreeMap;

use crate::errors::MenuError;
use crate::model::{MenuAudience, MenuRow, translation};
use crate::store::{MenuScope, MenuStore, NewMenu};

/// `CACHE_KEY`: the serialization-safe snapshot of every active menu.
pub const CACHE_KEY: &str = "menus.navigation.snapshot";

/// `TREE_EPOCH_KEY`: the generation counter for presented trees.
pub const TREE_EPOCH_KEY: &str = "menus.navigation.tree_epoch";

/// `ROOT`: the sentinel root rows are grouped under.
#[allow(dead_code)]
const ROOT: &str = "__root__";

/// Cached values outlive the process, like PHP's `Cache::forever`.
const FOREVER_SECONDS: u64 = 60 * 60 * 24 * 365 * 100;

/// `compareModels()`: the type rank, then `order` (`0` for a parked row).
pub fn compare_rows(left: &MenuRow, right: &MenuRow) -> i64 {
    compare_siblings(&left.kind, left.order, &right.kind, right.order)
}

/// `compareNodes()`.
pub fn compare_siblings(left_kind: &str, left_order: Option<i64>, right_kind: &str, right_order: Option<i64>) -> i64 {
    let rank = type_rank(left_kind).cmp(&type_rank(right_kind));

    match rank {
        std::cmp::Ordering::Equal => left_order.unwrap_or(0).cmp(&right_order.unwrap_or(0)) as i64,
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Greater => 1,
    }
}

/// `TYPE_RANK`: headers, then parents, then children.
pub fn type_rank(kind: &str) -> u8 {
    match kind {
        "h" => 0,
        "p" => 1,
        "c" => 2,
        _ => 99,
    }
}

/// `sort()` over two rows with the sibling comparator.
pub fn sort_siblings(left: &MenuRow, right: &MenuRow) -> std::cmp::Ordering {
    compare_rows(left, right).cmp(&0)
}

/// What the tree builder asks about a viewer's products.
///
/// PHP reads `ProductRegistry::productKeyByMenuRoute()`, `DomainAccessService::canAccess()`
/// and `ProductActivationService::isActive()` through `app()`. The port takes them as one
/// seam so the tree is provable without a database: [`NoProducts`] is the boilerplate
/// (every route unbound), and [`ProductGate`] over a registry is the host's.
#[async_trait::async_trait]
pub trait ProductVisibility: Send + Sync {
    /// The product a menu route belongs to, or `None` for a route no product claims.
    fn product_for_route(&self, route: &str) -> Option<String>;

    /// `DomainAccessService::canAccess($user, $productKey)`.
    async fn can_access(&self, user_id: Option<&str>, product_key: &str) -> laravel::Result<bool>;

    /// `ProductActivationService::isActive($userId, $productKey)`.
    async fn is_active(&self, user_id: &str, product_key: &str) -> laravel::Result<bool>;
}

/// A host with no product bound to a menu route: the fork's registry is empty.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoProducts;

#[async_trait::async_trait]
impl ProductVisibility for NoProducts {
    fn product_for_route(&self, _route: &str) -> Option<String> {
        None
    }

    async fn can_access(&self, _user_id: Option<&str>, _product_key: &str) -> laravel::Result<bool> {
        Ok(true)
    }

    async fn is_active(&self, _user_id: &str, _product_key: &str) -> laravel::Result<bool> {
        Ok(false)
    }
}

/// The three facts a viewer brings to the visible-leaf rules.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Viewer {
    pub id: Option<String>,
    /// `$user->hasAnyRole($node['role_names'])`.
    pub role_names: Vec<String>,
}

impl Viewer {
    pub fn guest() -> Self {
        Self::default()
    }

    pub fn signed_in(id: impl Into<String>, role_names: Vec<String>) -> Self {
        Self {
            id: Some(id.into()),
            role_names,
        }
    }

    fn has_any_role(&self, names: &[String]) -> bool {
        names.iter().any(|name| self.role_names.contains(name))
    }
}

/// The menu rules over one store.
pub struct MenuRepository<'a> {
    store: &'a dyn MenuStore,
}

impl<'a> MenuRepository<'a> {
    pub fn new(store: &'a dyn MenuStore) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &'a dyn MenuStore {
        self.store
    }

    // ---- reads -------------------------------------------------------------------------

    /// `adminFlatList()`: every eligible row flattened depth-first, type rank and order.
    pub async fn admin_flat_list(&self, load_type: Option<&str>, layout: Option<&str>) -> laravel::Result<Vec<MenuRow>> {
        let rows = self.store.list(MenuScope::Active, load_type, layout).await?;

        let mut roots: Vec<MenuRow> = rows.iter().filter(|row| row.parent_id.is_none()).cloned().collect();
        roots.sort_by(|left, right| {
            if layout.is_none_or(|layout| layout.is_empty()) {
                let by_layout = left.layout.cmp(&right.layout);
                if by_layout != std::cmp::Ordering::Equal {
                    return by_layout;
                }
            }

            sort_siblings(left, right)
        });

        let by_id: BTreeMap<&str, &MenuRow> = rows.iter().map(|row| (row.id.as_str(), row)).collect();
        let mut flat = Vec::with_capacity(rows.len());
        for root in &roots {
            append_depth_first(root, &by_id, &mut flat, &mut 0);
        }

        Ok(flat)
    }

    /// `trashedList()`: `onlyTrashed()`, newest deletion first, the same optional filters.
    pub async fn trashed_list(&self, load_type: Option<&str>, layout: Option<&str>) -> laravel::Result<Vec<MenuRow>> {
        let mut rows = self.store.list(MenuScope::Trashed, load_type, layout).await?;
        rows.sort_by_key(|row| std::cmp::Reverse(row.deleted_at));

        Ok(rows)
    }

    /// `read($id)`: the row with its relations; a missing row is [`MenuError::NotFound`].
    pub async fn read(&self, id: &str) -> Result<MenuRow, MenuError> {
        self.store.find(id).await.map_err(internal)?.ok_or(MenuError::NotFound)
    }

    /// `read($id)` for a caller that wants the store's own error type.
    pub async fn find(&self, id: &str) -> laravel::Result<Option<MenuRow>> {
        self.store.find(id).await
    }

    // ---- writes ------------------------------------------------------------------------

    /// `createMenu($data, $position, $referenceId)`: park at `NULL`, splice, re-sequence.
    pub async fn create_menu(
        &self,
        data: NewMenuValues<'_>,
        position: Option<&str>,
        reference_id: Option<&str>,
    ) -> Result<MenuRow, MenuError> {
        let id = laravel::str::uuid7().to_string();
        let layout = data.layout;
        let kind = data.kind;

        self.store
            .insert(NewMenu {
                id: &id,
                parent_id: data.parent_id,
                layout,
                name: data.name,
                description: data.description,
                icon: data.icon,
                route: data.route,
                hash: data.hash,
                kind,
                audience: data.audience.as_str(),
            })
            .await
            .map_err(internal)?;

        let mut ids: Vec<String> = self
            .ordered_sibling_ids(data.parent_id, kind, layout)
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|sibling| sibling != &id)
            .collect();

        if matches!(position, Some("before" | "after")) {
            let Some(reference) = reference_id.filter(|reference| !reference.is_empty()) else {
                return Err(MenuError::Position(message("api/navigation.position.reference_required")));
            };

            self.assert_same_group(&id, reference, data.parent_id, kind, layout)
                .await?;

            let Some(index) = ids.iter().position(|sibling| sibling == reference) else {
                return Err(MenuError::Position(message("api/navigation.position.reference_not_in_group")));
            };

            let offset = if position == Some("before") { index } else { index + 1 };
            ids.insert(offset, id.clone());
        } else {
            ids.push(id.clone());
        }

        self.persist_order_sequence(&ids).await.map_err(internal)?;
        self.flush_cache().await.map_err(internal)?;

        self.read(&id).await
    }

    /// `updateMenu($menu, $data)`: save the columns, then compact the old group and append to
    /// the new one when the parent or the type changed.
    pub async fn update_menu(&self, mut row: MenuRow, data: MenuUpdate<'_>) -> Result<MenuRow, MenuError> {
        let old_parent = row.parent_id.clone();
        let old_kind = row.kind.clone();

        if let Some(parent_id) = data.parent_id {
            row.parent_id = parent_id.map(str::to_owned);
        }
        if let Some(name) = data.name {
            row.name = name.clone();
        }
        if let Some(description) = data.description {
            row.description = description.clone();
        }
        if let Some(icon) = data.icon {
            row.icon = icon.map(str::to_owned);
        }
        if let Some(route) = data.route {
            row.route = route.map(str::to_owned);
        }
        if let Some(kind) = data.kind {
            row.kind = kind.to_owned();
        }
        if let Some(audience) = data.audience {
            row.audience = audience;
        }

        self.store.save(&row).await.map_err(internal)?;

        if row.parent_id != old_parent || row.kind != old_kind {
            self.remove_from_sibling_order(old_parent.as_deref(), &old_kind, &row.layout, &row.id)
                .await
                .map_err(internal)?;

            let mut ids: Vec<String> = self
                .ordered_sibling_ids(row.parent_id.as_deref(), &row.kind, &row.layout)
                .await
                .map_err(internal)?
                .into_iter()
                .filter(|sibling| sibling != &row.id)
                .collect();
            ids.push(row.id.clone());

            self.persist_order_sequence(&ids).await.map_err(internal)?;
        }

        self.flush_cache().await.map_err(internal)?;

        self.read(&row.id).await
    }

    /// `updateMenuPosition($menu, $position, $referenceId)`.
    pub async fn update_menu_position(
        &self,
        row: &MenuRow,
        position: &str,
        reference_id: &str,
    ) -> Result<MenuRow, MenuError> {
        self.assert_same_group(&row.id, reference_id, row.parent_id.as_deref(), &row.kind, &row.layout)
            .await?;

        let mut ids: Vec<String> = self
            .ordered_sibling_ids(row.parent_id.as_deref(), &row.kind, &row.layout)
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|sibling| sibling != &row.id)
            .collect();

        let Some(index) = ids.iter().position(|sibling| sibling == reference_id) else {
            return Err(MenuError::Position(message("api/navigation.position.reference_not_in_group")));
        };

        match position {
            "before" => ids.insert(index, row.id.clone()),
            "after" => ids.insert(index + 1, row.id.clone()),
            _ => return Err(MenuError::Position(message("api/navigation.position.invalid_position"))),
        }

        self.persist_order_sequence(&ids).await.map_err(internal)?;
        self.flush_cache().await.map_err(internal)?;

        self.read(&row.id).await
    }

    /// `deleteMenu($menu, $cascade)`: refuse a branch without `cascade`, park, soft-delete.
    pub async fn delete_menu(&self, row: &MenuRow, cascade: bool) -> Result<(), MenuError> {
        let descendants = self.active_descendant_ids(&row.id).await.map_err(internal)?;

        if !descendants.is_empty() && !cascade {
            return Err(MenuError::HasChildren(message("api/navigation.has_children")));
        }

        let parent_id = row.parent_id.clone();
        let kind = row.kind.clone();
        let layout = row.layout.clone();

        if !descendants.is_empty() {
            self.store.park_orders(&descendants).await.map_err(internal)?;
            self.store.soft_delete(&descendants).await.map_err(internal)?;
        }

        self.store
            .park_orders(std::slice::from_ref(&row.id))
            .await
            .map_err(internal)?;
        self.store
            .soft_delete(std::slice::from_ref(&row.id))
            .await
            .map_err(internal)?;

        let remaining = self
            .ordered_sibling_ids(parent_id.as_deref(), &kind, &layout)
            .await
            .map_err(internal)?;
        self.persist_order_sequence(&remaining).await.map_err(internal)?;

        self.flush_cache().await.map_err(internal)?;

        Ok(())
    }

    /// `restoreMenu($menu)`: refuse a missing parent, restore the subtree, append per group.
    pub async fn restore_menu(&self, row: &MenuRow) -> Result<(), MenuError> {
        if let Some(parent_id) = &row.parent_id
            && self.store.find(parent_id).await.map_err(internal)?.is_none()
        {
            return Err(MenuError::Parent(message("api/navigation.parent_restore_failed")));
        }

        let ids = self.trashed_subtree_ids(&row.id).await.map_err(internal)?;
        if ids.is_empty() {
            return Ok(());
        }

        for id in &ids {
            self.store.restore(id, None).await.map_err(internal)?;
        }

        // The restored rows come back with `order` still `NULL`; each affected group is then
        // re-sequenced (ordered rows first, in creation order, the parked ones last).
        let mut groups: Vec<(Option<String>, String, String)> = Vec::new();
        for id in &ids {
            let Some(restored) = self.store.find(id).await.map_err(internal)? else {
                continue;
            };

            let group = (restored.parent_id.clone(), restored.kind.clone(), restored.layout.clone());
            if !groups.contains(&group) {
                groups.push(group);
            }
        }

        for (parent_id, kind, layout) in groups {
            let sequence = self
                .sibling_ids_for_append(parent_id.as_deref(), &kind, &layout)
                .await
                .map_err(internal)?;
            self.persist_order_sequence(&sequence).await.map_err(internal)?;
        }

        self.flush_cache().await.map_err(internal)?;

        Ok(())
    }

    /// `$menu->roles()->sync($roleIds)`: an empty list clears every pivot, otherwise the
    /// submitted ids or names are resolved through the `roles` table and synced.
    pub async fn sync_roles(&self, menu_id: &str, ids_or_names: &[String]) -> laravel::Result<()> {
        if ids_or_names.is_empty() {
            self.store.sync_roles(menu_id, &[]).await?;
            self.flush_cache().await?;

            return Ok(());
        }

        let role_ids = self.store.role_ids_for(ids_or_names).await?;

        self.store.sync_roles(menu_id, &role_ids).await?;
        self.flush_cache().await?;

        Ok(())
    }

    /// `$menu->includedUsers()->sync($userIds)`.
    pub async fn sync_user_includes(&self, menu_id: &str, user_ids: &[String]) -> laravel::Result<()> {
        self.store.sync_user_includes(menu_id, user_ids).await?;
        self.flush_cache().await
    }

    /// `$menu->excludedUsers()->sync($userIds)`.
    pub async fn sync_user_excludes(&self, menu_id: &str, user_ids: &[String]) -> laravel::Result<()> {
        self.store.sync_user_excludes(menu_id, user_ids).await?;
        self.flush_cache().await
    }

    // ---- cache -------------------------------------------------------------------------

    /// `navigationSnapshot()`: every active menu as scalars, cached forever by id.
    pub async fn snapshot(&self) -> laravel::Result<BTreeMap<String, SnapshotNode>> {
        if let Some(cached) = laravel::cache::get::<BTreeMap<String, SnapshotNode>>(CACHE_KEY).await? {
            return Ok(cached);
        }

        let rows = self.store.all(MenuScope::Active).await?;
        let mut snapshot: BTreeMap<String, SnapshotNode> = BTreeMap::new();
        for row in rows {
            let name_translations = row.name_translations();
            let description_translations = row.description_translations();
            let role_names = row.api_role_names();
            let audience = row.audience.as_str().to_owned();
            snapshot.insert(
                row.id.clone(),
                SnapshotNode {
                    id: row.id,
                    parent_id: row.parent_id,
                    layout: row.layout,
                    name_translations,
                    description_translations,
                    icon: row.icon,
                    route: row.route,
                    hash: row.hash,
                    kind: row.kind,
                    order: row.order,
                    audience,
                    role_names,
                    include_user_ids: row.included_users,
                    exclude_user_ids: row.excluded_users,
                },
            );
        }

        laravel::cache::put(CACHE_KEY, &snapshot, std::time::Duration::from_secs(FOREVER_SECONDS)).await?;

        Ok(snapshot)
    }

    /// `navigationTree($user, $layout)`: the viewer's presented tree, cached per epoch.
    pub async fn navigation_tree(
        &self,
        viewer: &Viewer,
        layout: &str,
        locale: &str,
        fallback_locale: &str,
        products: &dyn ProductVisibility,
    ) -> laravel::Result<Vec<serde_json::Value>> {
        let key = self.presented_cache_key(layout, viewer, locale).await?;

        if let Some(cached) = laravel::cache::get::<Vec<serde_json::Value>>(&key).await? {
            return Ok(cached);
        }

        let snapshot = self.snapshot().await?;
        let nodes: BTreeMap<String, &SnapshotNode> = snapshot.iter().map(|(id, node)| (id.clone(), node)).collect();

        let mut children: BTreeMap<String, Vec<&SnapshotNode>> = BTreeMap::new();
        let mut roots: Vec<&SnapshotNode> = Vec::new();
        for node in snapshot.values() {
            match &node.parent_id {
                Some(parent) => children.entry(parent.clone()).or_default().push(node),
                None => roots.push(node),
            }
        }
        for group in children.values_mut() {
            group.sort_by(|left, right| snapshot_sort(left, right));
        }
        roots.sort_by(|left, right| snapshot_sort(left, right));

        let tree = self.build_visible_tree(&roots, &children, &nodes, viewer, layout, locale, fallback_locale, products).await?;

        laravel::cache::put(&key, &tree, std::time::Duration::from_secs(FOREVER_SECONDS)).await?;

        Ok(tree)
    }

    /// `flushNavigationCache()`: drop the snapshot and bump the presented-tree epoch.
    pub async fn flush_navigation_cache(&self) -> laravel::Result<()> {
        self.flush_cache().await
    }

    /// `forgetPresentedTreeFor($user)`: one viewer's presented trees, every layout.
    pub async fn forget_presented_tree_for(&self, viewer: &Viewer) -> laravel::Result<()> {
        let epoch = self.tree_epoch().await?;
        let locale = core_platform::localization::FALLBACK;

        for layout in crate::layout::all() {
            laravel::cache::forget(&presented_key(epoch, locale, layout, viewer)).await?;
        }

        Ok(())
    }

    /// `forgetPresentedTreeForUserId($userId)`.
    pub async fn forget_presented_tree_for_user_id(&self, user_id: &str) -> laravel::Result<()> {
        self.forget_presented_tree_for(&Viewer::signed_in(user_id, Vec::new())).await
    }

    /// `bumpPresentedTreeEpoch()`.
    pub async fn bump_presented_tree_epoch(&self) -> laravel::Result<()> {
        self.bump_tree_epoch().await
    }

    async fn flush_cache(&self) -> laravel::Result<()> {
        laravel::cache::forget(CACHE_KEY).await?;
        self.bump_tree_epoch().await
    }

    async fn tree_epoch(&self) -> laravel::Result<i64> {
        match laravel::cache::get::<i64>(TREE_EPOCH_KEY).await? {
            Some(epoch) => Ok(epoch),
            None => {
                laravel::cache::put(TREE_EPOCH_KEY, 1i64, std::time::Duration::from_secs(FOREVER_SECONDS)).await?;

                Ok(1)
            }
        }
    }

    async fn bump_tree_epoch(&self) -> laravel::Result<()> {
        let next = self.tree_epoch().await? + 1;

        laravel::cache::put(TREE_EPOCH_KEY, next, std::time::Duration::from_secs(FOREVER_SECONDS)).await
    }

    async fn presented_cache_key(&self, layout: &str, viewer: &Viewer, locale: &str) -> laravel::Result<String> {
        Ok(presented_key(self.tree_epoch().await?, locale, layout, viewer))
    }

    // ---- internals ---------------------------------------------------------------------

    async fn ordered_sibling_ids(&self, parent_id: Option<&str>, kind: &str, layout: &str) -> laravel::Result<Vec<String>> {
        let mut rows = self.store.all(MenuScope::Active).await?;
        rows.retain(|row| row.parent_id.as_deref() == parent_id && row.kind == kind && row.layout == layout);
        rows.sort_by_key(|row| row.order);

        Ok(rows.into_iter().map(|row| row.id).collect())
    }

    /// `persistOrderSequence()`: park every row at `NULL`, then assign `1..N`.
    async fn persist_order_sequence(&self, ordered_ids: &[String]) -> laravel::Result<()> {
        if ordered_ids.is_empty() {
            return Ok(());
        }

        self.store.park_orders(ordered_ids).await?;

        for (index, id) in ordered_ids.iter().enumerate() {
            self.store.set_order(id, index as i64 + 1).await?;
        }

        Ok(())
    }

    async fn remove_from_sibling_order(
        &self,
        parent_id: Option<&str>,
        kind: &str,
        layout: &str,
        menu_id: &str,
    ) -> laravel::Result<()> {
        let ids: Vec<String> = self
            .ordered_sibling_ids(parent_id, kind, layout)
            .await?
            .into_iter()
            .filter(|sibling| sibling != menu_id)
            .collect();

        self.persist_order_sequence(&ids).await
    }

    /// `assertSameGroup()`: the reference must be a sibling under the same parent, type, layout.
    async fn assert_same_group(
        &self,
        menu_id: &str,
        reference_id: &str,
        parent_id: Option<&str>,
        kind: &str,
        layout: &str,
    ) -> Result<(), MenuError> {
        if menu_id == reference_id {
            return Err(MenuError::Position(message("api/navigation.position.reference_same_menu")));
        }

        let reference = self.store.find(reference_id).await.map_err(internal)?.ok_or(MenuError::NotFound)?;

        if reference.parent_id.as_deref() != parent_id || reference.kind != kind || reference.layout != layout {
            return Err(MenuError::Position(message("api/navigation.position.reference_wrong_group")));
        }

        Ok(())
    }

    /// `activeDescendantIds()`: depth-first ids below a row, trashed excluded.
    async fn active_descendant_ids(&self, menu_id: &str) -> laravel::Result<Vec<String>> {
        let rows = self.store.all(MenuScope::Active).await?;

        Ok(descendants(menu_id, &rows))
    }

    /// `trashedSubtreeIds()`: the row plus its trashed descendants; empty when the row is not
    /// trashed.
    async fn trashed_subtree_ids(&self, menu_id: &str) -> laravel::Result<Vec<String>> {
        let rows = self.store.trashed_ids().await?;

        let Some((_, root_parent)) = rows.iter().find(|(id, _)| id == menu_id) else {
            return Ok(Vec::new());
        };

        let mut ids = vec![menu_id.to_owned()];
        let mut stack = vec![menu_id.to_owned()];
        let _ = root_parent;

        while let Some(current) = stack.pop() {
            for (child, parent) in &rows {
                if parent.as_deref() == Some(current.as_str()) && !ids.iter().any(|id| id == child) {
                    ids.push(child.clone());
                    stack.push(child.clone());
                }
            }
        }

        Ok(ids)
    }

    /// `siblingIdsForAppend()`: rows holding an order keep their relative position, parked
    /// rows trail in creation order.
    async fn sibling_ids_for_append(
        &self,
        parent_id: Option<&str>,
        kind: &str,
        layout: &str,
    ) -> laravel::Result<Vec<String>> {
        let mut rows = self.store.all(MenuScope::Active).await?;
        rows.retain(|row| row.parent_id.as_deref() == parent_id && row.kind == kind && row.layout == layout);
        rows.sort_by_key(|row| row.created_at);

        let (ordered, mut parked): (Vec<MenuRow>, Vec<MenuRow>) =
            rows.into_iter().partition(|row| row.order.is_some());

        let mut ordered = ordered;
        ordered.sort_by_key(|row| row.order);
        parked.clear();

        let mut ids: Vec<String> = ordered.into_iter().map(|row| row.id).collect();

        let mut rows = self.store.all(MenuScope::Active).await?;
        rows.retain(|row| {
            row.parent_id.as_deref() == parent_id && row.kind == kind && row.layout == layout && row.order.is_none()
        });
        rows.sort_by_key(|row| row.created_at);
        ids.extend(rows.into_iter().map(|row| row.id));

        Ok(ids)
    }

    #[allow(clippy::too_many_arguments)]
    async fn build_visible_tree(
        &self,
        roots: &[&SnapshotNode],
        children: &BTreeMap<String, Vec<&SnapshotNode>>,
        nodes: &BTreeMap<String, &SnapshotNode>,
        viewer: &Viewer,
        layout: &str,
        locale: &str,
        fallback_locale: &str,
        products: &dyn ProductVisibility,
    ) -> laravel::Result<Vec<serde_json::Value>> {
        let mut out = Vec::new();

        for child in roots {
            if !self.chain_visible(child, viewer, nodes, products).await? {
                continue;
            }

            let nested = self
                .build_visible_children(child, children, nodes, viewer, layout, locale, fallback_locale, products)
                .await?;

            if nested.is_empty() && should_prune_empty_branch(child) {
                continue;
            }

            let presented_route = if child.kind == "p" && !nested.is_empty() {
                Some("#".to_owned())
            } else {
                child.route.clone()
            };

            out.push(present_node(child, presented_route, nested, locale, fallback_locale));
        }

        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    async fn build_visible_children(
        &self,
        parent: &SnapshotNode,
        children: &BTreeMap<String, Vec<&SnapshotNode>>,
        nodes: &BTreeMap<String, &SnapshotNode>,
        viewer: &Viewer,
        layout: &str,
        locale: &str,
        fallback_locale: &str,
        products: &dyn ProductVisibility,
    ) -> laravel::Result<Vec<serde_json::Value>> {
        let mut out = Vec::new();

        let group = children.get(&parent.id).map(Vec::as_slice).unwrap_or_default();
        for child in group.iter().copied().filter(|node| node.layout == layout) {
            if !self.chain_visible(child, viewer, nodes, products).await? {
                continue;
            }

            let nested = Box::pin(self.build_visible_children(
                child,
                children,
                nodes,
                viewer,
                layout,
                locale,
                fallback_locale,
                products,
            ))
            .await?;

            if nested.is_empty() && should_prune_empty_branch(child) {
                continue;
            }

            let presented_route = if child.kind == "p" && !nested.is_empty() {
                Some("#".to_owned())
            } else {
                child.route.clone()
            };

            out.push(present_node(child, presented_route, nested, locale, fallback_locale));
        }

        Ok(out)
    }

    /// `chainVisible()`: a node counts only when it and every ancestor pass the leaf rules.
    async fn chain_visible(
        &self,
        node: &SnapshotNode,
        viewer: &Viewer,
        nodes: &BTreeMap<String, &SnapshotNode>,
        products: &dyn ProductVisibility,
    ) -> laravel::Result<bool> {
        let mut current = Some(node);
        let mut guard = 0;

        while let Some(step) = current {
            if !self.node_visible_leaf_rules(step, viewer, products).await? {
                return Ok(false);
            }

            current = step.parent_id.as_ref().and_then(|id| nodes.get(id).copied());
            guard += 1;
            if guard > nodes.len() + 1 {
                break;
            }
        }

        Ok(true)
    }

    /// `nodeVisibleLeafRules()`: exclude, include, audience, product gates, then roles.
    async fn node_visible_leaf_rules(
        &self,
        node: &SnapshotNode,
        viewer: &Viewer,
        products: &dyn ProductVisibility,
    ) -> laravel::Result<bool> {
        if let Some(user_id) = &viewer.id
            && node.exclude_user_ids.contains(user_id)
        {
            return Ok(false);
        }

        if !node.include_user_ids.is_empty() {
            match &viewer.id {
                Some(user_id) if node.include_user_ids.contains(user_id) => {}
                _ => return Ok(false),
            }
        }

        let audience = MenuAudience::parse(&node.audience);

        if audience.is_some_and(MenuAudience::is_guest_only) && viewer.id.is_some() {
            return Ok(false);
        }

        if audience.is_some_and(MenuAudience::requires_user) && viewer.id.is_none() {
            return Ok(false);
        }

        if let Some(route) = &node.route
            && let Some(product_key) = products.product_for_route(route)
        {
            if !products.can_access(viewer.id.as_deref(), &product_key).await? {
                return Ok(false);
            }

            if let Some(user_id) = &viewer.id
                && !products.is_active(user_id, &product_key).await?
            {
                return Ok(false);
            }
        }

        if node.role_names.is_empty() {
            return Ok(true);
        }

        Ok(viewer.id.is_some() && viewer.has_any_role(&node.role_names))
    }
}

/// The columns a create writes, after the service mapped the request's field names.
#[derive(Debug, Clone)]
pub struct NewMenuValues<'a> {
    pub parent_id: Option<&'a str>,
    pub layout: &'a str,
    pub name: &'a serde_json::Value,
    pub description: Option<&'a serde_json::Value>,
    pub icon: Option<&'a str>,
    pub route: Option<&'a str>,
    pub hash: Option<&'a str>,
    pub kind: &'a str,
    pub audience: MenuAudience,
}

/// `updateMenu()`'s partial patch: `None` means "not sent", `Some(None)` clears a nullable one.
#[derive(Debug, Clone, Default)]
pub struct MenuUpdate<'a> {
    pub parent_id: Option<Option<&'a str>>,
    pub name: Option<&'a serde_json::Value>,
    pub description: Option<&'a serde_json::Value>,
    pub icon: Option<Option<&'a str>>,
    pub route: Option<Option<&'a str>>,
    pub kind: Option<&'a str>,
    pub audience: Option<MenuAudience>,
}

/// One cached snapshot node: scalars only, so any cache store round-trips it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SnapshotNode {
    pub id: String,
    pub parent_id: Option<String>,
    pub layout: String,
    pub name_translations: serde_json::Value,
    pub description_translations: serde_json::Value,
    pub icon: Option<String>,
    pub route: Option<String>,
    pub hash: Option<String>,
    pub kind: String,
    pub order: Option<i64>,
    pub audience: String,
    pub role_names: Vec<String>,
    pub include_user_ids: Vec<String>,
    pub exclude_user_ids: Vec<String>,
}

/// `menus.navigation.presented.{epoch}.{locale}.{layout}.{viewer}`.
fn presented_key(epoch: i64, locale: &str, layout: &str, viewer: &Viewer) -> String {
    let viewer_key = match &viewer.id {
        Some(id) => format!("u:{id}"),
        None => "guest".to_owned(),
    };

    format!("menus.navigation.presented.{epoch}.{locale}.{layout}.{viewer_key}")
}

/// `compareNodes()` over two snapshot rows.
fn snapshot_sort(left: &SnapshotNode, right: &SnapshotNode) -> std::cmp::Ordering {
    compare_siblings(&left.kind, left.order, &right.kind, right.order).cmp(&0)
}

/// `shouldPruneEmptyBranch()`: a header always goes; a parent only when it has no route.
fn should_prune_empty_branch(node: &SnapshotNode) -> bool {
    if node.kind == "p" && node.route.as_deref().is_some_and(|route| !route.is_empty()) {
        return false;
    }

    matches!(node.kind.as_str(), "h" | "p")
}

/// The presented node, in PHP's key order.
fn present_node(
    node: &SnapshotNode,
    route: Option<String>,
    children: Vec<serde_json::Value>,
    locale: &str,
    fallback_locale: &str,
) -> serde_json::Value {
    serde_json::json!({
        "id": node.id,
        "name": resolve(&node.name_translations, locale, fallback_locale),
        "description": resolve(&node.description_translations, locale, fallback_locale),
        "icon": node.icon,
        "route": route,
        "hash": node.hash,
        "type": node.kind,
        "order": node.order,
        "children": children,
    })
}

/// `TranslationResolver::resolve()`: the locale, then the fallback, then any non-empty entry;
/// a supported non-fallback locale with no translation answers `''`.
fn resolve(translations: &serde_json::Value, locale: &str, fallback_locale: &str) -> String {
    let strict = locale != fallback_locale && core_platform::localization::is_supported(locale);

    match translations.get(locale).and_then(serde_json::Value::as_str) {
        Some(text) if !text.trim().is_empty() => text.to_owned(),
        _ if strict => String::new(),
        _ => translation(translations, fallback_locale, fallback_locale),
    }
}

/// `appendDepthFirst()`: a row, then its children in sibling order.
fn append_depth_first(row: &MenuRow, by_id: &BTreeMap<&str, &MenuRow>, sink: &mut Vec<MenuRow>, guard: &mut usize) {
    sink.push(row.clone());
    *guard += 1;
    if *guard > by_id.len() + 1 {
        return;
    }

    let mut children: Vec<MenuRow> = by_id
        .values()
        .filter(|candidate| candidate.parent_id.as_deref() == Some(row.id.as_str()))
        .map(|candidate| (*candidate).clone())
        .collect();
    children.sort_by(sort_siblings);

    for child in &children {
        append_depth_first(child, by_id, sink, guard);
    }
}

/// `activeDescendantIds()` over rows a caller already loaded.
pub fn descendants(menu_id: &str, rows: &[MenuRow]) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![menu_id.to_owned()];

    while let Some(current) = stack.pop() {
        for row in rows.iter().filter(|row| row.parent_id.as_deref() == Some(current.as_str())) {
            if found.iter().any(|id| id == &row.id) {
                continue;
            }

            found.push(row.id.clone());
            stack.push(row.id.clone());
        }
    }

    found
}

/// A language sentence for an exception PHP throws with `__()`.
fn message(key: &str) -> String {
    core_platform::localization::get(core_platform::localization::FALLBACK, key)
}

/// The store failed; PHP would have thrown, and the handler answers `500`.
fn internal(error: laravel::Error) -> MenuError {
    MenuError::Store(error.to_string())
}
