//! `Support\ListActions\ServiceQueryRowActions`: view for a reader, edit and delete for a
//! `manage service` holder.

use std::collections::BTreeMap;

use serde_json::Value;

use core_platform::localization;
use core_platform::support::row_action::{Confirm, QueryRowAction};

use crate::service::model::Service;

/// `resolve($model, $actor)`: the view link for everybody, edit and delete only for a
/// `manage service` holder. PHP's builder needs an `$actor` to authorise with, so a guest
/// gets nothing at all and the caller decides that before it calls here.
pub fn resolve(service: &Service, manage: bool, locale: &str) -> Vec<QueryRowAction> {
    let mut params = BTreeMap::new();
    params.insert("id".to_owned(), Value::String(service.id.clone()));

    let mut actions = vec![QueryRowAction::nav(
        "view",
        localization::get(locale, "ui.datatable.view"),
        "eye",
        "info",
        "services.show",
        params.clone(),
        BTreeMap::new(),
    )];

    if manage {
        actions.push(QueryRowAction::nav(
            "edit",
            localization::get(locale, "ui.actions.edit"),
            "pencil",
            "primary",
            "services.edit",
            params,
            BTreeMap::new(),
        ));
        actions.push(QueryRowAction::mutate(
            "delete",
            localization::get(locale, "ui.actions.delete"),
            "trash3",
            "danger",
            "DELETE",
            format!("services/{}", service.id),
            Some(Confirm::new(
                localization::get(locale, "ui.datatable.delete"),
                localization::get(locale, "list_actions.confirm.delete_service"),
            )),
        ));
    }

    actions
}
