//! `Services\ServiceEntitlementService`: the ledger that turns a paid purchase into a live
//! entitlement, generic across fulfillment targets.
//!
//! Nothing here knows a product: "paid" is "Active/Grace, a Main or Addon plan, storage
//! contributing, and not a code the target retired", and the target is always a parameter.
//!
//! `activateFromPurchase` is the write path (renew stacks from the remaining end, a switch
//! starts at now plus `surplus_days`, an addon unit raises the quantity on the shared
//! anniversary), the probes below are the read path a product handler asks.

use core_platform::support::{instant, unix_seconds};

use crate::service::enums::{EntitlementStatus, PlanKind, PurchaseChangeType};
use crate::service::fulfillment::{BillingClock, registry};
use crate::service::ledger::{self, EntitlementWithService};
use crate::service::model::{self, Service, ServiceEntitlement, ServicePurchase};

/// The page default `setting_config('service.grace_days', 7)` reads.
pub const DEFAULT_GRACE_DAYS: i64 = 7;

/// One activation: the stored row plus the period the purchase records.
#[derive(Debug, Clone)]
pub struct Activation {
    pub entitlement: ServiceEntitlement,
    pub period_start: Option<core_platform::support::Instant>,
    pub period_end: Option<core_platform::support::Instant>,
}

/// `activateFromPurchase()`.
pub async fn activate_from_purchase(purchase: &ServicePurchase) -> laravel::Result<Activation> {
    let Some(service) = model::find(&purchase.service_id).await? else {
        return Err(crate::service::ledger::data_not_found());
    };

    let now = instant();
    let existing = ledger::entitlement_find(&purchase.user_id, &service.id).await?;
    let target = service.fulfillment_target.clone();
    let old_tier = tier_for(&purchase.user_id, target.as_deref()).await?;

    let is_addon = service.is_addon_plan();
    let had_row = existing.is_some();
    let quantity = next_quantity(existing.as_ref(), is_addon, purchase, now);
    let start = existing
        .as_ref()
        .and_then(|row| row.starts_at)
        .or(Some(now));

    let mut entitlement = existing.unwrap_or_else(|| ServiceEntitlement {
        id: crate::currency::exchange_rates::uuid_v7(),
        user_id: purchase.user_id.clone(),
        service_id: service.id.clone(),
        status: EntitlementStatus::Active,
        quantity,
        starts_at: start,
        ends_at: None,
        grace_ends_at: None,
        grace_notified_at: None,
        source_purchase_id: None,
        created_at: Some(now),
        updated_at: Some(now),
    });

    let (period_start, period_end) = if service.billing_interval.is_one_time() {
        (None, None)
    } else if is_addon {
        (Some(now), activate_addon(&mut entitlement, &service, now, had_row, &purchase.user_id).await?)
    } else {
        activate_main(&entitlement, &service, purchase, now).await?
    };

    entitlement.status = EntitlementStatus::Active;
    entitlement.quantity = quantity;
    entitlement.starts_at = start;
    entitlement.ends_at = period_end;
    entitlement.grace_ends_at = None;
    entitlement.grace_notified_at = None;
    entitlement.source_purchase_id = Some(purchase.id.clone());

    let stored = if had_row {
        ledger::entitlement_save(&entitlement).await?
    } else {
        ledger::entitlement_create(&entitlement).await?
    };

    registry().entitlements_mutated(&purchase.user_id);
    sync_tier(&purchase.user_id, target.as_deref(), old_tier.as_deref()).await?;

    Ok(Activation {
        entitlement: stored,
        period_start,
        period_end,
    })
}

/// The addon branch: a contributing row keeps its anniversary and only stacks the quantity;
/// a fresh buy aligns to the earliest live addon end, else bills one period from now.
async fn activate_addon(
    entitlement: &mut ServiceEntitlement,
    service: &Service,
    now: core_platform::support::Instant,
    had_row: bool,
    user_id: &str,
) -> laravel::Result<Option<core_platform::support::Instant>> {
    let contributes = had_row
        && matches!(entitlement.status, EntitlementStatus::Active | EntitlementStatus::Grace)
        && entitlement.ends_at.is_some_and(|ends| unix_seconds(ends) > unix_seconds(now));

    let period_end = if contributes {
        entitlement.ends_at.unwrap_or(now)
    } else {
        match ledger::shared_addon_ends_at(user_id).await? {
            Some(shared) if unix_seconds(shared) > unix_seconds(now) => shared,
            _ => BillingClock::add_period(service.fulfillment_target.as_deref(), now, service.billing_interval).await,
        }
    };

    Ok(Some(period_end))
}

/// The main branch: a switch starts now and adds the surplus days; a renew stacks from the
/// remaining end when the same SKU is still live.
async fn activate_main(
    entitlement: &ServiceEntitlement,
    service: &Service,
    purchase: &ServicePurchase,
    now: core_platform::support::Instant,
) -> laravel::Result<(Option<core_platform::support::Instant>, Option<core_platform::support::Instant>)> {
    let surplus_days = purchase.surplus_days.max(0);
    let is_switch = purchase.change_type.is_some_and(PurchaseChangeType::is_main_switch);

    let (period_start, mut period_end) = if is_switch {
        (
            now,
            BillingClock::add_period(service.fulfillment_target.as_deref(), now, service.billing_interval).await,
        )
    } else {
        let live = entitlement.ends_at.is_some_and(|ends| unix_seconds(ends) > unix_seconds(now))
            && matches!(entitlement.status, EntitlementStatus::Active | EntitlementStatus::Grace);
        let base = if live { entitlement.ends_at.unwrap_or(now) } else { now };
        let end = BillingClock::add_period(service.fulfillment_target.as_deref(), base, service.billing_interval).await;

        (base, end)
    };

    if surplus_days > 0 {
        period_end = period_end + std::time::Duration::from_secs(surplus_days as u64 * 86_400);
    }

    Ok((Some(period_start), Some(period_end)))
}

/// `extendAllAddons()`: move every live addon to the shared end plus one month.
pub async fn extend_all_addons(user_id: &str) -> laravel::Result<(usize, Option<core_platform::support::Instant>)> {
    let rows = ledger::entitlements_with_service(user_id, &[EntitlementStatus::Active, EntitlementStatus::Grace])
        .await?;
    let addons: Vec<EntitlementWithService> = rows
        .into_iter()
        .filter(|row| row.plan_kind == Some(PlanKind::Addon))
        .collect();

    if addons.is_empty() {
        return Ok((0, None));
    }

    let now = instant();
    let shared_end = addons
        .iter()
        .filter_map(|row| row.entitlement.ends_at)
        .min_by_key(|ends| unix_seconds(*ends));
    let base = match shared_end {
        Some(end) if unix_seconds(end) > unix_seconds(now) => end,
        _ => now,
    };

    let first_service = model::find(&addons[0].entitlement.service_id).await?;
    let period_end = BillingClock::add_period(
        first_service.as_ref().and_then(|service| service.fulfillment_target.clone()).as_deref(),
        base,
        first_service
            .as_ref()
            .map_or(crate::service::enums::BillingInterval::Monthly, |service| service.billing_interval),
    )
    .await;

    for row in &addons {
        let mut entitlement = row.entitlement.clone();
        entitlement.status = EntitlementStatus::Active;
        entitlement.ends_at = Some(period_end);
        entitlement.grace_ends_at = None;
        entitlement.grace_notified_at = None;
        ledger::entitlement_save(&entitlement).await?;
    }

    registry().entitlements_mutated(user_id);

    Ok((addons.len(), Some(period_end)))
}

/// `enterGrace()`: `grace_ends_at` is the period end plus `service.grace_days`.
pub async fn enter_grace(entitlement: &mut ServiceEntitlement, grace_days: i64) -> laravel::Result<()> {
    let now = instant();
    let ends_at = entitlement.ends_at.unwrap_or(now);
    let days = grace_days.max(1);

    entitlement.status = EntitlementStatus::Grace;
    entitlement.grace_ends_at = Some(ends_at + std::time::Duration::from_secs(days as u64 * 86_400));
    ledger::entitlement_save(entitlement).await?;
    registry().entitlements_mutated(&entitlement.user_id);

    Ok(())
}

/// `markExpired()`.
pub async fn mark_expired(entitlement: &mut ServiceEntitlement) -> laravel::Result<()> {
    entitlement.status = EntitlementStatus::Expired;
    ledger::entitlement_save(entitlement).await?;
    registry().entitlements_mutated(&entitlement.user_id);

    Ok(())
}

/// `activeFor($user, $target)`: the live paid rows, retired codes excluded.
pub async fn active_for(user_id: &str, target: Option<&str>) -> laravel::Result<Vec<EntitlementWithService>> {
    paid_rows(user_id, &[EntitlementStatus::Active], target).await
}

/// `graceFor($user, $target)`.
pub async fn grace_for(user_id: &str, target: Option<&str>) -> laravel::Result<Vec<EntitlementWithService>> {
    paid_rows(user_id, &[EntitlementStatus::Grace], target).await
}

/// `activeAddonEntitlements($user, $target)`: addons of any storage size (slots included).
pub async fn active_addon_entitlements(
    user_id: &str,
    target: Option<&str>,
) -> laravel::Result<Vec<EntitlementWithService>> {
    let rows = ledger::entitlements_with_service(user_id, &[EntitlementStatus::Active, EntitlementStatus::Grace])
        .await?;

    Ok(rows
        .into_iter()
        .filter(|row| row.plan_kind == Some(PlanKind::Addon))
        .filter(|row| target.is_none() || row.fulfillment_target.as_deref() == target)
        .collect())
}

/// `addonSlotQuantity()`: the active/grace quantity sum of the target's slot addons.
pub async fn addon_slot_quantity(
    user_id: &str,
    target: &str,
    entitlement_code: &str,
    code: Option<&str>,
) -> laravel::Result<i64> {
    let rows = active_addon_entitlements(user_id, Some(target)).await?;

    Ok(rows
        .into_iter()
        .filter(|row| {
            row.row_entitlement_code.as_deref() == Some(entitlement_code)
                || code.is_some_and(|code| row.service_code == code)
        })
        .map(|row| row.entitlement.quantity.max(0))
        .sum())
}

/// `hasSlotEntitlement()`: any live entitlement with this name for the target.
pub async fn has_slot_entitlement(user_id: &str, target: &str, entitlement_code: &str) -> laravel::Result<bool> {
    let rows = ledger::entitlements_with_service(user_id, &[EntitlementStatus::Active, EntitlementStatus::Grace])
        .await?;

    Ok(rows.into_iter().any(|row| {
        row.fulfillment_target.as_deref() == Some(target) && row.row_entitlement_code.as_deref() == Some(entitlement_code)
    }))
}

/// `hasActivePaidFor()`.
pub async fn has_active_paid_for(user_id: &str, target: Option<&str>) -> laravel::Result<bool> {
    Ok(!active_for(user_id, target).await?.is_empty())
}

/// `hasGraceFor()`.
pub async fn has_grace_for(user_id: &str, target: Option<&str>) -> laravel::Result<bool> {
    Ok(!grace_for(user_id, target).await?.is_empty())
}

/// `tierFor()`: `grace` wins over `paid`, `free` when neither.
pub async fn tier_for(user_id: &str, target: Option<&str>) -> laravel::Result<Option<String>> {
    if has_grace_for(user_id, target).await? {
        return Ok(Some("grace".to_owned()));
    }

    if has_active_paid_for(user_id, target).await? {
        return Ok(Some("paid".to_owned()));
    }

    Ok(Some("free".to_owned()))
}

/// `expireOtherPaidMains()`: every other live paid main for the target goes `expired`.
pub async fn expire_other_paid_mains(user_id: &str, keep_service_id: &str, target: Option<&str>) -> laravel::Result<u64> {
    ledger::expire_other_paid_mains(user_id, keep_service_id, target).await
}

/// `forgetStorageState()`: the product memos dropped after an out-of-pipeline mutation.
pub fn forget_storage_state(user_id: &str) {
    registry().entitlements_mutated(user_id);
}

/// `firstOrNew([user_id, service_id])` for the purchase's own row.
#[allow(dead_code)]
pub async fn entitlement_for(user_id: &str, service_id: &str) -> laravel::Result<Option<ServiceEntitlement>> {
    ledger::entitlement_find(user_id, service_id).await
}

async fn paid_rows(
    user_id: &str,
    statuses: &[EntitlementStatus],
    target: Option<&str>,
) -> laravel::Result<Vec<EntitlementWithService>> {
    let retired = registry().free_codes();
    let rows = ledger::entitlements_with_service(user_id, statuses).await?;

    Ok(rows
        .into_iter()
        .filter(|row| row.storage_bytes > 0)
        .filter(|row| target.is_none() || row.fulfillment_target.as_deref() == target)
        .filter(|row| !retired.contains(&row.service_code))
        .collect())
}

fn next_quantity(
    existing: Option<&ServiceEntitlement>,
    is_addon: bool,
    purchase: &ServicePurchase,
    now: core_platform::support::Instant,
) -> i64 {
    if !is_addon {
        return 1;
    }

    let purchased = purchase.quantity.max(1);

    let Some(existing) = existing else {
        return purchased;
    };

    let contributes = matches!(existing.status, EntitlementStatus::Active | EntitlementStatus::Grace)
        && existing.ends_at.is_some_and(|ends| unix_seconds(ends) > unix_seconds(now));

    if contributes {
        existing.quantity.max(1) + purchased
    } else {
        purchased
    }
}

async fn sync_tier(
    user_id: &str,
    target: Option<&str>,
    old_tier: Option<&str>,
) -> laravel::Result<()> {
    let Some(target) = target else {
        return Ok(());
    };

    let new_tier = tier_for(user_id, Some(target)).await?.unwrap_or_else(|| "free".to_owned());
    registry().tier_changed(Some(target), user_id, old_tier, &new_tier);

    Ok(())
}
