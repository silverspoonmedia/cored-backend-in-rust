//! Row actions for the two admin lists: a single `view` navigation, identical shape.
//!
//! `ActivityLogQueryRowActions` and `ErrorLogQueryRowActions` differ only in the route they point
//! at, so one function takes the route name.

use std::collections::BTreeMap;

use serde_json::Value;

use core_platform::localization;
use core_platform::support::row_action::QueryRowAction;

/// `resolve($model, $actor)` for a row whose `id` is the navigation parameter.
pub fn view(route: &str, id: &str, locale: &str) -> Vec<QueryRowAction> {
    let mut params = BTreeMap::new();
    params.insert("id".to_owned(), Value::String(id.to_owned()));

    vec![QueryRowAction::nav(
        "view",
        localization::get(locale, "list_actions.view_detail"),
        "eye",
        "secondary",
        route,
        params,
        BTreeMap::new(),
    )]
}

/// `ActivityLogQueryRowActions::resolve()`.
pub fn activity(entry: &crate::activity::Activity, locale: &str) -> Vec<QueryRowAction> {
    view("activity-logs.show", &entry.id.to_string(), locale)
}

/// `ErrorLogQueryRowActions::resolve()`.
pub fn error(entry: &crate::error::ErrorLog, locale: &str) -> Vec<QueryRowAction> {
    view("error-logs.show", &entry.id, locale)
}
