//! `Support\ListActions\SubscriptionQueryRowActions`: the subscription list's two links.
//!
//! Every row carries `view` (`info`, `eye`) to `subscriptions.show` and `edit` (`primary`,
//! `pencil`) to `subscriptions.edit`, each with the row id. PHP returns `[]` for a model that
//! is not a `Subscription`, which Rust cannot construct here.

use std::collections::BTreeMap;

use serde_json::Value;

use core_platform::localization;
use core_platform::support::row_action::QueryRowAction;

use crate::payment_gateway::model::Subscription;

/// `resolve($model, $actor)`: the two `nav` actions, labelled in the request's locale.
pub fn resolve(subscription: &Subscription, locale: &str) -> Vec<QueryRowAction> {
    let mut params = BTreeMap::new();
    params.insert("id".to_owned(), Value::String(subscription.id.clone()));

    vec![
        QueryRowAction::nav(
            "view",
            localization::get(locale, "ui.datatable.view"),
            "eye",
            "info",
            "subscriptions.show",
            params.clone(),
            BTreeMap::new(),
        ),
        QueryRowAction::nav(
            "edit",
            localization::get(locale, "ui.actions.edit"),
            "pencil",
            "primary",
            "subscriptions.edit",
            params,
            BTreeMap::new(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::payment_gateway::enums::{BillingCycle, SubscriptionStatus};

    fn subscription(id: &str) -> Subscription {
        Subscription {
            id: id.to_owned(),
            subscription_number: "SUB-20260101-AAAAAA".to_owned(),
            subscriber_name: "A".to_owned(),
            subscriber_email: "a@example.com".to_owned(),
            subscriber_phone: None,
            plan_name: "P".to_owned(),
            plan_description: None,
            billing_cycle: BillingCycle::Monthly,
            amount: 1.0,
            currency: "IDR".to_owned(),
            status: SubscriptionStatus::Trial,
            trial_ends_at: None,
            started_at: None,
            expires_at: None,
            auto_renew: true,
            cancelled_at: None,
            cancellation_reason: None,
            metadata: None,
            created_at: None,
            updated_at: None,
        }
    }

    #[test]
    fn every_row_links_to_the_view_and_edit_screens() {
        let actions = resolve(&subscription("sub-1"), "en");
        let view = actions[0].to_array();
        let edit = actions[1].to_array();

        assert_eq!(view["key"], serde_json::json!("view"));
        assert_eq!(view["label"], serde_json::json!("View"));
        assert_eq!(view["variant"], serde_json::json!("info"));
        assert_eq!(view["icon"], serde_json::json!("eye"));
        assert_eq!(view["route"], serde_json::json!("subscriptions.show"));
        assert_eq!(view["params"], serde_json::json!({ "id": "sub-1" }));

        assert_eq!(edit["key"], serde_json::json!("edit"));
        assert_eq!(edit["label"], serde_json::json!("Edit"));
        assert_eq!(edit["variant"], serde_json::json!("primary"));
        assert_eq!(edit["icon"], serde_json::json!("pencil"));
        assert_eq!(edit["route"], serde_json::json!("subscriptions.edit"));
        assert_eq!(edit["params"], serde_json::json!({ "id": "sub-1" }));
    }

    #[test]
    fn the_labels_follow_the_request_locale() {
        let actions = resolve(&subscription("sub-1"), "id");

        assert_eq!(actions[0].to_array()["label"], serde_json::json!("Lihat"));
        assert_eq!(actions[1].to_array()["label"], serde_json::json!("Ubah"));
    }
}
