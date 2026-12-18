//! `Services\SubscriptionService`: the subscription mirror's list, read, create, update, and
//! delete, plus the pending invoice every new subscription carries.
//!
//! PHP injects `SubscriptionRepositoryInterface`, `InvoiceRepositoryInterface`, and
//! `PaymentRealtime`. The repository's `findOrFail()` eager-loads `invoice`, `all()` does not,
//! and `create()` / `update()` answer `fresh(['invoice'])`; this module keeps the same relation
//! set in [`SubscriptionRow`].
//!
//! `create()` always opens one pending `invoices` row (`invoiceable_type = subscription`,
//! `payment_method = pending`, `subtotal = customer_gross_total = amount`, `currency` copied
//! from the subscription), generates `SUB-{Ymd}-{6 upper alnum}`, and broadcasts
//! `SubscriptionChanged('created', id)`. `delete()` removes an attached pending invoice first
//! so no payable orphan is left behind.

use laravel::db;

use core_platform::support::envelope;
use core_platform::support::instant;

use crate::payment_gateway::invoices::service as invoice_service;
use crate::payment_gateway::model::{self, Invoice, Subscription};
use crate::payment_gateway::realtime;
use crate::payment_gateway::subscriptions::requests::{StoreSubscription, UpdateSubscription};
use crate::payment_gateway::subscriptions::resources::{self as subscription_resources, SubscriptionRelations};

/// One listed subscription with the relations `SubscriptionResource` reads.
pub struct SubscriptionRow {
    pub subscription: Subscription,
    pub invoice: Option<Invoice>,
}

impl SubscriptionRow {
    /// The relation set for the row's `SubscriptionResource::toArray()`.
    pub fn relations(&self) -> SubscriptionRelations<'_> {
        match &self.invoice {
            Some(invoice) => SubscriptionRelations {
                invoice: Some(invoice),
                invoice_relations: super::super::invoices::resources::InvoiceRelations {
                    gateway: None,
                    payment_gateway_loaded: true,
                    route_snapshot: None,
                    snapshot_gateway: None,
                    invoiceable_status: Some(self.subscription.status.as_str().to_owned()),
                    checkout_session: None,
                },
            },
            None => SubscriptionRelations::default(),
        }
    }
}

/// The relation set for one bound row (show / store / update), with the invoice's own relations
/// hydrated from the row's `payment_gateway_id` and route snapshot.
pub struct LoadedSubscription {
    pub subscription: Subscription,
    pub invoice: Option<Invoice>,
    pub gateway: Option<model::PaymentGateway>,
    pub route_snapshot: Option<model::PaymentChannelRouteSnapshot>,
    pub snapshot_gateway: Option<model::PaymentGateway>,
}

impl LoadedSubscription {
    /// The relation set for the row's `SubscriptionResource::toArray()`.
    pub fn relations(&self) -> SubscriptionRelations<'_> {
        let Some(invoice) = &self.invoice else {
            return SubscriptionRelations::default();
        };

        SubscriptionRelations {
            invoice: Some(invoice),
            invoice_relations: super::super::invoices::resources::InvoiceRelations {
                gateway: self.gateway.as_ref(),
                // `SubscriptionResource` wraps the invoice in `InvoiceResource` without
                // `loadMissing('paymentGateway')`; PHP's `whenLoaded('paymentGateway')`
                // therefore omits the key unless the repository eager-loaded it.
                payment_gateway_loaded: false,
                route_snapshot: self.route_snapshot.as_ref(),
                snapshot_gateway: self.snapshot_gateway.as_ref(),
                invoiceable_status: Some(self.subscription.status.as_str().to_owned()),
                checkout_session: None,
            },
        }
    }

    pub fn presented(&self, locale: &str) -> serde_json::Value {
        subscription_resources::subscription(&self.subscription, &self.relations(), locale)
    }
}

/// `list()`: every subscription, newest first, without the invoice relation.
pub async fn list() -> laravel::Result<Vec<SubscriptionRow>> {
    let rows: Vec<model::SubscriptionRow> = subscriptions_query().latest("created_at").latest("id").get().await?;

    Ok(rows
        .into_iter()
        .map(|row| SubscriptionRow {
            subscription: row.into(),
            invoice: None,
        })
        .collect())
}

/// Render one listed row for the handler (no relation hydration beyond the invoice).
pub fn presented_row(row: &SubscriptionRow, locale: &str) -> serde_json::Value {
    subscription_resources::subscription(&row.subscription, &row.relations(), locale)
}

/// `findOrFail($id)` with `with('invoice')`: the bound row, or PHP's `404 Data not found.`.
pub async fn get(id: &str) -> laravel::Result<LoadedSubscription> {
    let subscription = match model::subscription(id).await? {
        Some(subscription) => subscription,
        None => return Err(binding_miss()),
    };

    hydrate(subscription).await
}

/// `create($data)`: store the subscription, open its pending invoice, broadcast `created`, and
/// return the row fresh with `invoice`.
pub async fn create(input: StoreSubscription) -> laravel::Result<LoadedSubscription> {
    let now = instant();
    let subscription = Subscription {
        id: crate::currency::exchange_rates::uuid_v7(),
        subscription_number: generate_subscription_number().await?,
        subscriber_name: input.subscriber_name.unwrap_or_default(),
        subscriber_email: input.subscriber_email.unwrap_or_default(),
        subscriber_phone: input.subscriber_phone.clone(),
        plan_name: input.plan_name.unwrap_or_default(),
        plan_description: input.plan_description.clone(),
        billing_cycle: input
            .billing_cycle
            .unwrap_or(crate::payment_gateway::enums::BillingCycle::Monthly),
        amount: input.amount.unwrap_or(0.0),
        currency: input.currency.clone().unwrap_or_else(|| "IDR".to_owned()),
        status: input
            .status
            .unwrap_or(crate::payment_gateway::enums::SubscriptionStatus::Trial),
        trial_ends_at: input.trial_ends_at.as_deref().and_then(parse_timestamp),
        started_at: input.started_at.as_deref().and_then(parse_timestamp),
        expires_at: input.expires_at.as_deref().and_then(parse_timestamp),
        auto_renew: input.auto_renew.unwrap_or(true),
        cancelled_at: None,
        cancellation_reason: None,
        metadata: input.metadata.clone(),
        created_at: Some(now),
        updated_at: Some(now),
    };

    insert(&subscription).await?;

    let payment_gateway_id = input.payment_gateway_id.clone().filter(|id| !id.is_empty());
    create_pending_invoice(&subscription, payment_gateway_id.as_deref()).await?;

    realtime::subscription_changed("created", Some(&subscription.id)).await;

    get(&subscription.id).await
}

/// `update($id, $data)`: patch the row, broadcast `updated`, and return it fresh with `invoice`.
pub async fn update(id: &str, input: UpdateSubscription) -> laravel::Result<LoadedSubscription> {
    let mut subscription = match model::subscription(id).await? {
        Some(subscription) => subscription,
        None => return Err(binding_miss()),
    };

    if let Some(value) = input.subscriber_name {
        subscription.subscriber_name = value;
    }
    if let Some(value) = input.subscriber_email {
        subscription.subscriber_email = value;
    }
    if let Some(value) = input.subscriber_phone {
        subscription.subscriber_phone = Some(value);
    }
    if let Some(value) = input.plan_name {
        subscription.plan_name = value;
    }
    if let Some(value) = input.plan_description {
        subscription.plan_description = Some(value);
    }
    if let Some(value) = input.billing_cycle {
        subscription.billing_cycle = value;
    }
    if let Some(value) = input.amount {
        subscription.amount = value;
    }
    if let Some(value) = input.currency {
        subscription.currency = value;
    }
    if let Some(value) = input.status {
        subscription.status = value;
    }
    if let Some(value) = input.trial_ends_at {
        subscription.trial_ends_at = parse_timestamp(&value);
    }
    if let Some(value) = input.started_at {
        subscription.started_at = parse_timestamp(&value);
    }
    if let Some(value) = input.expires_at {
        subscription.expires_at = parse_timestamp(&value);
    }
    if let Some(value) = input.auto_renew {
        subscription.auto_renew = value;
    }
    if let Some(value) = input.cancelled_at {
        subscription.cancelled_at = parse_timestamp(&value);
    }
    if let Some(value) = input.cancellation_reason {
        subscription.cancellation_reason = Some(value);
    }
    if let Some(value) = input.metadata {
        subscription.metadata = Some(value);
    }
    subscription.updated_at = Some(instant());

    update_row(&subscription).await?;

    realtime::subscription_changed("updated", Some(&subscription.id)).await;

    get(&subscription.id).await
}

/// `delete($id)`: drop a pending attached invoice first, delete the row, broadcast `deleted`.
pub async fn delete(id: &str) -> laravel::Result<()> {
    let subscription = match model::subscription(id).await? {
        Some(subscription) => subscription,
        None => return Err(binding_miss()),
    };

    if let Some(invoice) = invoice_service::get(&subscription.id).await.ok().map(|row| row.invoice) {
        if invoice.status == "pending" {
            db::table("invoices")
                .filter(db::col("id").eq(invoice.id.as_str()))
                .delete()
                .await?;
        }
    }

    db::table("subscriptions")
        .filter(db::col("id").eq(subscription.id.as_str()))
        .delete()
        .await?;

    realtime::subscription_changed("deleted", Some(&subscription.id)).await;

    Ok(())
}

/// `$subscription->invoice` for a polymorphic `morphOne(Invoice::class, 'invoiceable')`.
pub async fn invoice_for(subscription_id: &str) -> laravel::Result<Option<Invoice>> {
    let row: Option<model::InvoiceRow> = db::table("invoices")
        .select([
            "id",
            "invoiceable_id",
            "invoiceable_type",
            "payment_gateway_id",
            "invoice_number",
            "external_transaction_id",
            "payment_method",
            "payment_channel_code",
            "payment_channel_route_id",
            "payment_channel_route_snapshot_id",
            "subtotal",
            "payment_channel_fee",
            "customer_gross_total",
            "currency",
            "status",
            "paid_at",
            "expired_at",
            "withdrawable_at",
            "disbursement_status",
            "disbursement_processing_at",
            "disbursed_at",
            "disbursement_reference",
            "funds_last_reconciled_at",
            "created_at",
            "updated_at",
        ])
        .filter(db::col("invoiceable_id").eq(subscription_id))
        .filter(db::col("invoiceable_type").is_in(vec!["subscription", "App\\Domain\\PaymentGateway\\Models\\Subscription"]))
        .first()
        .await?;

    Ok(row.map(Invoice::from))
}

/// `generateSubscriptionNumber()`: `SUB-{Ymd}-{6 upper alnum}`, five attempts.
pub async fn generate_subscription_number() -> laravel::Result<String> {
    for _ in 0..5 {
        let days = core_platform::support::unix_seconds(instant()).div_euclid(86_400);
        let (year, month, day) = crate::service::enums::civil_from_days(days);
        let candidate = format!("SUB-{year:04}{month:02}{day:02}-{}", random_suffix());

        let taken = db::table("subscriptions")
            .filter(db::col("subscription_number").eq(candidate.as_str()))
            .exists()
            .await
            .unwrap_or(false);

        if !taken {
            return Ok(candidate);
        }
    }

    Err(envelope::error_of(
        "Unable to generate a unique subscription number after 5 attempts.".to_owned(),
        500,
        None,
    ))
}

fn subscriptions_query() -> db::Builder {
    db::table("subscriptions").select([
        "id",
        "subscription_number",
        "subscriber_name",
        "subscriber_email",
        "subscriber_phone",
        "plan_name",
        "plan_description",
        "billing_cycle",
        "amount",
        "currency",
        "status",
        "trial_ends_at",
        "started_at",
        "expires_at",
        "auto_renew",
        "cancelled_at",
        "cancellation_reason",
        "metadata",
        "created_at",
        "updated_at",
    ])
}

async fn insert(subscription: &Subscription) -> laravel::Result<()> {
    let metadata = subscription
        .metadata
        .as_ref()
        .map(|value| serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned()));

    db::table("subscriptions")
        .insert(db::values! {
            id: subscription.id.as_str(),
            subscription_number: subscription.subscription_number.as_str(),
            subscriber_name: subscription.subscriber_name.as_str(),
            subscriber_email: subscription.subscriber_email.as_str(),
            subscriber_phone: subscription.subscriber_phone.clone(),
            plan_name: subscription.plan_name.as_str(),
            plan_description: subscription.plan_description.clone(),
            billing_cycle: subscription.billing_cycle.as_str(),
            amount: crate::currency::model::decimal_bind(subscription.amount),
            currency: subscription.currency.as_str(),
            status: subscription.status.as_str(),
            trial_ends_at: subscription.trial_ends_at,
            started_at: subscription.started_at,
            expires_at: subscription.expires_at,
            auto_renew: subscription.auto_renew,
            cancelled_at: subscription.cancelled_at,
            cancellation_reason: subscription.cancellation_reason.clone(),
            metadata: metadata.clone(),
            created_at: subscription.created_at,
            updated_at: subscription.updated_at,
        })
        .await
        .map(|_| ())
}

async fn update_row(subscription: &Subscription) -> laravel::Result<()> {
    let metadata = subscription
        .metadata
        .as_ref()
        .map(|value| serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned()));

    db::table("subscriptions")
        .filter(db::col("id").eq(subscription.id.as_str()))
        .update(db::values! {
            subscriber_name: subscription.subscriber_name.as_str(),
            subscriber_email: subscription.subscriber_email.as_str(),
            subscriber_phone: subscription.subscriber_phone.clone(),
            plan_name: subscription.plan_name.as_str(),
            plan_description: subscription.plan_description.clone(),
            billing_cycle: subscription.billing_cycle.as_str(),
            amount: crate::currency::model::decimal_bind(subscription.amount),
            currency: subscription.currency.as_str(),
            status: subscription.status.as_str(),
            trial_ends_at: subscription.trial_ends_at,
            started_at: subscription.started_at,
            expires_at: subscription.expires_at,
            auto_renew: subscription.auto_renew,
            cancelled_at: subscription.cancelled_at,
            cancellation_reason: subscription.cancellation_reason.clone(),
            metadata: metadata.clone(),
            updated_at: subscription.updated_at,
        })
        .await
        .map(|_| ())
}

async fn create_pending_invoice(subscription: &Subscription, payment_gateway_id: Option<&str>) -> laravel::Result<()> {
    let now = instant();
    let invoice_id = crate::currency::exchange_rates::uuid_v7();

    db::table("invoices")
        .insert(db::values! {
            id: invoice_id.as_str(),
            invoiceable_id: subscription.id.as_str(),
            invoiceable_type: "subscription",
            payment_gateway_id: payment_gateway_id.map(str::to_owned),
            invoice_number: crate::service::invoices::generate_invoice_number().await?,
            payment_method: "pending",
            subtotal: crate::currency::model::decimal_bind(subscription.amount),
            payment_channel_fee: crate::currency::model::decimal_bind(0.0),
            customer_gross_total: crate::currency::model::decimal_bind(subscription.amount),
            currency: subscription.currency.as_str(),
            status: "pending",
            created_at: now,
            updated_at: now,
        })
        .await
        .map(|_| ())
}

/// `fresh(['invoice'])`: the invoice relation first, then its gateway and route snapshot.
async fn hydrate(subscription: Subscription) -> laravel::Result<LoadedSubscription> {
    let invoice = invoice_for(&subscription.id).await?;

    let (gateway, route_snapshot, snapshot_gateway) = match &invoice {
        Some(invoice) => {
            let gateway = match &invoice.payment_gateway_id {
                Some(id) => model::gateway(id).await?,
                None => None,
            };
            let route_snapshot = match &invoice.payment_channel_route_snapshot_id {
                Some(id) => model::snapshot(id).await?,
                None => None,
            };
            let snapshot_gateway = match &route_snapshot {
                Some(snapshot) => model::gateway(&snapshot.payment_gateway_id).await?,
                None => None,
            };

            (gateway, route_snapshot, snapshot_gateway)
        }
        None => (None, None, None),
    };

    Ok(LoadedSubscription {
        subscription,
        invoice,
        gateway,
        route_snapshot,
        snapshot_gateway,
    })
}

fn parse_timestamp(value: &str) -> Option<laravel::time::Timestamp> {
    value.trim().parse().ok()
}

/// `strtoupper(Str::random(6))` drawn from a fresh v7 uuid, which is unique per call.
fn random_suffix() -> String {
    const ALPHANUM: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

    let seed = crate::currency::exchange_rates::uuid_v7();
    seed.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|byte| ALPHANUM[(byte as usize) % ALPHANUM.len()] as char)
        .chain(ALPHANUM.iter().map(|byte| *byte as char))
        .take(6)
        .collect()
}

/// `findOrFail()`: the envelope the route-model binding answers.
fn binding_miss() -> laravel::Error {
    envelope::error_of(
        core_platform::localization::get(core_platform::localization::FALLBACK, "api/common.data_not_found"),
        404,
        None,
    )
}
