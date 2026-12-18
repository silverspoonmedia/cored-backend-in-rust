//! `Support\ListActions\NotificationAudienceQueryRowActions`: the row's `edit` action.
//!
//! The admin audience list is a plain array (no table), so `attach()` zips each presented row
//! with itself: an actor who may `manage settings` gets the pencil, everyone else gets `[]`.

use std::collections::BTreeMap;

use serde_json::Value;

use core_platform::localization;
use core_platform::support::row_action::QueryRowAction;

/// `resolve($model, $actor)`.
pub fn resolve(row: &Value, can_manage_settings: bool, locale: &str) -> Vec<QueryRowAction> {
    let Some(kind) = row.get("type").and_then(serde_json::Value::as_str) else {
        return Vec::new();
    };
    if kind.is_empty() || !can_manage_settings {
        return Vec::new();
    }

    let mut params = BTreeMap::new();
    params.insert("type".to_owned(), serde_json::Value::String(kind.to_owned()));

    vec![QueryRowAction::nav(
        "edit",
        localization::get(locale, "ui.actions.edit"),
        "pencil",
        "primary",
        "notification-audiences.edit",
        params,
        BTreeMap::new(),
    )]
}
