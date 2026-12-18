//! `UserManagementResource`, `UserRoleSummaryResource`, `UserManagementPresenter`, and
//! `UserQueryRowActions`: the JSON the SPA's user screens read.
//!
//! `FormatsPresentation` is why every instant appears three times: the raw ISO string is the
//! machine value, `_formatted` is the absolute reading, `_human` the relative phrase. The rows
//! are built by hand rather than by deriving `Serialize` on a model, because PHP's resource
//! fixes a key order (roles before the timestamps) and hides everything it does not name.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::localization;
use crate::support::presentation::date;
use crate::support::row_action::{Confirm, QueryRowAction};
use laravel::time::Timestamp;

use super::kinds::DomainKind;
use super::role::RoleRow;

/// One `users` row as Identity reads it, without the columns nothing presents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    pub id: String,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    /// `$user->roles`, loaded only when the request presents them.
    pub roles: Vec<RoleRow>,
}

impl UserRow {
    /// `UserManagementResource::toArray()`.
    pub fn present(&self, locale: &str) -> Value {
        let mut object = Map::new();
        object.insert("id".to_owned(), Value::String(self.id.clone()));
        object.insert("name".to_owned(), Value::String(self.name.clone()));
        object.insert("email".to_owned(), Value::String(self.email.clone()));

        insert_dates(&mut object, "email_verified_at", self.email_verified_at, locale);
        object.insert(
            "roles".to_owned(),
            Value::Array(self.roles.iter().map(present_role).collect()),
        );
        insert_dates(&mut object, "created_at", self.created_at, locale);
        insert_dates(&mut object, "updated_at", self.updated_at, locale);

        Value::Object(object)
    }
}

/// `UserRoleSummaryResource::toArray()` and `presentAssignableRoles()`, one shape.
pub fn present_role(role: &RoleRow) -> Value {
    serde_json::json!({
        "name": role.name,
        "level": role.level,
        "domain_kind": role.domain_kind.as_str(),
    })
}

/// `UserQueryRowActions::resolve($model, $actor)`.
///
/// Every row offers `edit`; `delete` joins only when the actor holds `delete user` and is not
/// the row itself, so an administrator is never offered the button that would delete them.
pub fn user_row_actions(actor_id: &str, actor_can_delete: bool, target: &UserRow, locale: &str) -> Vec<QueryRowAction> {
    let mut actions = vec![QueryRowAction::nav(
        "edit",
        localization::get(locale, "ui.actions.edit"),
        "pencil",
        "secondary",
        "users.edit",
        BTreeMap::from([("id".to_owned(), Value::String(target.id.clone()))]),
        BTreeMap::new(),
    )];

    if actor_can_delete && actor_id != target.id {
        actions.push(QueryRowAction::mutate(
            "delete",
            localization::get(locale, "ui.actions.delete"),
            "trash3",
            "danger",
            "DELETE",
            format!("users/{}", target.id),
            Some(Confirm::new(
                localization::get(locale, "ui.datatable.delete"),
                localization::get(locale, "ui.datatable.confirm.delete_user"),
            )),
        ));
    }

    actions
}

fn insert_dates(object: &mut Map<String, Value>, key: &str, value: Option<Timestamp>, locale: &str) {
    let (iso, formatted, human) = date::pack(value, locale);

    object.insert(key.to_owned(), option(iso));
    object.insert(format!("{key}_formatted"), option(formatted));
    object.insert(format!("{key}_human"), option(human));
}

fn option(value: Option<String>) -> Value {
    value.map_or(Value::Null, Value::String)
}

#[allow(dead_code)]
const _: DomainKind = DomainKind::Core;

#[cfg(test)]
mod tests {
    use super::*;
    use laravel::testing::prelude::*;

    /// `#[laravel::test]` boots the application from this crate, so the relative companion
    /// (`laravel::now()`) has the clock it reads inside a request.
    fn create() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create()
    }

    fn user() -> UserRow {
        UserRow {
            id: "01HQ".to_owned(),
            name: "Ayu".to_owned(),
            email: "ayu@example.com".to_owned(),
            email_verified_at: Some("2026-01-01T00:00:00Z".parse().expect("instant")),
            created_at: Some("2026-01-01T00:00:00Z".parse().expect("instant")),
            updated_at: Some("2026-01-02T03:04:05Z".parse().expect("instant")),
            roles: vec![RoleRow {
                id: "r1".to_owned(),
                name: "Admin".to_owned(),
                guard_name: "api".to_owned(),
                domain_kind: DomainKind::Core,
                level: Some(100),
            }],
        }
    }

    #[laravel::test(app = create)]
    fn the_resource_keeps_php_key_order_and_triples_every_instant() {
        let presented = user().present("en");

        assert_eq!(presented["id"], "01HQ");
        assert_eq!(presented["email_verified_at"], "2026-01-01T00:00:00+00:00");
        assert_eq!(
            presented["email_verified_at_formatted"], "01 Jan 2026 00:00",
            "the instant prints in the app's UTC zone, as Carbon does"
        );
        assert_eq!(
            presented["roles"][0],
            serde_json::json!({ "name": "Admin", "level": 100, "domain_kind": "core" })
        );
    }

    #[laravel::test(app = create)]
    fn the_id_translation_reads_the_month_names() {
        let presented = user().present("id");

        assert_eq!(presented["created_at_formatted"], "01 Jan 2026 00:00");
    }

    #[test]
    fn a_row_offers_edit_always_and_delete_only_for_another_row() {
        let target = user();
        let actions = user_row_actions("actor", true, &target, "en");

        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].to_array()["route"], "users.edit");
        assert_eq!(actions[0].to_array()["params"]["id"], "01HQ");
        assert_eq!(actions[1].to_array()["method"], "DELETE");
        assert_eq!(
            actions[1].to_array()["confirm"]["text"],
            "Are you sure you want to delete this user?"
        );

        let own = user_row_actions("01HQ", true, &target, "en");
        assert_eq!(own.len(), 1, "a user is never offered their own delete");

        let unprivileged = user_row_actions("actor", false, &target, "en");
        assert_eq!(unprivileged.len(), 1);
    }

    #[test]
    fn a_translated_row_speaks_indonesian() {
        let actions = user_row_actions("actor", true, &user(), "id");

        assert_eq!(actions[0].label, "Ubah");
        assert_eq!(actions[1].label, "Hapus");
        assert_eq!(
            actions[1].to_array()["confirm"]["text"],
            "Yakin ingin menghapus pengguna ini?"
        );
    }
}
