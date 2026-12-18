//! `PaymentRealtime` and the six broadcast events the billing package fires.
//!
//! Every event is `ShouldBroadcastNow`, so the framework sends before the request answers.
//! `PaymentRealtime` gates all of them on `BroadcastConnection::isConfigured()` and swallows a
//! push failure: a broken websocket must never break a payment.

use laravel::broadcast::{Broadcast, Channel};
use laravel::config::broadcasting::Broadcasting;
use laravel::event::Event;
use serde_json::json;

/// `InvoiceStatusChanged`: the checkout page's live status, on `payments.invoice.{id}`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct InvoiceStatusChanged {
    pub invoice_id: String,
    pub status: String,
    pub previous_status: String,
    pub paid_at: Option<String>,
    pub expired_at: Option<String>,
    pub invoiceable_type: Option<String>,
    pub invoiceable_id: Option<String>,
    pub invoiceable_status: Option<String>,
}

impl Broadcast for InvoiceStatusChanged {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private(format!("payments.invoice.{}", self.invoice_id))?])
    }

    fn broadcast_as(&self) -> &str {
        "invoice.status.changed"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(json!({
            "invoice_id": self.invoice_id,
            "status": self.status,
            "previous_status": self.previous_status,
            "paid_at": self.paid_at,
            "expired_at": self.expired_at,
            "invoiceable_type": self.invoiceable_type,
            "invoiceable_id": self.invoiceable_id,
            "invoiceable_status": self.invoiceable_status,
        }))
    }
}

/// `InvoiceListChanged`: the admin list's count-only refetch ping.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct InvoiceListChanged {
    pub action: String,
}

impl Broadcast for InvoiceListChanged {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private("payments.admin")?])
    }

    fn broadcast_as(&self) -> &str {
        "invoice.list.changed"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(json!({ "action": self.action }))
    }
}

/// `PaymentRoutingCatalogChanged`: channels and fees moved, so checkout refetches.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct PaymentRoutingCatalogChanged {
    pub revision: i64,
    pub reason: String,
    pub channel_code: Option<String>,
}

impl Broadcast for PaymentRoutingCatalogChanged {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private("payments.routing")?])
    }

    fn broadcast_as(&self) -> &str {
        "routing.catalog.changed"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(json!({
            "revision": self.revision,
            "reason": self.reason,
            "channel_code": self.channel_code,
        }))
    }
}

/// `PaymentGatewayChanged`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct PaymentGatewayChanged {
    pub action: String,
    pub gateway_id: Option<String>,
}

impl Broadcast for PaymentGatewayChanged {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private("payments.admin")?])
    }

    fn broadcast_as(&self) -> &str {
        "payments.gateway.changed"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(json!({ "action": self.action, "gateway_id": self.gateway_id }))
    }
}

/// `PaymentChannelChanged`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct PaymentChannelChanged {
    pub action: String,
    pub channel_code: Option<String>,
}

impl Broadcast for PaymentChannelChanged {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private("payments.admin")?])
    }

    fn broadcast_as(&self) -> &str {
        "payments.channel.changed"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(json!({ "action": self.action, "channel_code": self.channel_code }))
    }
}

/// `SubscriptionChanged`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct SubscriptionChanged {
    pub action: String,
    pub subscription_id: Option<String>,
}

impl Broadcast for SubscriptionChanged {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private("payments.admin")?])
    }

    fn broadcast_as(&self) -> &str {
        "payments.subscription.changed"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(json!({ "action": self.action, "subscription_id": self.subscription_id }))
    }
}

/// `PaymentRealtime::enabled()`.
pub fn enabled() -> bool {
    core_platform::broadcasting::connection::is_configured(&Broadcasting::default())
}

/// `invoiceStatusChanged($invoice, $previousStatus)`: no-op when unchanged or unconfigured.
pub async fn invoice_status_changed(
    invoice_id: &str,
    status: &str,
    previous_status: &str,
    paid_at: Option<String>,
    expired_at: Option<String>,
    invoiceable_type: Option<String>,
    invoiceable_id: Option<String>,
    invoiceable_status: Option<String>,
) {
    if previous_status == status || !enabled() {
        return;
    }

    InvoiceStatusChanged {
        invoice_id: invoice_id.to_owned(),
        status: status.to_owned(),
        previous_status: previous_status.to_owned(),
        paid_at,
        expired_at,
        invoiceable_type,
        invoiceable_id,
        invoiceable_status,
    }
    .dispatch()
    .await
    .ok();

    invoice_list_changed(status).await;
}

/// `invoiceListChanged($action)`.
pub async fn invoice_list_changed(action: &str) {
    if !enabled() {
        return;
    }

    InvoiceListChanged {
        action: action.to_owned(),
    }
    .dispatch()
    .await
    .ok();
}

/// `routingCatalogChanged($reason, $channelCode)`: `revision` is PHP's `time()`.
pub async fn routing_catalog_changed(reason: &str, channel_code: Option<&str>) {
    if !enabled() {
        return;
    }

    PaymentRoutingCatalogChanged {
        revision: core_platform::support::unix_seconds(core_platform::support::instant()),
        reason: reason.to_owned(),
        channel_code: channel_code.map(str::to_owned),
    }
    .dispatch()
    .await
    .ok();
}

/// `gatewayChanged($action, $gatewayId)`.
pub async fn gateway_changed(action: &str, gateway_id: Option<&str>) {
    if !enabled() {
        return;
    }

    PaymentGatewayChanged {
        action: action.to_owned(),
        gateway_id: gateway_id.map(str::to_owned),
    }
    .dispatch()
    .await
    .ok();
}

/// `channelChanged($action, $channelCode)`.
pub async fn channel_changed(action: &str, channel_code: Option<&str>) {
    if !enabled() {
        return;
    }

    PaymentChannelChanged {
        action: action.to_owned(),
        channel_code: channel_code.map(str::to_owned),
    }
    .dispatch()
    .await
    .ok();
}

/// `subscriptionChanged($action, $subscriptionId)`.
pub async fn subscription_changed(action: &str, subscription_id: Option<&str>) {
    if !enabled() {
        return;
    }

    SubscriptionChanged {
        action: action.to_owned(),
        subscription_id: subscription_id.map(str::to_owned),
    }
    .dispatch()
    .await
    .ok();
}
