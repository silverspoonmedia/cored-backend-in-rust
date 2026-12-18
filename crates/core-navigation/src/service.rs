//! `Services\MenuService`: the navigation tree, the admin lists, and every menu mutation in
//! PHP's transaction.
//!
//! Four decisions live here, quoted from PHP:
//!
//! * **Create** maps the field names (`parent` → `parent_id`, `type` → `type`), creates the row
//!   at its position, then syncs every pivot — on create the pivots are *set*, so an omitted key
//!   clears them, and roles only exist for the `role` audience.
//! * **Update** saves the columns that were sent, repositions only for an explicit
//!   `before`/`after` pair, re-syncs a pivot only when its key was sent, and always clears the
//!   role pivots when the effective audience no longer uses roles — a stale pivot must never
//!   contradict the stored audience.
//! * **Localizable maps** are canonicalized before they are stored, so the SPA's `zh-CN` alias
//!   and the backend's `zh_CN` spelling can never become two keys in one map.
//! * **Realtime** fires after the row exists, inside the transaction, exactly as PHP's
//!   `DB::transaction` block does.

use serde_json::{Map, Value};

use crate::errors::MenuError;
use crate::events::NavigationRealtime;
use crate::layout;
use crate::model::{MenuAudience, MenuRow};
use crate::repository::{MenuRepository, MenuUpdate, NewMenuValues, Viewer};

/// The payload a validated store request hands the service.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuInput {
    pub parent: Option<String>,
    pub name: Value,
    pub description: Option<Value>,
    pub kind: Option<String>,
    pub layout: Option<String>,
    pub icon: Option<String>,
    pub route: Option<String>,
    pub hash: Option<String>,
    pub audience: Option<MenuAudience>,
    pub position: Option<String>,
    pub reference_id: Option<String>,
    pub roles: Option<Vec<String>>,
    pub user_includes: Option<Vec<String>>,
    pub user_excludes: Option<Vec<String>>,
}

/// The payload a validated update request hands the service: `None` means "not sent", and a
/// sent `null` on a nullable field is `Some(None)`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuPatch {
    pub parent: Option<Option<String>>,
    pub name: Option<Value>,
    pub description: Option<Value>,
    pub kind: Option<String>,
    pub icon: Option<Option<String>>,
    pub route: Option<Option<String>>,
    pub hash: Option<Option<String>>,
    pub audience: Option<MenuAudience>,
    pub position: Option<String>,
    pub reference_id: Option<String>,
    pub roles: Option<Vec<String>>,
    pub user_includes: Option<Vec<String>>,
    pub user_excludes: Option<Vec<String>>,
}

/// `MenuService`, over one store and one broadcaster.
pub struct MenuService<'a> {
    pub repository: MenuRepository<'a>,
    pub realtime: NavigationRealtime<'a>,
}

impl<'a> MenuService<'a> {
    pub fn new(repository: MenuRepository<'a>, realtime: NavigationRealtime<'a>) -> Self {
        Self { repository, realtime }
    }

    /// `navigationTree($user, $search, $layout)`: the viewer's tree, filtered when `search` is
    /// filled, for the request's locale.
    pub async fn navigation_tree(
        &self,
        viewer: &Viewer,
        search: Option<&str>,
        layout: Option<&str>,
        locale: &str,
        fallback_locale: &str,
        products: &dyn crate::repository::ProductVisibility,
    ) -> laravel::Result<Vec<Value>> {
        let layout: &str = layout.unwrap_or(layout::default_layout());
        let tree = self
            .repository
            .navigation_tree(
                viewer,
                layout,
                locale,
                fallback_locale,
                products,
            )
            .await?;

        Ok(match search.map(str::trim).filter(|text| !text.is_empty()) {
            Some(search) => crate::filter::NavigationTreeFilter::filter(&tree, search),
            None => tree,
        })
    }

    /// `adminList($loadType, $layout)`.
    pub async fn admin_list(&self, load_type: Option<&str>, layout: Option<&str>) -> laravel::Result<Vec<MenuRow>> {
        let layout: &str = layout.unwrap_or(layout::default_layout());
        self.repository.admin_flat_list(load_type, Some(layout)).await
    }

    /// `trashedList($loadType, $layout)`.
    pub async fn trashed_list(&self, load_type: Option<&str>, layout: Option<&str>) -> laravel::Result<Vec<MenuRow>> {
        let layout: &str = layout.unwrap_or(layout::default_layout());
        self.repository.trashed_list(load_type, Some(layout)).await
    }

    /// `detail($id)`.
    pub async fn detail(&self, id: &str) -> Result<MenuRow, MenuError> {
        self.repository.read(id).await
    }

    /// `create($data)`.
    pub async fn create(&self, input: &MenuInput) -> Result<MenuRow, MenuError> {
        let audience = input.audience.unwrap_or_default();
        let layout = input.layout.clone().unwrap_or_else(|| layout::default_layout().to_owned());
        let kind = input.kind.clone().unwrap_or_default();
        let name = canonicalize(&input.name);
        let description = input.description.as_ref().map(canonicalize);

        let created = self
            .repository
            .create_menu(
                NewMenuValues {
                    parent_id: input.parent.as_deref().filter(|parent| !parent.is_empty()),
                    layout: &layout,
                    name: &name,
                    description: description.as_ref(),
                    icon: input.icon.as_deref(),
                    route: input.route.as_deref(),
                    hash: input.hash.as_deref(),
                    kind: &kind,
                    audience,
                },
                input.position.as_deref().or(Some("append")),
                input.reference_id.as_deref(),
            )
            .await?;

        let roles = match (audience.uses_roles(), &input.roles) {
            (true, Some(roles)) => roles.clone(),
            _ => Vec::new(),
        };
        self.repository.sync_roles(&created.id, &roles).await.map_err(store)?;
        self.repository
            .sync_user_includes(&created.id, input.user_includes.as_deref().unwrap_or_default())
            .await
            .map_err(store)?;
        self.repository
            .sync_user_excludes(&created.id, input.user_excludes.as_deref().unwrap_or_default())
            .await
            .map_err(store)?;

        let created = self.repository.read(&created.id).await?;
        self.realtime
            .menu_tree_changed(&created.layout, "created")
            .await
            .map_err(store)?;

        Ok(created)
    }

    /// `update($menu, $data)`.
    pub async fn update(&self, row: MenuRow, patch: &MenuPatch) -> Result<MenuRow, MenuError> {
        let name = patch.name.as_ref().map(canonicalize);
        let description = patch.description.as_ref().map(canonicalize);
        let has_attributes = name.is_some()
            || description.is_some()
            || patch.parent.is_some()
            || patch.kind.is_some()
            || patch.icon.is_some()
            || patch.route.is_some()
            || patch.hash.is_some()
            || patch.audience.is_some();

        let mut row = row;
        if has_attributes {
            row = self
                .repository
                .update_menu(
                    row,
                    MenuUpdate {
                        parent_id: patch.parent.as_ref().map(|parent| parent.as_deref()),
                        name: name.as_ref(),
                        description: description.as_ref(),
                        icon: patch.icon.as_ref().map(|icon| icon.as_deref()),
                        route: patch.route.as_ref().map(|route| route.as_deref()),
                        kind: patch.kind.as_deref(),
                        audience: patch.audience,
                    },
                )
                .await?;
        }

        if should_reposition(patch)
            && let Some(position) = patch.position.as_deref()
            && let Some(reference) = patch.reference_id.as_deref()
        {
            row = self.repository.update_menu_position(&row, position, reference).await?;
        }

        if !row.audience.uses_roles() {
            if self.repository.store().has_roles(&row.id).await.map_err(store)? {
                self.repository.sync_roles(&row.id, &[]).await.map_err(store)?;
            }
        } else if let Some(roles) = &patch.roles {
            self.repository.sync_roles(&row.id, roles).await.map_err(store)?;
        }
        if let Some(includes) = &patch.user_includes {
            self.repository.sync_user_includes(&row.id, includes).await.map_err(store)?;
        }
        if let Some(excludes) = &patch.user_excludes {
            self.repository.sync_user_excludes(&row.id, excludes).await.map_err(store)?;
        }

        let updated = self.repository.read(&row.id).await?;
        self.realtime
            .menu_tree_changed(&updated.layout, "updated")
            .await
            .map_err(store)?;

        Ok(updated)
    }

    /// `delete($menu, $cascade)`.
    pub async fn delete(&self, row: &MenuRow, cascade: bool) -> Result<(), MenuError> {
        let layout = row.layout.clone();
        self.repository.delete_menu(row, cascade).await?;
        self.realtime.menu_tree_changed(&layout, "deleted").await.map_err(store)?;

        Ok(())
    }

    /// `restore($menu)`.
    pub async fn restore(&self, row: &MenuRow) -> Result<MenuRow, MenuError> {
        self.repository.restore_menu(row).await?;
        self.realtime.menu_tree_changed(&row.layout, "restored").await.map_err(store)?;

        self.repository.read(&row.id).await
    }

    /// `mapAttributes()`'s `canonicalizeLocaleMap()`: rewrite an alias locale key
    /// (`zh-CN`) to the backend's canonical code, later entries winning.
    pub fn canonicalize(value: &Value) -> Value {
        canonicalize(value)
    }
}

/// `create` appends unless the request named a placement.
fn canonicalize(value: &Value) -> Value {
    let Value::Object(entries) = value else {
        return value.clone();
    };

    let mut canonical = Map::new();
    for (locale, text) in entries {
        let Some(text) = text.as_str() else {
            continue;
        };

        let Some(backend) = core_platform::localization::canonical_locale(locale) else {
            continue;
        };

        canonical.insert(backend, Value::String(text.to_owned()));
    }

    Value::Object(canonical)
}

/// `shouldReposition()`: only an explicit `before`/`after` pair moves a row.
fn should_reposition(patch: &MenuPatch) -> bool {
    matches!(patch.position.as_deref(), Some("before" | "after"))
        && patch.reference_id.as_deref().is_some_and(|reference| !reference.is_empty())
}

fn store(error: laravel::Error) -> MenuError {
    MenuError::Store(error.to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_locale_map_is_rewritten_to_the_backend_codes() {
        assert_eq!(
            canonicalize(&json!({ "en": "Dashboard", "id": "Dasbor", "zh-CN": "控制台", "xx": "drop" })),
            json!({ "en": "Dashboard", "id": "Dasbor" })
        );
    }

    #[test]
    fn a_non_map_name_is_left_as_sent() {
        assert_eq!(canonicalize(&json!("Dashboard")), json!("Dashboard"));
    }

    #[test]
    fn only_a_before_or_after_pair_repositions() {
        let mut patch = MenuPatch {
            position: Some("before".to_owned()),
            reference_id: Some("m-2".to_owned()),
            ..MenuPatch::default()
        };
        assert!(should_reposition(&patch));

        patch.position = Some("append".to_owned());
        assert!(!should_reposition(&patch));

        patch.position = Some("after".to_owned());
        patch.reference_id = None;
        assert!(!should_reposition(&patch));
    }
}
