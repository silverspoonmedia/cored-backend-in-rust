//! The write and read helpers behind `service_purchases` and `service_entitlements`.
//!
//! The two ledgers read with the service relation joined where a probe needs the catalog row
//! (plan kind, storage bytes, fulfillment target), and write whole records so a caller never
//! reaches a table directly.

use laravel::db;
use laravel::time::Timestamp;

use core_platform::support::instant;

use crate::service::enums::{EntitlementStatus, PlanKind, PurchaseStatus};
use crate::service::model::{ServiceEntitlement, ServicePurchase};

/// `ServicePurchase::query()->findOrFail($id)`.
pub async fn purchase_find(id: &str) -> laravel::Result<Option<ServicePurchase>> {
    let row: Option<PurchaseRow> = db::table("service_purchases")
        .filter(db::col("id").eq(id))
        .first()
        .await?;

    Ok(row.map(super::model::purchase_from_row))
}

/// `ServicePurchase::query()->with([...])->findOrFail($id)`; the relations are resolved by the
/// caller, so this is the bare record plus its `404`.
pub async fn purchase_find_or_fail(id: &str) -> laravel::Result<ServicePurchase> {
    match purchase_find(id).await? {
        Some(purchase) => Ok(purchase),
        None => Err(data_not_found()),
    }
}

/// The latest `paid` purchase for a (user, service) pair, the value the credit base reads.
#[derive(Debug, Clone, PartialEq)]
pub struct PurchaseValue {
    pub list_amount: Option<f64>,
    pub display_amount: f64,
}

/// `ServicePurchase::query()->whereKey($id)->where('status', 'paid')->first([...])`.
pub async fn paid_value_by_id(id: &str) -> laravel::Result<Option<PurchaseValue>> {
    let row: Option<ValueRow> = db::table("service_purchases")
        .select(["list_amount", "display_amount"])
        .filter(db::col("id").eq(id) & db::col("status").eq(PurchaseStatus::Paid.as_str()))
        .first()
        .await?;

    Ok(row.map(PurchaseValue::from))
}

/// `ServicePurchase::query()->where(user, service, paid)->orderByDesc('created_at')->first([...])`.
pub async fn latest_paid_value(user_id: &str, service_id: &str) -> laravel::Result<Option<PurchaseValue>> {
    let row: Option<ValueRow> = db::table("service_purchases")
        .select(["list_amount", "display_amount"])
        .filter(
            db::col("user_id").eq(user_id)
                & db::col("service_id").eq(service_id)
                & db::col("status").eq(PurchaseStatus::Paid.as_str()),
        )
        .latest("created_at")
        .first()
        .await?;

    Ok(row.map(PurchaseValue::from))
}

/// Insert a purchase row, returning the stored record.
pub async fn purchase_create(purchase: &ServicePurchase) -> laravel::Result<ServicePurchase> {
    let now = instant();

    db::table("service_purchases")
        .insert(db::values! {
            id: purchase.id.as_str(),
            user_id: purchase.user_id.as_str(),
            service_id: purchase.service_id.as_str(),
            quantity: purchase.quantity,
            display_currency: purchase.display_currency.as_str(),
            display_amount: crate::currency::model::decimal_bind(purchase.display_amount),
            list_amount: purchase.list_amount.map(crate::currency::model::decimal_bind),
            credit_amount: crate::currency::model::decimal_bind(purchase.credit_amount),
            charge_amount: purchase.charge_amount.map(crate::currency::model::decimal_bind),
            surplus_days: purchase.surplus_days,
            previous_entitlement_id: purchase.previous_entitlement_id.clone(),
            settlement_currency: purchase.settlement_currency.as_str(),
            settlement_amount: crate::currency::model::decimal_bind(purchase.settlement_amount),
            fx_rate: purchase.fx_rate.map(crate::currency::model::decimal_bind),
            fx_provider: purchase.fx_provider.clone(),
            fx_fetched_at: purchase.fx_fetched_at,
            fx_rate_snapshot_id: purchase.fx_rate_snapshot_id.clone(),
            status: purchase.status.as_str(),
            change_type: purchase.change_type.map(|kind| kind.as_str()),
            period_start: purchase.period_start,
            period_end: purchase.period_end,
            created_at: now,
            updated_at: now,
        })
        .await?;

    purchase_find_or_fail(&purchase.id).await
}

/// The columns `updateQuantity()` rewrites on a pending purchase.
#[derive(Debug, Clone, Copy)]
pub struct PurchaseAdjustment {
    pub quantity: i64,
    pub list_amount: f64,
    pub charge_amount: f64,
    pub settlement_amount: f64,
    pub fx_rate: f64,
    pub fx_fetched_at: Option<Timestamp>,
    pub previous_entitlement_id: Option<&'static str>,
}

/// `$purchase->update([...])` for the quantity edit; the caller fills the fields.
pub async fn purchase_update_quantity(
    id: &str,
    quantity: i64,
    list_amount: f64,
    charge_amount: f64,
    settlement_amount: f64,
    fx_rate: f64,
    fx_provider: &str,
    fx_fetched_at: Option<Timestamp>,
    settlement_currency: &str,
) -> laravel::Result<ServicePurchase> {
    db::table("service_purchases")
        .filter(db::col("id").eq(id))
        .update(db::values! {
            quantity: quantity,
            list_amount: crate::currency::model::decimal_bind(list_amount),
            credit_amount: crate::currency::model::decimal_bind(0.0),
            charge_amount: crate::currency::model::decimal_bind(charge_amount),
            display_amount: crate::currency::model::decimal_bind(charge_amount),
            surplus_days: 0_i64,
            settlement_currency: settlement_currency,
            settlement_amount: crate::currency::model::decimal_bind(settlement_amount),
            fx_rate: crate::currency::model::decimal_bind(fx_rate),
            fx_provider: fx_provider,
            fx_fetched_at: fx_fetched_at,
            updated_at: instant(),
        })
        .await?;

    purchase_find_or_fail(id).await
}

/// `$purchase->status = …; $purchase->save()`, with the fulfilment period the activation
/// reported.
pub async fn purchase_mark(
    id: &str,
    status: PurchaseStatus,
    period_start: Option<Timestamp>,
    period_end: Option<Timestamp>,
) -> laravel::Result<ServicePurchase> {
    db::table("service_purchases")
        .filter(db::col("id").eq(id))
        .update(db::values! {
            status: status.as_str(),
            period_start: period_start,
            period_end: period_end,
            updated_at: instant(),
        })
        .await?;

    purchase_find_or_fail(id).await
}

/// `ServiceEntitlement::query()->firstOrNew([user_id, service_id])`.
pub async fn entitlement_find(user_id: &str, service_id: &str) -> laravel::Result<Option<ServiceEntitlement>> {
    let row: Option<EntitlementRow> = db::table("service_entitlements")
        .filter(db::col("user_id").eq(user_id) & db::col("service_id").eq(service_id))
        .first()
        .await?;

    Ok(row.map(super::model::entitlement_from_row))
}

/// Insert an entitlement row, returning the stored record.
pub async fn entitlement_create(entitlement: &ServiceEntitlement) -> laravel::Result<ServiceEntitlement> {
    let now = instant();

    db::table("service_entitlements")
        .insert(db::values! {
            id: entitlement.id.as_str(),
            user_id: entitlement.user_id.as_str(),
            service_id: entitlement.service_id.as_str(),
            status: entitlement.status.as_str(),
            quantity: entitlement.quantity,
            starts_at: entitlement.starts_at,
            ends_at: entitlement.ends_at,
            grace_ends_at: entitlement.grace_ends_at,
            grace_notified_at: entitlement.grace_notified_at,
            source_purchase_id: entitlement.source_purchase_id.clone(),
            created_at: now,
            updated_at: now,
        })
        .await?;

    entitlement_find(&entitlement.user_id, &entitlement.service_id)
        .await?
        .ok_or_else(data_not_found)
}

/// `$entitlement->fill([...]); $entitlement->save()` for every mutable column.
pub async fn entitlement_save(entitlement: &ServiceEntitlement) -> laravel::Result<ServiceEntitlement> {
    db::table("service_entitlements")
        .filter(db::col("id").eq(entitlement.id.as_str()))
        .update(db::values! {
            status: entitlement.status.as_str(),
            quantity: entitlement.quantity,
            starts_at: entitlement.starts_at,
            ends_at: entitlement.ends_at,
            grace_ends_at: entitlement.grace_ends_at,
            grace_notified_at: entitlement.grace_notified_at,
            source_purchase_id: entitlement.source_purchase_id.clone(),
            updated_at: instant(),
        })
        .await?;

    entitlement_find(&entitlement.user_id, &entitlement.service_id)
        .await?
        .ok_or_else(data_not_found)
}

/// One entitlement joined with the catalog fields the probes read.
#[derive(Debug, Clone)]
pub struct EntitlementWithService {
    pub entitlement: ServiceEntitlement,
    pub plan_kind: Option<PlanKind>,
    pub storage_bytes: i64,
    pub fulfillment_target: Option<String>,
    pub service_code: String,
    pub row_entitlement_code: Option<String>,
    pub service_price_usd: Option<f64>,
}

/// `Service::query()->where(…)` in the calculator's `currentPaidMain` shape: the newest
/// Active/Grace main that contributes storage for a target, retired codes excluded.
pub async fn current_paid_main(
    user_id: &str,
    target: Option<&str>,
    retired: &[String],
) -> laravel::Result<Option<EntitlementWithService>> {
    let rows = entitlements_with_service(user_id, &[EntitlementStatus::Active, EntitlementStatus::Grace]).await?;

    let found = rows
        .into_iter()
        .filter(|row| row.plan_kind == Some(PlanKind::Main) && row.storage_bytes > 0)
        .filter(|row| target.is_none() || row.fulfillment_target.as_deref() == target)
        .filter(|row| !retired.contains(&row.service_code))
        .max_by_key(|row| row.entitlement.ends_at.map(core_platform::support::unix_seconds).unwrap_or(i64::MIN));

    Ok(found)
}

/// The earliest `ends_at` among Active/Grace addons, `sharedAddonEndsAt()`.
pub async fn shared_addon_ends_at(user_id: &str) -> laravel::Result<Option<Timestamp>> {
    let rows = entitlements_with_service(user_id, &[EntitlementStatus::Active, EntitlementStatus::Grace]).await?;

    Ok(rows
        .into_iter()
        .filter(|row| row.plan_kind == Some(PlanKind::Addon))
        .filter_map(|row| row.entitlement.ends_at)
        .min_by_key(|instant| core_platform::support::unix_seconds(*instant)))
}

/// `hasDueAddonAnniversary()`: any Active/Grace addon whose `ends_at` is at or before now.
pub async fn has_due_addon_anniversary(user_id: &str) -> laravel::Result<bool> {
    let now = instant();
    let rows = entitlements_with_service(user_id, &[EntitlementStatus::Active, EntitlementStatus::Grace]).await?;

    Ok(rows.into_iter().filter(|row| row.plan_kind == Some(PlanKind::Addon)).any(|row| {
        row.entitlement
            .ends_at
            .is_some_and(|ends| ends <= now)
    }))
}

/// `ServiceAddonRenewal::query()->where(user, status=pending)->exists()`.
pub async fn pending_addon_renewal(user_id: &str) -> laravel::Result<bool> {
    db::table("service_addon_renewals")
        .filter(db::col("user_id").eq(user_id) & db::col("status").eq(PurchaseStatus::Pending.as_str()))
        .exists()
        .await
}

/// `map(entitlements with service)` for a user's status set, with the joined catalog fields.
pub async fn entitlements_with_service(
    user_id: &str,
    statuses: &[EntitlementStatus],
) -> laravel::Result<Vec<EntitlementWithService>> {
    let rows: Vec<JoinedRow> = db::table("service_entitlements")
        .join("services", db::col("services.id").eq(db::col("service_entitlements.service_id")))
        .select(JOINED_COLUMNS.to_vec())
        .filter(
            db::col("service_entitlements.user_id").eq(user_id)
                & db::col("service_entitlements.status").is_in(statuses.iter().map(|status| status.as_str().to_owned()))
                & db::col("services.deleted_at").is_null(),
        )
        .get()
        .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut joined = row.into_joined();
        joined.service_price_usd = crate::service::model::price_for(&joined.entitlement.service_id, "USD")
            .await?
            .map(|price| price.amount);
        out.push(joined);
    }

    Ok(out)
}

/// `expireOtherPaidMains()`: every other Active/Grace main for the target goes `expired`.
pub async fn expire_other_paid_mains(user_id: &str, keep_service_id: &str, target: Option<&str>) -> laravel::Result<u64> {
    let rows = entitlements_with_service(user_id, &[EntitlementStatus::Active, EntitlementStatus::Grace]).await?;
    let mut expired = 0;

    for row in rows {
        if row.entitlement.service_id == keep_service_id
            || row.plan_kind != Some(PlanKind::Main)
            || row.storage_bytes <= 0
            || (target.is_some() && row.fulfillment_target.as_deref() != target)
        {
            continue;
        }

        let mut entitlement = row.entitlement;
        entitlement.status = EntitlementStatus::Expired;
        entitlement_save(&entitlement).await?;
        expired += 1;
    }

    Ok(expired)
}

const JOINED_COLUMNS: &[&str] = &[
    "service_entitlements.id",
    "service_entitlements.user_id",
    "service_entitlements.service_id",
    "service_entitlements.status",
    "service_entitlements.quantity",
    "service_entitlements.starts_at",
    "service_entitlements.ends_at",
    "service_entitlements.grace_ends_at",
    "service_entitlements.grace_notified_at",
    "service_entitlements.source_purchase_id",
    "service_entitlements.created_at",
    "service_entitlements.updated_at",
    "services.plan_kind",
    "services.storage_bytes",
    "services.fulfillment_target",
    "services.entitlement",
    "services.code",
];

#[derive(laravel::db::FromRow)]
struct JoinedRow {
    id: String,
    user_id: String,
    service_id: String,
    status: String,
    quantity: i64,
    starts_at: Option<Timestamp>,
    ends_at: Option<Timestamp>,
    grace_ends_at: Option<Timestamp>,
    grace_notified_at: Option<Timestamp>,
    source_purchase_id: Option<String>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
    plan_kind: Option<String>,
    storage_bytes: i64,
    fulfillment_target: Option<String>,
    entitlement: Option<String>,
    code: String,
}

impl JoinedRow {
    fn into_joined(self) -> EntitlementWithService {
        EntitlementWithService {
            entitlement: ServiceEntitlement {
                id: self.id,
                user_id: self.user_id,
                service_id: self.service_id,
                status: EntitlementStatus::parse(&self.status).unwrap_or(EntitlementStatus::Active),
                quantity: self.quantity,
                starts_at: self.starts_at,
                ends_at: self.ends_at,
                grace_ends_at: self.grace_ends_at,
                grace_notified_at: self.grace_notified_at,
                source_purchase_id: self.source_purchase_id,
                created_at: self.created_at,
                updated_at: self.updated_at,
            },
            plan_kind: self.plan_kind.as_deref().and_then(PlanKind::parse),
            storage_bytes: self.storage_bytes,
            fulfillment_target: self.fulfillment_target,
            service_code: self.code,
            row_entitlement_code: self.entitlement,
            service_price_usd: None,
        }
    }
}

#[derive(laravel::db::FromRow)]
struct ValueRow {
    list_amount: Option<laravel::numeric::Decimal>,
    display_amount: laravel::numeric::Decimal,
}

impl From<ValueRow> for PurchaseValue {
    fn from(row: ValueRow) -> Self {
        Self {
            list_amount: row.list_amount.and_then(|value| value.to_f64()),
            display_amount: row.display_amount.to_f64().unwrap_or(0.0),
        }
    }
}

pub(crate) fn data_not_found() -> laravel::Error {
    core_platform::support::envelope::error_of(
        core_platform::localization::get(core_platform::localization::FALLBACK, "api/common.data_not_found"),
        404,
        None,
    )
}

pub(crate) use crate::service::model::{EntitlementRow, PurchaseRow};

#[allow(dead_code)]
pub(crate) fn uuid() -> String {
    crate::currency::exchange_rates::uuid_v7()
}
