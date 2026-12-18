//! `App\Support\Billing\FulfillmentRegistry::register` entry point plus
//! `Services\ServiceFulfillmentService`: turn a paid purchase into live entitlements, then let
//! the owning product act.
//!
//! The package owns activation and period math; what a target *does* with a fresh entitlement
//! (recompute a quota, credit a balance) is a product decision routed through the
//! [`crate::service::fulfillment::registry`]. No handler registered is a no-op.

use crate::service::enums::PurchaseStatus;
use crate::service::events;
use crate::service::fulfillment::{FulfillmentContext, phase, registry};
use crate::service::ledger;
use crate::service::model::{self, ServicePurchase};

/// `fulfill($purchase)`: skipped when already paid, a retired code is paid without touching the
/// ledger, and a real activation retires the previous paid main for the same target.
pub async fn fulfill(purchase: &ServicePurchase) -> laravel::Result<ServicePurchase> {
    if purchase.status == PurchaseStatus::Paid {
        return Ok(purchase.clone());
    }

    let service = model::find(&purchase.service_id).await?;
    let retired = registry().free_codes();

    if service
        .as_ref()
        .is_some_and(|service| retired.contains(&service.code))
    {
        let paid = ledger::purchase_mark(&purchase.id, PurchaseStatus::Paid, None, None).await?;
        events::purchase_changed(&paid.id, "paid").await;

        return Ok(paid);
    }

    let activation = crate::service::entitlements::activate_from_purchase(purchase).await?;

    let paid = ledger::purchase_mark(
        &purchase.id,
        PurchaseStatus::Paid,
        activation.period_start,
        activation.period_end,
    )
    .await?;
    events::purchase_changed(&paid.id, "paid").await;

    let target = service.as_ref().and_then(|service| service.fulfillment_target.clone());

    if let Some(service) = service.as_ref().filter(|service| service.is_paid_main_plan()) {
        crate::service::entitlements::expire_other_paid_mains(&paid.user_id, &service.id, target.as_deref())
            .await?;
    }

    if let Some(service) = service.as_ref() {
        if let Some(handler) = registry().handler(target.as_deref()) {
            let mut context = FulfillmentContext {
                user_id: paid.user_id.clone(),
                purchase_id: Some(paid.id.clone()),
                entitlement_id: Some(activation.entitlement.id.clone()),
                service_id: Some(service.id.clone()),
                service_code: service.code.clone(),
                fulfillment_target: service.fulfillment_target.clone().unwrap_or_default(),
                entitlement_code: service.entitlement.clone(),
                quantity: activation.entitlement.quantity.max(0),
                storage_bytes: service.storage_bytes,
                period_start: activation.entitlement.starts_at,
                period_end: activation.entitlement.ends_at,
                phase: phase::ACTIVATED.to_owned(),
            };
            context.period_end = activation.entitlement.ends_at;

            handler.on_activated(&context);
            registry().entitlements_mutated(&paid.user_id);
        }
    }

    Ok(paid)
}

/// `fulfillAddonRenewal()`: move every live addon to the shared end, then tell each handler.
#[allow(dead_code)]
pub async fn fulfill_addon_renewal(user_id: &str) -> laravel::Result<Option<core_platform::support::Instant>> {
    let (_extended, period_end) = crate::service::entitlements::extend_all_addons(user_id).await?;

    if let Some(period_end) = period_end {
        let rows = crate::service::entitlements::active_addon_entitlements(user_id, None).await?;

        for row in rows {
            if let Some(handler) = registry().handler(row.fulfillment_target.as_deref()) {
                handler.on_extended(&FulfillmentContext {
                    user_id: user_id.to_owned(),
                    purchase_id: None,
                    entitlement_id: Some(row.entitlement.id.clone()),
                    service_id: Some(row.entitlement.service_id.clone()),
                    service_code: row.service_code.clone(),
                    fulfillment_target: row.fulfillment_target.clone().unwrap_or_default(),
                    entitlement_code: row.row_entitlement_code.clone(),
                    quantity: row.entitlement.quantity.max(0),
                    storage_bytes: row.storage_bytes,
                    period_start: row.entitlement.starts_at,
                    period_end: Some(period_end),
                    phase: phase::EXTENDED.to_owned(),
                });
            }
        }
    }

    registry().entitlements_mutated(user_id);

    Ok(period_end)
}

/// `markCancelled()`: a paid purchase is left alone.
pub async fn mark_cancelled(purchase: &ServicePurchase) -> laravel::Result<ServicePurchase> {
    if matches!(purchase.status, PurchaseStatus::Paid | PurchaseStatus::Cancelled) {
        return Ok(purchase.clone());
    }

    let cancelled = ledger::purchase_mark(&purchase.id, PurchaseStatus::Cancelled, purchase.period_start, purchase.period_end)
        .await?;
    events::purchase_changed(&cancelled.id, "cancelled").await;

    Ok(cancelled)
}

/// `markFailed()`: a paid purchase is left alone.
pub async fn mark_failed(purchase: &ServicePurchase) -> laravel::Result<ServicePurchase> {
    if purchase.status == PurchaseStatus::Paid {
        return Ok(purchase.clone());
    }

    let failed = ledger::purchase_mark(&purchase.id, PurchaseStatus::Failed, purchase.period_start, purchase.period_end)
        .await?;
    events::purchase_changed(&failed.id, "failed").await;

    Ok(failed)
}

/// `ServicePurchaseQuantityService::updateQuantity()` writes the new line on a pending addon
/// purchase whose invoice is still collectable; the fee reset belongs to PaymentGateway.
pub async fn update_quantity(
    purchase: &ServicePurchase,
    quantity: i64,
    unit_list: f64,
    quote: &crate::service::quote::PlanChangeQuote,
    conversion: &crate::currency::exchange_rates::Conversion,
) -> laravel::Result<ServicePurchase> {
    let list_amount = crate::service::quote::round_to(unit_list * quantity as f64, 2);
    let charge_amount = crate::service::quote::round_to(quote.charge_amount * quantity as f64, 2);

    let updated = ledger::purchase_update_quantity(
        &purchase.id,
        quantity,
        list_amount,
        charge_amount,
        conversion.amount,
        conversion.rate,
        conversion.provider.as_str(),
        Some(conversion.fetched_at),
        &conversion.to,
    )
    .await?;

    events::purchase_changed(&updated.id, "quantity_updated").await;

    Ok(updated)
}
