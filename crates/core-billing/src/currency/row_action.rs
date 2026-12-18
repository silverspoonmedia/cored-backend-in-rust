//! `CurrencyQueryRowActions`: the activation switch, and the settlement pointer on every row
//! that is not already the settlement currency. Both are `PUT currencies/{code}`.

use std::collections::BTreeMap;

use serde_json::Value;

use core_platform::localization;
use core_platform::support::row_action::QueryRowAction;

use crate::currency::model::Currency;

/// `resolve($model, $actor)`: empty for a reader without `manage settings`.
pub fn resolve(currency: &Currency, manage: bool, locale: &str) -> Vec<QueryRowAction> {
    if !manage {
        return Vec::new();
    }

    let path = format!("currencies/{}", currency.code);
    let mut actions = vec![QueryRowAction::mutate(
        "toggle",
        localization::get(
            locale,
            if currency.is_active {
                "list_actions.deactivate"
            } else {
                "list_actions.activate"
            },
        ),
        if currency.is_active { "pause" } else { "play" },
        "secondary",
        "PUT",
        &path,
        None,
    )];

    if !currency.is_settlement {
        actions.push(QueryRowAction::mutate(
            "set_settlement",
            localization::get(locale, "list_actions.set_settlement"),
            "check2-circle",
            "primary",
            "PUT",
            &path,
            None,
        ));
    }

    let _ = BTreeMap::<String, Value>::new();

    actions
}
