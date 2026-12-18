//! `Services\ServiceCheckoutService`: quote a purchase, then either fulfil a zero-charge line
//! immediately or hand it to PaymentGateway for an invoice.
//!
//! The guards run in PHP's order: quantity bounds, main-plan quantity, availability, the
//! retired-code list, the product's coupon, the addon stack, the currency, and the price.

use core_platform::support::instant;

use crate::currency::exchange_rates::{self, Conversion, ExchangeRateSettings, SETTLEMENT_CURRENCY};
use crate::service::enums::PurchaseStatus;
use crate::service::ledger;
use crate::service::model::{self, Service, ServicePurchase};
use crate::service::quote::{self, round_to};
use crate::service::fulfillment::{registry, FulfillmentContext};

/// `setting_config('service.purchase.max_quantity', 99)`'s default.
pub const DEFAULT_MAX_QUANTITY: i64 = 99;

/// What a checkout answers: the stored purchase and the quote it was built from.
#[derive(Debug, Clone)]
pub struct Checkout {
    pub purchase: ServicePurchase,
    pub quote: quote::PlanChangeQuote,
}

/// `checkout($service, $user, $currency, $quantity)`.
pub async fn checkout(
    service: &Service,
    user_id: &str,
    currency: &str,
    quantity: i64,
    max_quantity: i64,
) -> laravel::Result<Checkout> {
    let currency = currency.trim().to_uppercase();
    let max_quantity = max_quantity.max(1);

    if quantity < 1 || quantity > max_quantity {
        return Err(service_error(&format!("api/services.quantity_out_of_range|{max_quantity}"), 422));
    }

    if !service.is_addon_plan() && quantity != 1 {
        return Err(service_error("api/services.quantity_main_plan_fixed", 422));
    }

    if !service.is_active() {
        return Err(service_error("api/services.not_available", 422));
    }

    if registry().free_codes().contains(&service.code) {
        return Err(service_error("api/services.not_available", 422));
    }

    if let Some(handler) = registry().handler(service.fulfillment_target.as_deref()) {
        handler.guard_checkout(&FulfillmentContext {
            user_id: user_id.to_owned(),
            purchase_id: None,
            entitlement_id: None,
            service_id: Some(service.id.clone()),
            service_code: service.code.clone(),
            fulfillment_target: service.fulfillment_target.clone().unwrap_or_default(),
            entitlement_code: service.entitlement.clone(),
            quantity,
            storage_bytes: service.storage_bytes,
            period_start: None,
            period_end: None,
            phase: crate::service::fulfillment::phase::ACTIVATED.to_owned(),
        })?;
    }

    if service.is_addon_plan() {
        assert_can_buy_addon_unit(user_id).await?;
    }

    if !crate::currency::model::exists_active(&currency).await? {
        return Err(service_error(&format!("api/services.currency_not_supported|{currency}"), 422));
    }

    // PHP reads the price through the loaded relation and throws `price_not_found` when the
    // service has none, so an unpriced service (a free plan) never reaches a $0 checkout.
    let Some(price) = model::price_for(&service.id, &currency).await? else {
        return Err(service_error(&format!("api/services.price_not_found|{currency}"), 422));
    };

    let unit_list = price.amount;
    let plan_quote = quote::quote(service, user_id, unit_list).await?;
    let unit_charge = plan_quote.charge_amount;
    let is_addon = service.is_addon_plan();

    let list_amount = if is_addon {
        round_to(unit_list * quantity as f64, 2)
    } else {
        unit_list
    };
    let charge_amount = if is_addon {
        round_to(unit_charge * quantity as f64, 2)
    } else {
        unit_charge
    };
    let credit_amount = if is_addon && quantity > 1 { 0.0 } else { plan_quote.credit_amount };
    let surplus_days = if is_addon && quantity > 1 { 0 } else { plan_quote.surplus_days };

    let conversion = conversion_for(charge_amount, &currency, &plan_quote).await?;

    let purchase = ServicePurchase {
        id: crate::currency::exchange_rates::uuid_v7(),
        user_id: user_id.to_owned(),
        service_id: service.id.clone(),
        quantity,
        display_currency: currency,
        display_amount: charge_amount,
        list_amount: Some(list_amount),
        credit_amount,
        charge_amount: Some(charge_amount),
        surplus_days,
        previous_entitlement_id: plan_quote.previous_entitlement_id.clone(),
        settlement_currency: conversion.to.clone(),
        settlement_amount: conversion.amount,
        fx_rate: Some(conversion.rate),
        fx_provider: Some(conversion.provider.clone()),
        fx_fetched_at: Some(conversion.fetched_at),
        fx_rate_snapshot_id: conversion.snapshot_id.clone(),
        status: PurchaseStatus::Pending,
        change_type: Some(plan_quote.change_type),
        period_start: None,
        period_end: None,
        created_at: Some(instant()),
        updated_at: Some(instant()),
    };

    let stored = ledger::purchase_create(&purchase).await?;

    let stored = if plan_quote.is_zero_charge() {
        // No Midtrans for $0 — fulfil immediately.
        crate::service::fulfillment_service::fulfill(&stored).await?
    } else {
        crate::service::invoices::create_pending_invoice_for_service_purchase(&stored, None).await?;
        stored
    };

    Ok(Checkout {
        purchase: stored,
        quote: plan_quote,
    })
}

/// `getPurchase($id)`: the purchase with every relation the resource reads.
pub async fn get_purchase(id: &str) -> laravel::Result<ServicePurchase> {
    ledger::purchase_find_or_fail(id).await
}

/// `assertAddonUnitPurchaseAllowed()`.
pub async fn assert_addon_unit_purchase_allowed(user_id: &str) -> laravel::Result<()> {
    assert_can_buy_addon_unit(user_id).await
}

/// A pending stack renewal or a due anniversary blocks another unit.
async fn assert_can_buy_addon_unit(user_id: &str) -> laravel::Result<()> {
    if ledger::pending_addon_renewal(user_id).await? {
        return Err(service_error("api/services.addon_renewal_pending", 422));
    }

    if ledger::has_due_addon_anniversary(user_id).await? {
        return Err(service_error("api/services/addon_renewal_due", 422));
    }

    Ok(())
}

/// A zero-charge quote records a `zero_charge` conversion: no provider, no snapshot.
async fn conversion_for(charge_amount: f64, currency: &str, plan_quote: &quote::PlanChangeQuote) -> laravel::Result<Conversion> {
    if plan_quote.is_zero_charge() {
        return Ok(Conversion {
            rate: 1.0,
            provider: "zero_charge".to_owned(),
            fetched_at: instant(),
            amount: 0.0,
            from: currency.to_owned(),
            to: SETTLEMENT_CURRENCY.to_owned(),
            snapshot_id: None,
        });
    }

    exchange_rates::convert(&ExchangeRateSettings::default(), charge_amount, currency, None).await
}

/// `new ServiceException(__($key, $params), $status)`.
fn service_error(key: &str, status: u16) -> laravel::Error {
    let (key, parameter) = match key.split_once('|') {
        Some((key, parameter)) => (key, Some(parameter)),
        None => (key, None),
    };

    let message = match parameter {
        Some(parameter) if key.ends_with("quantity_out_of_range") => {
            core_platform::localization::get_with(
                core_platform::localization::FALLBACK,
                key,
                &[(":max", parameter.to_owned())],
            )
        }
        Some(parameter) => core_platform::localization::get_with(
            core_platform::localization::FALLBACK,
            key,
            &[(":currency", parameter.to_owned())],
        ),
        None => core_platform::localization::get(core_platform::localization::FALLBACK, key),
    };

    core_platform::support::envelope::error_of(message, status, None)
}
