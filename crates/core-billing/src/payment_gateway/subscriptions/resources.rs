//! `Http\Resources\SubscriptionResource`.
//!
//! The subscription keeps PHP's presentation split: `amount` as the `decimal:2` cast string and
//! `amount_formatted` beside it, each date as ISO plus its absolute and relative companions
//! (`FormatsPresentation::moneyFields()` / `dateFields()`).
//!
//! `invoice` is present only when the caller loaded the relation (`SubscriptionRepository`
//! eager-loads it on `findOrFail`, `show`, `store`, and `update`; `all()` leaves it absent).
//! When loaded it renders through `InvoiceResource` with the staff view — `toArray()` calls
//! `viewerIsInvoiceStaff()` with the request's user, and the subscription surface carries no
//! buyer path.

use serde_json::{Map, Value};

use core_platform::support::presentation::{date, money};

use crate::payment_gateway::invoices::resources::{self as invoice_resources, InvoiceRelations};
use crate::payment_gateway::model::{Invoice, PaymentGateway, Subscription};

/// The relations `SubscriptionResource` reads when the caller loaded them.
pub struct SubscriptionRelations<'a> {
    /// `whenLoaded('invoice')`: `Some` renders the eager-loaded invoice, `None` drops the key.
    pub invoice: Option<&'a Invoice>,
    pub invoice_relations: InvoiceRelations<'a>,
}

impl Default for SubscriptionRelations<'_> {
    fn default() -> Self {
        Self {
            invoice: None,
            invoice_relations: InvoiceRelations {
                gateway: None,
                payment_gateway_loaded: false,
                route_snapshot: None,
                snapshot_gateway: None,
                invoiceable_status: None,
                checkout_session: None,
            },
        }
    }
}

/// `SubscriptionResource::toArray()`.
pub fn subscription(subscription: &Subscription, relations: &SubscriptionRelations<'_>, locale: &str) -> Value {
    let currency = subscription.currency.as_str();
    let mut object = Map::new();

    object.insert("id".to_owned(), Value::String(subscription.id.clone()));
    object.insert(
        "subscription_number".to_owned(),
        Value::String(subscription.subscription_number.clone()),
    );
    object.insert(
        "subscriber_name".to_owned(),
        Value::String(subscription.subscriber_name.clone()),
    );
    object.insert(
        "subscriber_email".to_owned(),
        Value::String(subscription.subscriber_email.clone()),
    );
    object.insert(
        "subscriber_phone".to_owned(),
        option(subscription.subscriber_phone.clone()),
    );
    object.insert("plan_name".to_owned(), Value::String(subscription.plan_name.clone()));
    object.insert(
        "plan_description".to_owned(),
        option(subscription.plan_description.clone()),
    );
    object.insert(
        "billing_cycle".to_owned(),
        Value::String(subscription.billing_cycle.as_str().to_owned()),
    );
    insert_money(&mut object, "amount", subscription.amount, currency, locale);
    object.insert("currency".to_owned(), Value::String(subscription.currency.clone()));
    object.insert(
        "status".to_owned(),
        Value::String(subscription.status.as_str().to_owned()),
    );
    insert_dates(&mut object, "trial_ends_at", subscription.trial_ends_at, locale);
    insert_dates(&mut object, "started_at", subscription.started_at, locale);
    insert_dates(&mut object, "expires_at", subscription.expires_at, locale);
    object.insert("auto_renew".to_owned(), Value::Bool(subscription.auto_renew));
    insert_dates(&mut object, "cancelled_at", subscription.cancelled_at, locale);

    if let Some(invoice) = relations.invoice {
        object.insert(
            "invoice".to_owned(),
            invoice_resources::invoice(invoice, &relations.invoice_relations, locale, true),
        );
    }

    insert_dates(&mut object, "created_at", subscription.created_at, locale);
    insert_dates(&mut object, "updated_at", subscription.updated_at, locale);

    Value::Object(object)
}

/// `FormatsPresentation::moneyFields()`: the cast string stays raw, the companion is display.
fn insert_money(object: &mut Map<String, Value>, key: &str, amount: f64, currency: &str, locale: &str) {
    object.insert(key.to_owned(), Value::String(format!("{amount:.2}")));

    let raw = Value::from(amount);
    object.insert(
        format!("{key}_formatted"),
        option(money::formatted(Some(&raw), Some(currency), locale)),
    );
}

/// `FormatsPresentation::dateFields()`: ISO raw, absolute and relative companions.
fn insert_dates(object: &mut Map<String, Value>, key: &str, value: Option<core_platform::support::Instant>, locale: &str) {
    let (iso, formatted, human) = date::pack(value, locale);
    object.insert(key.to_owned(), option(iso));
    object.insert(format!("{key}_formatted"), option(formatted));
    object.insert(format!("{key}_human"), option(human));
}

fn option<T: Into<Value>>(value: Option<T>) -> Value {
    value.map_or(Value::Null, Into::into)
}

/// The gateway pair the nested staff invoice may carry; re-exported so callers hydrate the
/// relation with the same shape.
pub fn gateway_pair(gateway: &PaymentGateway) -> Value {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(gateway.id.clone()));
    object.insert("name".to_owned(), Value::String(gateway.name.clone()));
    object.insert("display_name".to_owned(), Value::String(gateway.display_name.clone()));

    Value::Object(object)
}

#[cfg(test)]
mod tests {
    use super::*;

    use laravel::testing::prelude::*;

    use crate::payment_gateway::enums::{BillingCycle, DisbursementStatus, SubscriptionStatus};

    fn create() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create()
    }

    fn sample() -> Subscription {
        Subscription {
            id: "sub".to_owned(),
            subscription_number: "SUB-20260101-ABCDEF".to_owned(),
            subscriber_name: "Parity Probe".to_owned(),
            subscriber_email: "probe@example.com".to_owned(),
            subscriber_phone: None,
            plan_name: "Probe Plan".to_owned(),
            plan_description: None,
            billing_cycle: BillingCycle::Monthly,
            amount: 149_000.0,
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

    fn invoice() -> Invoice {
        Invoice {
            id: "inv".to_owned(),
            invoiceable_id: "sub".to_owned(),
            invoiceable_type: "subscription".to_owned(),
            payment_gateway_id: None,
            invoice_number: "INV-20260101-AAAAAA".to_owned(),
            external_transaction_id: None,
            payment_method: "pending".to_owned(),
            payment_channel_code: None,
            payment_channel_route_id: None,
            payment_channel_route_snapshot_id: None,
            subtotal: 149_000.0,
            payment_channel_fee: 0.0,
            customer_gross_total: 149_000.0,
            currency: "IDR".to_owned(),
            status: "pending".to_owned(),
            paid_at: None,
            expired_at: None,
            withdrawable_at: None,
            disbursement_status: DisbursementStatus::None,
            disbursement_processing_at: None,
            disbursed_at: None,
            disbursement_reference: None,
            funds_last_reconciled_at: None,
            created_at: None,
            updated_at: None,
        }
    }

    #[laravel::test(app = create)]
    fn without_the_relation_the_invoice_key_is_absent() {
        let presented = subscription(&sample(), &SubscriptionRelations::default(), "en");
        let object = presented.as_object().expect("object");

        assert_eq!(object["amount"], serde_json::json!("149000.00"));
        assert_eq!(object["amount_formatted"], serde_json::json!("IDR 149,000.00"));
        assert_eq!(object["billing_cycle"], serde_json::json!("monthly"));
        assert!(!object.contains_key("invoice"));
        assert_eq!(object["trial_ends_at"], serde_json::Value::Null);
    }

    #[laravel::test(app = create)]
    fn a_loaded_invoice_renders_with_the_staff_view() {
        let invoice = invoice();
        let relations = SubscriptionRelations {
            invoice: Some(&invoice),
            invoice_relations: InvoiceRelations {
                gateway: None,
                payment_gateway_loaded: false,
                route_snapshot: None,
                snapshot_gateway: None,
                invoiceable_status: Some("trial".to_owned()),
                checkout_session: None,
            },
        };

        let presented = subscription(&sample(), &relations, "en");
        let nested = &presented["invoice"];

        assert_eq!(nested["invoiceable_type"], serde_json::json!("subscription"));
        assert_eq!(nested["invoiceable_status"], serde_json::json!("trial"));
        assert_eq!(nested["subtotal"], serde_json::json!("149000.00"));
        assert!(!nested.as_object().expect("object").contains_key("payment_gateway"));
        assert_eq!(nested["disbursement_status"], serde_json::json!("none"));
    }

    #[laravel::test(app = create)]
    fn a_timestamp_carries_iso_and_both_companions() {
        let mut model = sample();
        model.created_at = Some("2026-01-01T00:00:00Z".parse().expect("timestamp"));

        let presented = subscription(&model, &SubscriptionRelations::default(), "en");

        assert_eq!(presented["created_at"], serde_json::json!("2026-01-01T00:00:00+00:00"));
        assert_eq!(presented["created_at_formatted"], serde_json::json!("01 Jan 2026 00:00"));
        assert!(presented["created_at_human"].is_string());
    }
}
