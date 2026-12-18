//! `Support\ListActions\PaymentGatewayQueryRowActions`.

use std::collections::BTreeMap;

use serde_json::Value;

use core_platform::localization;
use core_platform::support::row_action::{Confirm, QueryRowAction};

use crate::payment_gateway::model::PaymentGateway;

/// `resolve($model, $actor)`: `edit` nav action and `delete` mutation with a confirmation prompt.
pub fn resolve(gateway: &PaymentGateway, locale: &str) -> Vec<QueryRowAction> {
    let mut params = BTreeMap::new();
    params.insert("id".to_owned(), Value::String(gateway.id.clone()));

    vec![
        QueryRowAction::nav(
            "edit",
            localization::get(locale, "ui.actions.edit"),
            "pencil",
            "primary",
            "payment-gateways.edit",
            params,
            BTreeMap::new(),
        ),
        QueryRowAction::mutate(
            "delete",
            localization::get(locale, "ui.actions.delete"),
            "trash3",
            "danger",
            "DELETE",
            format!("payment-gateways/{}", gateway.id),
            Some(Confirm::new(
                localization::get(locale, "ui.datatable.delete"),
                localization::get(locale, "web/payments.gateways.confirm_delete"),
            )),
        ),
    ]
}
