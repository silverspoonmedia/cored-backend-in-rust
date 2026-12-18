//! `Http\Resources\{MenuListResource, MenuDetailResource, MenuTrashedResource}` and
//! `Support\MenuPresenter`.
//!
//! The three resources share one shape: the list resource prints the stored columns, then the
//! pivots as id arrays, then `children_count` (only when the query counted, which is why the
//! key is `None` on a row read by id). The detail resource appends the two timestamps as the
//! `_at` / `_formatted` / `_human` triple, and the trashed resource swaps that for the deletion
//! triple plus the ancestor breadcrumb.
//!
//! `role_ids` are the attached roles' ids, in pivot order, because the SPA's audience editor
//! keys its select on ids while the snapshot cache carries names.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::filter::MenuAncestorChain;
use crate::model::{MenuRow, translations};
use core_platform::localization;
use core_platform::support::presentation::date;
use core_platform::support::row_action::{Confirm, QueryRowAction};

/// `MenuListResource::toArray()`: the stored columns, the pivots, and the child count.
pub fn list_row(row: &MenuRow) -> Value {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(row.id.clone()));
    object.insert("parent_id".to_owned(), option(row.parent_id.clone()));
    object.insert("layout".to_owned(), Value::String(row.layout.clone()));
    object.insert("name".to_owned(), row.name.clone());
    object.insert("description".to_owned(), row.description.clone());
    object.insert("name_translations".to_owned(), translations(&row.name));
    object.insert("description_translations".to_owned(), translations(&row.description));
    object.insert("icon".to_owned(), option(row.icon.clone()));
    object.insert("route".to_owned(), option(row.route.clone()));
    object.insert("hash".to_owned(), option(row.hash.clone()));
    object.insert("type".to_owned(), Value::String(row.kind.clone()));
    object.insert("order".to_owned(), row.order.map_or(Value::Null, Value::from));
    object.insert("audience".to_owned(), Value::String(row.audience.as_str().to_owned()));
    object.insert("role_ids".to_owned(), strings(row.roles.iter().map(|role| role.id.clone())));
    object.insert("user_include_ids".to_owned(), strings(row.included_users.iter().cloned()));
    object.insert("user_exclude_ids".to_owned(), strings(row.excluded_users.iter().cloned()));

    // `whenCounted('children')`: absent unless the query counted.
    if let Some(count) = row.children_count {
        object.insert("children_count".to_owned(), Value::from(count));
    }

    Value::Object(object)
}

/// `MenuListResource::collection()`.
pub fn list_rows(rows: &[MenuRow]) -> Vec<Value> {
    rows.iter().map(list_row).collect()
}

/// `MenuDetailResource::toArray()`: the list row plus the two timestamp triples.
pub fn detail_row(row: &MenuRow, locale: &str) -> Value {
    let mut object = as_object(list_row(row));
    insert_dates(&mut object, "created_at", row.created_at, locale);
    insert_dates(&mut object, "updated_at", row.updated_at, locale);

    Value::Object(object)
}

/// `MenuTrashedResource::toArray()`: the list row, `deleted_at`, and the ancestor breadcrumb.
///
/// `catalog` is the whole `menus` table including trashed rows — PHP's
/// `MenuAncestorChain::catalog()` — because a trashed child's parent is usually trashed too.
pub fn trashed_row(row: &MenuRow, catalog: &[MenuRow], locale: &str, fallback_locale: &str) -> Value {
    let mut object = as_object(list_row(row));
    insert_dates(&mut object, "deleted_at", row.deleted_at, locale);

    let chain = MenuAncestorChain::new(catalog);
    let ancestors = chain.ancestors(row, fallback_locale);
    object.insert(
        "ancestor_chain".to_owned(),
        Value::Array(
            ancestors
                .iter()
                .map(|node| {
                    serde_json::json!({
                        "id": node.id,
                        "name": node.name,
                        "type": node.kind,
                        "is_trashed": node.is_trashed,
                    })
                })
                .collect(),
        ),
    );
    object.insert(
        "ancestor_path".to_owned(),
        Value::String(chain.path(row, fallback_locale)),
    );

    Value::Object(object)
}

/// `MenuTrashedResource::collection()`.
pub fn trashed_rows(rows: &[MenuRow], catalog: &[MenuRow], locale: &str, fallback_locale: &str) -> Vec<Value> {
    rows.iter()
        .map(|row| trashed_row(row, catalog, locale, fallback_locale))
        .collect()
}

/// `MenuQueryRowActions::resolve()`: edit (a SPA nav carrying the layout) and delete (a
/// mutate with a named confirmation), both in PHP's key order.
pub fn menu_row_actions(row: &MenuRow, layout: &str, locale: &str) -> Vec<QueryRowAction> {
    let name = row.name_for(locale, locale);

    let mut params = BTreeMap::new();
    params.insert("id".to_owned(), Value::String(row.id.clone()));
    let mut query = BTreeMap::new();
    query.insert("layout".to_owned(), Value::String(layout.to_owned()));

    let edit = QueryRowAction::nav(
        "edit",
        localization::get(locale, "ui.actions.edit"),
        "pencil",
        "primary",
        "menus.edit",
        params,
        query,
    );

    let delete = QueryRowAction::mutate(
        "delete",
        localization::get(locale, "ui.actions.delete"),
        "trash3",
        "danger",
        "DELETE",
        format!("navigation/menus/{}", row.id),
        Some(Confirm::new(
            localization::get_with(locale, "list_actions.confirm.delete_named_title", &[(":name", name.clone())]),
            localization::get_with(locale, "list_actions.confirm.delete_menu", &[(":name", name)]),
        )),
    );

    vec![edit, delete]
}

/// `MenuTrashedQueryRowActions::resolve()`: restore, only for an actor allowed to restore.
pub fn trashed_row_actions(row: &MenuRow, actor_can_restore: bool, locale: &str) -> Vec<QueryRowAction> {
    if !actor_can_restore {
        return Vec::new();
    }

    vec![QueryRowAction::mutate(
        "restore",
        localization::get(locale, "ui.datatable.restore"),
        "arrow-counterclockwise",
        "success",
        "POST",
        format!("navigation/menus/{}/restore", row.id),
        None,
    )]
}

/// `QueryRowActionAttacher::attach()`: zip the presented rows with their models and set
/// `actions`, the key PHP appends after the resource payload.
pub fn attach_actions(rows: &mut [Value], actions: &[Vec<QueryRowAction>]) {
    for (index, row) in rows.iter_mut().enumerate() {
        let Some(Value::Object(object)) = Some(row) else {
            continue;
        };
        let resolved = actions.get(index).cloned().unwrap_or_default();
        let mapped: Vec<Value> = resolved.iter().map(QueryRowAction::to_array).collect();
        object.insert("actions".to_owned(), Value::Array(mapped));
    }
}

/// `FormatsPresentation::dateFields($key, $value)`: the ISO instant, the formatted reading,
/// and the relative phrase, all `null` when the instant is.
fn insert_dates(object: &mut Map<String, Value>, key: &str, value: Option<laravel::time::Timestamp>, locale: &str) {
    let (iso, formatted, human) = date::pack(value, locale);

    object.insert(key.to_owned(), option(iso));
    object.insert(format!("{key}_formatted"), option(formatted));
    object.insert(format!("{key}_human"), option(human));
}

fn as_object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        _ => Map::new(),
    }
}

fn option(value: Option<String>) -> Value {
    value.map_or(Value::Null, Value::String)
}

fn strings(values: impl Iterator<Item = String>) -> Value {
    Value::Array(values.map(Value::String).collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use laravel::testing::prelude::*;

    use super::*;
    use crate::model::{MenuAudience, MenuRole};

    /// `#[laravel::test]` boots the application from this crate, so the relative companion
    /// (`laravel::now()`) has the clock it reads inside a request.
    fn create() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create()
    }

    fn row() -> MenuRow {
        MenuRow {
            id: "m-1".to_owned(),
            parent_id: None,
            layout: "sidebar".to_owned(),
            icon: Some("bi bi-house".to_owned()),
            route: Some("dashboard".to_owned()),
            hash: None,
            name: json!({ "en": "Dashboard", "id": "Beranda" }),
            description: Value::Null,
            kind: "p".to_owned(),
            order: Some(1),
            audience: MenuAudience::Role,
            deleted_at: None,
            created_at: Some("2026-01-01T00:00:00Z".parse().expect("instant")),
            updated_at: Some("2026-01-02T00:00:00Z".parse().expect("instant")),
            roles: vec![MenuRole {
                id: "r-admin".to_owned(),
                name: "Admin".to_owned(),
                guard_name: "api".to_owned(),
            }],
            included_users: Vec::new(),
            excluded_users: vec!["u-1".to_owned()],
            children_count: None,
        }
    }

    #[laravel::test(app = create)]
    fn the_list_row_prints_the_pivots_and_hides_an_uncounted_child_total() {
        let presented = list_row(&row());

        assert_eq!(presented["role_ids"], json!(["r-admin"]));
        assert_eq!(presented["user_exclude_ids"], json!(["u-1"]));
        assert_eq!(presented["audience"], "role");
        assert_eq!(presented["children_count"], Value::Null, "`whenCounted` omits the key");
        assert!(presented.get("children_count").is_none());
    }

    #[laravel::test(app = create)]
    fn the_detail_row_appends_the_timestamp_triples() {
        let presented = detail_row(&row(), "en");

        assert_eq!(presented["created_at"], "2026-01-01T00:00:00+00:00");
        assert_eq!(presented["updated_at_formatted"], "02 Jan 2026 00:00");
    }

    #[laravel::test(app = create)]
    fn a_trashed_row_carries_its_ancestor_path() {
        let mut child = row();
        child.id = "m-child".to_owned();
        child.parent_id = Some("m-1".to_owned());
        child.deleted_at = Some("2026-02-01T00:00:00Z".parse().expect("instant"));

        let catalog = vec![row(), child.clone()];
        let presented = trashed_row(&child, &catalog, "en", "en");

        assert_eq!(presented["ancestor_chain"][0]["name"], "Dashboard");
        assert_eq!(presented["ancestor_chain"][0]["is_trashed"], json!(false));
        assert_eq!(presented["ancestor_path"], "Dashboard");
        assert_eq!(presented["deleted_at"], "2026-02-01T00:00:00+00:00");
    }
}
