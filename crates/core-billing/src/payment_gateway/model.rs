//! The six PaymentGateway tables: the gateway registry, the buyer-facing channels with their
//! provider routes, the fee snapshot an invoice pins, the invoice itself, and the gateway
//! subscription mirror.
//!
//! Reads return whole rows in table order with the cast enums, so a presentation layer never
//! re-parses a string; writes are `updateOrCreate`-shaped helpers the materializer and the
//! admin services share.

use laravel::db::{self, FromRow};
use laravel::time::Timestamp;
use serde_json::Value;

use core_platform::support::instant;

use crate::payment_gateway::enums::{
    BillingCycle, ChannelRoutingType, DisbursementStatus, PaymentChannelKind, PaymentRouteRole,
    SubscriptionStatus,
};

/// `PaymentGateway`: the driver registry row.
#[derive(Debug, Clone, PartialEq)]
pub struct PaymentGateway {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub is_active: bool,
    pub priority: i64,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[derive(FromRow)]
struct PaymentGatewayRow {
    id: String,
    name: String,
    display_name: String,
    is_active: bool,
    priority: i64,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl From<PaymentGatewayRow> for PaymentGateway {
    fn from(row: PaymentGatewayRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            display_name: row.display_name,
            is_active: row.is_active,
            priority: row.priority,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// `PaymentChannel`: the buyer's choice (one VA bank, QRIS, an e-wallet).
#[derive(Debug, Clone, PartialEq)]
pub struct PaymentChannel {
    pub id: String,
    pub code: String,
    pub display_name: String,
    pub kind: PaymentChannelKind,
    pub is_active: bool,
    pub sort_order: i64,
    pub provider_bank_code: Option<String>,
    pub cheap_alt_code: Option<String>,
    pub routing_type: ChannelRoutingType,
    pub policy_key: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl PaymentChannel {
    /// `isQrisProxy()`.
    pub fn is_qris_proxy(&self) -> bool {
        self.routing_type == ChannelRoutingType::QrisProxy
    }
}

#[derive(FromRow)]
struct PaymentChannelRow {
    id: String,
    code: String,
    display_name: String,
    kind: String,
    is_active: bool,
    sort_order: i64,
    provider_bank_code: Option<String>,
    cheap_alt_code: Option<String>,
    routing_type: String,
    policy_key: Option<String>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl From<PaymentChannelRow> for PaymentChannel {
    fn from(row: PaymentChannelRow) -> Self {
        Self {
            id: row.id,
            code: row.code,
            display_name: row.display_name,
            kind: PaymentChannelKind::parse(&row.kind).unwrap_or(PaymentChannelKind::Va),
            is_active: row.is_active,
            sort_order: row.sort_order,
            provider_bank_code: row.provider_bank_code,
            cheap_alt_code: row.cheap_alt_code,
            routing_type: ChannelRoutingType::parse(&row.routing_type).unwrap_or(ChannelRoutingType::Dual),
            policy_key: row.policy_key,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// `PaymentChannelRoute`: one provider path for a channel.
#[derive(Debug, Clone, PartialEq)]
pub struct PaymentChannelRoute {
    pub id: String,
    pub payment_channel_id: String,
    pub payment_gateway_id: String,
    pub provider_payment_type: String,
    pub provider_payment_channel: Option<String>,
    pub priority: i64,
    pub route_role: PaymentRouteRole,
    pub settlement_days: i64,
    pub fee_flat: Option<i64>,
    pub fee_percent: Option<f64>,
    pub fee_vat_inclusive: bool,
    pub policy_tag: Option<String>,
    pub is_policy_managed: bool,
    pub is_active: bool,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[derive(FromRow)]
pub(crate) struct PaymentChannelRouteRow {
    id: String,
    payment_channel_id: String,
    payment_gateway_id: String,
    provider_payment_type: String,
    provider_payment_channel: Option<String>,
    priority: i64,
    route_role: String,
    settlement_days: i64,
    fee_flat: Option<i64>,
    #[db(rename = "fee_percent")]
    fee_percent: Option<laravel::numeric::Decimal>,
    fee_vat_inclusive: bool,
    policy_tag: Option<String>,
    is_policy_managed: bool,
    is_active: bool,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl From<PaymentChannelRouteRow> for PaymentChannelRoute {
    fn from(row: PaymentChannelRouteRow) -> Self {
        Self {
            id: row.id,
            payment_channel_id: row.payment_channel_id,
            payment_gateway_id: row.payment_gateway_id,
            provider_payment_type: row.provider_payment_type,
            provider_payment_channel: row.provider_payment_channel,
            priority: row.priority,
            route_role: PaymentRouteRole::parse(&row.route_role).unwrap_or(PaymentRouteRole::Primary),
            settlement_days: row.settlement_days,
            fee_flat: row.fee_flat,
            fee_percent: row.fee_percent.and_then(|value| value.to_f64()),
            fee_vat_inclusive: row.fee_vat_inclusive,
            policy_tag: row.policy_tag,
            is_policy_managed: row.is_policy_managed,
            is_active: row.is_active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// `PaymentChannelRouteSnapshot`: the fee picture an invoice pins.
#[derive(Debug, Clone, PartialEq)]
pub struct PaymentChannelRouteSnapshot {
    pub id: String,
    pub payment_channel_code: String,
    pub payment_gateway_id: String,
    pub provider_payment_type: String,
    pub provider_payment_channel: Option<String>,
    pub route_role: PaymentRouteRole,
    pub settlement_days: i64,
    pub fee_flat: Option<i64>,
    pub fee_percent: Option<f64>,
    pub fee_vat_inclusive: bool,
    pub policy_tag: Option<String>,
    pub captured_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[derive(FromRow)]
struct PaymentChannelRouteSnapshotRow {
    id: String,
    payment_channel_code: String,
    payment_gateway_id: String,
    provider_payment_type: String,
    provider_payment_channel: Option<String>,
    route_role: String,
    settlement_days: i64,
    fee_flat: Option<i64>,
    #[db(rename = "fee_percent")]
    fee_percent: Option<laravel::numeric::Decimal>,
    fee_vat_inclusive: bool,
    policy_tag: Option<String>,
    captured_at: Option<Timestamp>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl From<PaymentChannelRouteSnapshotRow> for PaymentChannelRouteSnapshot {
    fn from(row: PaymentChannelRouteSnapshotRow) -> Self {
        Self {
            id: row.id,
            payment_channel_code: row.payment_channel_code,
            payment_gateway_id: row.payment_gateway_id,
            provider_payment_type: row.provider_payment_type,
            provider_payment_channel: row.provider_payment_channel,
            route_role: PaymentRouteRole::parse(&row.route_role).unwrap_or(PaymentRouteRole::Primary),
            settlement_days: row.settlement_days,
            fee_flat: row.fee_flat,
            fee_percent: row.fee_percent.and_then(|value| value.to_f64()),
            fee_vat_inclusive: row.fee_vat_inclusive,
            policy_tag: row.policy_tag,
            captured_at: row.captured_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// `Invoice`: the payable document, with its frozen amount split.
#[derive(Debug, Clone, PartialEq)]
pub struct Invoice {
    pub id: String,
    pub invoiceable_id: String,
    pub invoiceable_type: String,
    pub payment_gateway_id: Option<String>,
    pub invoice_number: String,
    pub external_transaction_id: Option<String>,
    pub payment_method: String,
    pub payment_channel_code: Option<String>,
    pub payment_channel_route_id: Option<String>,
    pub payment_channel_route_snapshot_id: Option<String>,
    pub subtotal: f64,
    pub payment_channel_fee: f64,
    pub customer_gross_total: f64,
    pub currency: String,
    pub status: String,
    pub paid_at: Option<Timestamp>,
    pub expired_at: Option<Timestamp>,
    pub withdrawable_at: Option<Timestamp>,
    pub disbursement_status: DisbursementStatus,
    pub disbursement_processing_at: Option<Timestamp>,
    pub disbursed_at: Option<Timestamp>,
    pub disbursement_reference: Option<String>,
    pub funds_last_reconciled_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl Invoice {
    /// `isPaid()`.
    pub fn is_paid(&self) -> bool {
        self.status == "paid"
    }

    /// `isFundsWithdrawable()`.
    pub fn is_funds_withdrawable(&self) -> bool {
        self.withdrawable_at.is_some()
    }

    /// `isDisbursementCompleted()`.
    pub fn is_disbursement_completed(&self) -> bool {
        self.disbursement_status == DisbursementStatus::Completed
    }

    /// `isForSubscription()`.
    pub fn is_for_subscription(&self) -> bool {
        matches!(self.invoiceable_type.as_str(), "subscription" | "App\\Domain\\PaymentGateway\\Models\\Subscription")
    }

    /// `isForServicePurchase()`.
    pub fn is_for_service_purchase(&self) -> bool {
        matches!(
            self.invoiceable_type.as_str(),
            "service_purchase" | "App\\Domain\\Service\\Models\\ServicePurchase"
        )
    }
}

#[derive(FromRow)]
pub struct InvoiceRow {
    pub(crate) id: String,
    pub(crate) invoiceable_id: String,
    pub(crate) invoiceable_type: String,
    pub(crate) payment_gateway_id: Option<String>,
    pub(crate) invoice_number: String,
    pub(crate) external_transaction_id: Option<String>,
    pub(crate) payment_method: String,
    pub(crate) payment_channel_code: Option<String>,
    pub(crate) payment_channel_route_id: Option<String>,
    pub(crate) payment_channel_route_snapshot_id: Option<String>,
    #[db(rename = "subtotal")]
    pub(crate) subtotal: laravel::numeric::Decimal,
    #[db(rename = "payment_channel_fee")]
    pub(crate) payment_channel_fee: laravel::numeric::Decimal,
    #[db(rename = "customer_gross_total")]
    pub(crate) customer_gross_total: laravel::numeric::Decimal,
    pub(crate) currency: String,
    pub(crate) status: String,
    pub(crate) paid_at: Option<Timestamp>,
    pub(crate) expired_at: Option<Timestamp>,
    pub(crate) withdrawable_at: Option<Timestamp>,
    pub(crate) disbursement_status: String,
    pub(crate) disbursement_processing_at: Option<Timestamp>,
    pub(crate) disbursed_at: Option<Timestamp>,
    pub(crate) disbursement_reference: Option<String>,
    pub(crate) funds_last_reconciled_at: Option<Timestamp>,
    pub(crate) created_at: Option<Timestamp>,
    pub(crate) updated_at: Option<Timestamp>,
}

impl From<InvoiceRow> for Invoice {
    fn from(row: InvoiceRow) -> Self {
        Self {
            id: row.id,
            invoiceable_id: row.invoiceable_id,
            invoiceable_type: row.invoiceable_type,
            payment_gateway_id: row.payment_gateway_id,
            invoice_number: row.invoice_number,
            external_transaction_id: row.external_transaction_id,
            payment_method: row.payment_method,
            payment_channel_code: row.payment_channel_code,
            payment_channel_route_id: row.payment_channel_route_id,
            payment_channel_route_snapshot_id: row.payment_channel_route_snapshot_id,
            subtotal: row.subtotal.to_f64().unwrap_or(0.0),
            payment_channel_fee: row.payment_channel_fee.to_f64().unwrap_or(0.0),
            customer_gross_total: row.customer_gross_total.to_f64().unwrap_or(0.0),
            currency: row.currency,
            status: row.status,
            paid_at: row.paid_at,
            expired_at: row.expired_at,
            withdrawable_at: row.withdrawable_at,
            disbursement_status: DisbursementStatus::parse(&row.disbursement_status)
                .unwrap_or(DisbursementStatus::None),
            disbursement_processing_at: row.disbursement_processing_at,
            disbursed_at: row.disbursed_at,
            disbursement_reference: row.disbursement_reference,
            funds_last_reconciled_at: row.funds_last_reconciled_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// `Subscription`: a gateway's own recurring-agreement mirror.
#[derive(Debug, Clone, PartialEq)]
pub struct Subscription {
    pub id: String,
    pub subscription_number: String,
    pub subscriber_name: String,
    pub subscriber_email: String,
    pub subscriber_phone: Option<String>,
    pub plan_name: String,
    pub plan_description: Option<String>,
    pub billing_cycle: BillingCycle,
    pub amount: f64,
    pub currency: String,
    pub status: SubscriptionStatus,
    pub trial_ends_at: Option<Timestamp>,
    pub started_at: Option<Timestamp>,
    pub expires_at: Option<Timestamp>,
    pub auto_renew: bool,
    pub cancelled_at: Option<Timestamp>,
    pub cancellation_reason: Option<String>,
    pub metadata: Option<Value>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl Subscription {
    /// `isActive()`.
    pub fn is_active(&self) -> bool {
        self.status == SubscriptionStatus::Active
    }

    /// `isExpired()`.
    pub fn is_expired(&self) -> bool {
        if self.status == SubscriptionStatus::Expired {
            return true;
        }

        self.expires_at.is_some_and(|expires| {
            core_platform::support::unix_seconds(expires) <= core_platform::support::unix_seconds(instant())
        })
    }

    /// `daysUntilExpiry()`: `null` with no expiry, `0` once past.
    pub fn days_until_expiry(&self) -> Option<i64> {
        let expires_at = self.expires_at?;
        let now = instant();
        let seconds = core_platform::support::unix_seconds(expires_at) - core_platform::support::unix_seconds(now);

        if seconds <= 0 {
            return Some(0);
        }

        Some(seconds / 86_400)
    }
}

#[derive(FromRow)]
pub struct SubscriptionRow {
    pub id: String,
    pub subscription_number: String,
    pub subscriber_name: String,
    pub subscriber_email: String,
    pub subscriber_phone: Option<String>,
    pub plan_name: String,
    pub plan_description: Option<String>,
    pub billing_cycle: String,
    #[db(rename = "amount")]
    pub amount: laravel::numeric::Decimal,
    pub currency: String,
    pub status: String,
    pub trial_ends_at: Option<Timestamp>,
    pub started_at: Option<Timestamp>,
    pub expires_at: Option<Timestamp>,
    pub auto_renew: bool,
    pub cancelled_at: Option<Timestamp>,
    pub cancellation_reason: Option<String>,
    pub metadata: Option<Value>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl From<SubscriptionRow> for Subscription {
    fn from(row: SubscriptionRow) -> Self {
        Self {
            id: row.id,
            subscription_number: row.subscription_number,
            subscriber_name: row.subscriber_name,
            subscriber_email: row.subscriber_email,
            subscriber_phone: row.subscriber_phone,
            plan_name: row.plan_name,
            plan_description: row.plan_description,
            billing_cycle: BillingCycle::parse(&row.billing_cycle).unwrap_or(BillingCycle::Monthly),
            amount: row.amount.to_f64().unwrap_or(0.0),
            currency: row.currency,
            status: SubscriptionStatus::parse(&row.status).unwrap_or(SubscriptionStatus::Trial),
            trial_ends_at: row.trial_ends_at,
            started_at: row.started_at,
            expires_at: row.expires_at,
            auto_renew: row.auto_renew,
            cancelled_at: row.cancelled_at,
            cancellation_reason: row.cancellation_reason,
            metadata: row.metadata,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

mod queries {
    use super::*;

    /// `PaymentGateway::query()->pluck('id', 'name')`: the mapping the materializer resolves
    /// routes through.
    pub async fn gateway_ids_by_name() -> laravel::Result<std::collections::BTreeMap<String, String>> {
        #[derive(FromRow)]
        struct Named {
            name: String,
            id: String,
        }

        let rows: Vec<Named> = db::table("payment_gateways")
            .select(["name", "id"])
            .get()
            .await?;

        Ok(rows.into_iter().map(|row| (row.name, row.id)).collect())
    }

    /// `PaymentGateway::query()->orderBy('priority')->orderBy('display_name')->get()`.
    pub async fn gateways() -> laravel::Result<Vec<PaymentGateway>> {
        let rows: Vec<PaymentGatewayRow> = db::table("payment_gateways")
            .order_by("priority")
            .order_by("display_name")
            .get()
            .await?;

        Ok(rows.into_iter().map(PaymentGateway::from).collect())
    }

    /// `PaymentGateway::query()->find($id)`.
    pub async fn gateway(id: &str) -> laravel::Result<Option<PaymentGateway>> {
        let row: Option<PaymentGatewayRow> = db::table("payment_gateways")
            .filter(db::col("id").eq(id))
            .first()
            .await?;

        Ok(row.map(PaymentGateway::from))
    }

    /// `PaymentGateway::query()->whereIn('id', $ids)->get()`.
    pub async fn gateways_by_id(ids: &[String]) -> laravel::Result<Vec<PaymentGateway>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let rows: Vec<PaymentGatewayRow> = db::table("payment_gateways")
            .select(["id", "name", "display_name", "is_active", "priority", "created_at", "updated_at"])
            .filter(db::col("id").is_in(ids.to_vec()))
            .get()
            .await?;

        Ok(rows.into_iter().map(PaymentGateway::from).collect())
    }

    /// `PaymentGateway::defaultForInvoice()`: the active gateway by priority then name.
    pub async fn default_gateway() -> laravel::Result<Option<PaymentGateway>> {
        let row: Option<PaymentGatewayRow> = db::table("payment_gateways")
            .filter(db::col("is_active").eq(true))
            .order_by("priority")
            .order_by("display_name")
            .first()
            .await?;

        Ok(row.map(PaymentGateway::from))
    }

    /// `PaymentChannel::query()->firstOrNew(['code' => $code])`, filled — a dry run keeps the
    /// row in memory only.
    pub async fn channel_by_code(code: &str) -> laravel::Result<Option<PaymentChannel>> {
        let row: Option<PaymentChannelRow> = db::table("payment_channels")
            .filter(db::col("code").eq(code))
            .first()
            .await?;

        Ok(row.map(PaymentChannel::from))
    }

    /// `PaymentChannel::query()->orderBy('sort_order')->get()`.
    pub async fn channels() -> laravel::Result<Vec<PaymentChannel>> {
        let rows: Vec<PaymentChannelRow> = db::table("payment_channels")
            .order_by("sort_order")
            .get()
            .await?;

        Ok(rows.into_iter().map(PaymentChannel::from).collect())
    }

    /// `PaymentChannel::query()->find($id)->code`.
    pub async fn channel_code_of(channel_id: &str) -> laravel::Result<Option<String>> {
        db::table("payment_channels")
            .filter(db::col("id").eq(channel_id))
            .value("code")
            .await
    }

    /// `$channel->routes()->get()`.
    pub async fn routes_for_channel(channel_id: &str) -> laravel::Result<Vec<PaymentChannelRoute>> {
        let rows: Vec<PaymentChannelRouteRow> = db::table("payment_channel_routes")
            .filter(db::col("payment_channel_id").eq(channel_id))
            .order_by("priority")
            .get()
            .await?;

        Ok(rows.into_iter().map(PaymentChannelRoute::from).collect())
    }

    /// `PaymentChannelRoute::query()->find($id)`.
    pub async fn route(id: &str) -> laravel::Result<Option<PaymentChannelRoute>> {
        let row: Option<PaymentChannelRouteRow> = db::table("payment_channel_routes")
            .filter(db::col("id").eq(id))
            .first()
            .await?;

        Ok(row.map(PaymentChannelRoute::from))
    }

    /// `$row->paymentChannel?->code`: the code a realtime ping names.
    pub async fn channel_code(channel_id: &str) -> laravel::Result<Option<String>> {
        db::table("payment_channels")
            .filter(db::col("id").eq(channel_id))
            .value("code")
            .await
    }

    /// `$channel->is_active = …; $channel->save()`.
    pub async fn set_channel_active(channel_id: &str, is_active: bool) -> laravel::Result<()> {
        db::table("payment_channels")
            .filter(db::col("id").eq(channel_id))
            .update(db::values! { is_active: is_active, updated_at: instant() })
            .await
            .map(|_| ())
    }

    /// `$route->is_active = …; $route->priority = …; $route->save()` — one write, two columns.
    pub async fn update_route_switches(route_id: &str, is_active: bool, priority: i64) -> laravel::Result<()> {
        db::table("payment_channel_routes")
            .filter(db::col("id").eq(route_id))
            .update(db::values! { is_active: is_active, priority: priority, updated_at: instant() })
            .await
            .map(|_| ())
    }

    /// `PaymentChannelRouteSnapshot::query()->find($id)`.
    pub async fn snapshot(id: &str) -> laravel::Result<Option<PaymentChannelRouteSnapshot>> {
        #[derive(FromRow)]
        struct SnapshotRow {
            id: String,
            payment_channel_code: String,
            payment_gateway_id: String,
            provider_payment_type: String,
            provider_payment_channel: Option<String>,
            route_role: String,
            settlement_days: i64,
            fee_flat: Option<i64>,
            #[db(rename = "fee_percent")]
            fee_percent: Option<laravel::numeric::Decimal>,
            fee_vat_inclusive: bool,
            policy_tag: Option<String>,
            captured_at: Option<Timestamp>,
            created_at: Option<Timestamp>,
            updated_at: Option<Timestamp>,
        }

        let row: Option<SnapshotRow> = db::table("payment_channel_route_snapshots")
            .select([
                "id",
                "payment_channel_code",
                "payment_gateway_id",
                "provider_payment_type",
                "provider_payment_channel",
                "route_role",
                "settlement_days",
                "fee_flat",
                "fee_percent",
                "fee_vat_inclusive",
                "policy_tag",
                "captured_at",
                "created_at",
                "updated_at",
            ])
            .filter(db::col("id").eq(id))
            .first()
            .await?;

        Ok(row.map(|row| PaymentChannelRouteSnapshot {
            id: row.id,
            payment_channel_code: row.payment_channel_code,
            payment_gateway_id: row.payment_gateway_id,
            provider_payment_type: row.provider_payment_type,
            provider_payment_channel: row.provider_payment_channel,
            route_role: PaymentRouteRole::parse(&row.route_role).unwrap_or(PaymentRouteRole::Primary),
            settlement_days: row.settlement_days,
            fee_flat: row.fee_flat,
            fee_percent: row.fee_percent.and_then(|value| value.to_f64()),
            fee_vat_inclusive: row.fee_vat_inclusive,
            policy_tag: row.policy_tag,
            captured_at: row.captured_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }

    /// `Invoice::query()->find($id)`.
    pub async fn invoice(id: &str) -> laravel::Result<Option<Invoice>> {
        let row: Option<InvoiceRow> = db::table("invoices")
            .filter(db::col("id").eq(id))
            .first()
            .await?;

        Ok(row.map(Invoice::from))
    }

    /// `Subscription::query()->find($id)`.
    pub async fn subscription(id: &str) -> laravel::Result<Option<Subscription>> {
        let row: Option<SubscriptionRow> = db::table("subscriptions")
            .filter(db::col("id").eq(id))
            .first()
            .await?;

        Ok(row.map(Subscription::from))
    }

    /// `PaymentChannelRouteSnapshot::fromRoute($route, $channelCode)`.
    pub async fn capture_snapshot(route: &PaymentChannelRoute, channel_code: &str) -> laravel::Result<PaymentChannelRouteSnapshot> {
        let channel_code = if channel_code.is_empty() {
            channel_code_of(route.payment_channel_id.as_str()).await?.unwrap_or_default()
        } else {
            channel_code.to_owned()
        };
        let snapshot = PaymentChannelRouteSnapshot {
            id: crate::currency::exchange_rates::uuid_v7(),
            payment_channel_code: channel_code,
            payment_gateway_id: route.payment_gateway_id.clone(),
            provider_payment_type: route.provider_payment_type.clone(),
            provider_payment_channel: route.provider_payment_channel.clone(),
            route_role: route.route_role,
            settlement_days: route.settlement_days,
            fee_flat: route.fee_flat,
            fee_percent: route.fee_percent,
            fee_vat_inclusive: route.fee_vat_inclusive,
            policy_tag: route.policy_tag.clone(),
            captured_at: Some(instant()),
            created_at: Some(instant()),
            updated_at: Some(instant()),
        };

        db::table("payment_channel_route_snapshots")
            .insert(db::values! {
                id: snapshot.id.as_str(),
                payment_channel_code: snapshot.payment_channel_code.as_str(),
                payment_gateway_id: snapshot.payment_gateway_id.as_str(),
                provider_payment_type: snapshot.provider_payment_type.as_str(),
                provider_payment_channel: snapshot.provider_payment_channel.clone(),
                route_role: snapshot.route_role.as_str(),
                settlement_days: snapshot.settlement_days,
                fee_flat: snapshot.fee_flat,
                fee_percent: snapshot.fee_percent.map(percent_bind),
                fee_vat_inclusive: snapshot.fee_vat_inclusive,
                policy_tag: snapshot.policy_tag.clone(),
                captured_at: snapshot.captured_at,
                created_at: snapshot.created_at,
                updated_at: snapshot.updated_at,
            })
            .await?;

        Ok(snapshot)
    }
}

pub use queries::*;

/// A `decimal(5,3)` bind: the percent column keeps three decimals.
pub fn percent_bind(percent: f64) -> laravel::numeric::Decimal {
    format!("{percent:.3}").parse().unwrap_or_default()
}

/// `updateOrCreate(['code' => …], $attributes)` over `payment_channels`.
pub async fn upsert_channel(
    code: &str,
    display_name: &str,
    kind: PaymentChannelKind,
    routing_type: ChannelRoutingType,
    policy_key: Option<&str>,
    provider_bank_code: Option<&str>,
    cheap_alt_code: Option<&str>,
    sort_order: i64,
) -> laravel::Result<PaymentChannel> {
    let now = instant();
    let existing = channel_by_code(code).await?;

    match existing {
        Some(channel) => {
            db::table("payment_channels")
                .filter(db::col("id").eq(channel.id.as_str()))
                .update(db::values! {
                    display_name: display_name,
                    kind: kind.as_str(),
                    is_active: true,
                    sort_order: sort_order,
                    provider_bank_code: provider_bank_code,
                    cheap_alt_code: cheap_alt_code,
                    routing_type: routing_type.as_str(),
                    policy_key: policy_key,
                    updated_at: now,
                })
                .await?;

            channel_by_code(code)
                .await?
                .ok_or_else(crate::service::ledger::data_not_found)
        }
        None => {
            let id = crate::currency::exchange_rates::uuid_v7();
            db::table("payment_channels")
                .insert(db::values! {
                    id: id.as_str(),
                    code: code,
                    display_name: display_name,
                    kind: kind.as_str(),
                    is_active: true,
                    sort_order: sort_order,
                    provider_bank_code: provider_bank_code,
                    cheap_alt_code: cheap_alt_code,
                    routing_type: routing_type.as_str(),
                    policy_key: policy_key,
                    created_at: now,
                    updated_at: now,
                })
                .await?;

            channel_by_code(code)
                .await?
                .ok_or_else(crate::service::ledger::data_not_found)
        }
    }
}

/// `updateOrCreate(['payment_channel_id' => …, 'payment_gateway_id' => …], $attributes)` over
/// `payment_channel_routes`.
#[allow(clippy::too_many_arguments)]
pub async fn upsert_route(
    channel_id: &str,
    gateway_id: &str,
    provider_payment_type: &str,
    provider_payment_channel: Option<&str>,
    priority: i64,
    route_role: PaymentRouteRole,
    settlement_days: i64,
    fee_flat: Option<i64>,
    fee_percent: Option<f64>,
    fee_vat_inclusive: bool,
    policy_tag: Option<&str>,
) -> laravel::Result<()> {
    let now = instant();
    let existing: Option<String> = db::table("payment_channel_routes")
        .filter(db::col("payment_channel_id").eq(channel_id) & db::col("payment_gateway_id").eq(gateway_id))
        .value("id")
        .await?;

    match existing {
        Some(id) => {
            db::table("payment_channel_routes")
                .filter(db::col("id").eq(id.as_str()))
                .update(db::values! {
                    provider_payment_type: provider_payment_type,
                    provider_payment_channel: provider_payment_channel,
                    priority: priority,
                    route_role: route_role.as_str(),
                    settlement_days: settlement_days,
                    fee_flat: fee_flat,
                    fee_percent: fee_percent.map(percent_bind),
                    fee_vat_inclusive: fee_vat_inclusive,
                    policy_tag: policy_tag,
                    is_policy_managed: true,
                    is_active: true,
                    updated_at: now,
                })
                .await
                .map(|_| ())
        }
        None => {
            db::table("payment_channel_routes")
                .insert(db::values! {
                    id: crate::currency::exchange_rates::uuid_v7(),
                    payment_channel_id: channel_id,
                    payment_gateway_id: gateway_id,
                    provider_payment_type: provider_payment_type,
                    provider_payment_channel: provider_payment_channel,
                    priority: priority,
                    route_role: route_role.as_str(),
                    settlement_days: settlement_days,
                    fee_flat: fee_flat,
                    fee_percent: fee_percent.map(percent_bind),
                    fee_vat_inclusive: fee_vat_inclusive,
                    policy_tag: policy_tag,
                    is_policy_managed: true,
                    is_active: true,
                    created_at: now,
                    updated_at: now,
                })
                .await
                .map(|_| ())
        }
    }
}
