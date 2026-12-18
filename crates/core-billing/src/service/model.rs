//! The Service catalog's four tables: the sellable `services` row with its `service_prices`,
//! the immutable `service_purchases` record, and the `service_entitlements` ledger.
//!
//! Reads return whole rows in table order; each struct carries the cast enum, so a presentation
//! layer never re-parses a string.

use laravel::db::FromRow;
use laravel::time::Timestamp;

use crate::service::enums::{BillingInterval, EntitlementStatus, PlanKind, PurchaseChangeType, PurchaseStatus, ServiceStatus};

/// One `services` row.
#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    pub id: String,
    pub code: String,
    pub name: String,
    pub description: Option<String>,
    pub billing_interval: BillingInterval,
    pub fulfillment_target: Option<String>,
    pub entitlement: Option<String>,
    pub plan_kind: Option<PlanKind>,
    pub storage_bytes: i64,
    pub status: ServiceStatus,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    pub deleted_at: Option<Timestamp>,
}

impl Service {
    /// `isSubscription()`.
    pub fn is_subscription(&self) -> bool {
        self.billing_interval.is_subscription()
    }

    /// `isOneTime()`.
    pub fn is_one_time(&self) -> bool {
        !self.is_subscription()
    }

    /// `isActive()`.
    pub fn is_active(&self) -> bool {
        self.status == ServiceStatus::Active
    }

    /// `isCatalogPlan()`: a Main/Addon row, status aside.
    pub fn is_catalog_plan(&self) -> bool {
        matches!(self.plan_kind, Some(PlanKind::Main | PlanKind::Addon))
    }

    /// `isPaidMainPlan()`: a Main that contributes storage.
    pub fn is_paid_main_plan(&self) -> bool {
        self.plan_kind == Some(PlanKind::Main) && self.storage_bytes > 0
    }

    /// `isAddonPlan()`.
    pub fn is_addon_plan(&self) -> bool {
        self.plan_kind == Some(PlanKind::Addon)
    }

    /// `isStoragePlan()`: a catalog plan that adds storage.
    pub fn is_storage_plan(&self) -> bool {
        self.is_catalog_plan() && self.storage_bytes > 0
    }

    /// `isWorkspaceSlotAddon()`: an add-on whose entitlement grants slots, not storage.
    pub fn is_workspace_slot_addon(&self) -> bool {
        self.is_addon_plan()
            && self
                .entitlement
                .as_deref()
                .is_some_and(|name| name.ends_with("workspace_slots"))
    }
}

#[derive(FromRow)]
struct ServiceRow {
    id: String,
    code: String,
    name: String,
    description: Option<String>,
    billing_interval: String,
    fulfillment_target: Option<String>,
    entitlement: Option<String>,
    plan_kind: Option<String>,
    storage_bytes: i64,
    status: String,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
    deleted_at: Option<Timestamp>,
}

impl From<ServiceRow> for Service {
    fn from(row: ServiceRow) -> Self {
        Self {
            id: row.id,
            code: row.code,
            name: row.name,
            description: row.description,
            billing_interval: BillingInterval::parse(&row.billing_interval).unwrap_or(BillingInterval::Monthly),
            fulfillment_target: row.fulfillment_target,
            entitlement: row.entitlement,
            plan_kind: row.plan_kind.as_deref().and_then(PlanKind::parse),
            storage_bytes: row.storage_bytes,
            status: ServiceStatus::parse(&row.status).unwrap_or(ServiceStatus::Draft),
            created_at: row.created_at,
            updated_at: row.updated_at,
            deleted_at: row.deleted_at,
        }
    }
}

/// One `service_prices` row (`amount` decodes from the decimal column).
#[derive(Debug, Clone, PartialEq)]
pub struct ServicePrice {
    pub id: String,
    pub service_id: String,
    pub currency: String,
    pub amount: f64,
}

#[derive(FromRow)]
struct ServicePriceRow {
    id: String,
    service_id: String,
    currency: String,
    #[db(rename = "amount")]
    amount: laravel::numeric::Decimal,
}

impl From<ServicePriceRow> for ServicePrice {
    fn from(row: ServicePriceRow) -> Self {
        Self {
            id: row.id,
            service_id: row.service_id,
            currency: row.currency,
            amount: row.amount.to_f64().unwrap_or(0.0),
        }
    }
}

/// One `service_purchases` row.
#[derive(Debug, Clone, PartialEq)]
pub struct ServicePurchase {
    pub id: String,
    pub user_id: String,
    pub service_id: String,
    pub quantity: i64,
    pub display_currency: String,
    pub display_amount: f64,
    pub list_amount: Option<f64>,
    pub credit_amount: f64,
    pub charge_amount: Option<f64>,
    pub surplus_days: i64,
    pub previous_entitlement_id: Option<String>,
    pub settlement_currency: String,
    pub settlement_amount: f64,
    pub fx_rate: Option<f64>,
    pub fx_provider: Option<String>,
    pub fx_fetched_at: Option<Timestamp>,
    pub fx_rate_snapshot_id: Option<String>,
    pub status: PurchaseStatus,
    pub change_type: Option<PurchaseChangeType>,
    pub period_start: Option<Timestamp>,
    pub period_end: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[derive(FromRow)]
pub(crate) struct PurchaseRow {
    id: String,
    user_id: String,
    service_id: String,
    quantity: i64,
    display_currency: String,
    display_amount: laravel::numeric::Decimal,
    list_amount: Option<laravel::numeric::Decimal>,
    credit_amount: laravel::numeric::Decimal,
    charge_amount: Option<laravel::numeric::Decimal>,
    surplus_days: i64,
    previous_entitlement_id: Option<String>,
    settlement_currency: String,
    #[db(rename = "settlement_amount")]
    settlement_amount: laravel::numeric::Decimal,
    #[db(rename = "fx_rate")]
    fx_rate: Option<laravel::numeric::Decimal>,
    fx_provider: Option<String>,
    fx_fetched_at: Option<Timestamp>,
    fx_rate_snapshot_id: Option<String>,
    status: String,
    change_type: Option<String>,
    period_start: Option<Timestamp>,
    period_end: Option<Timestamp>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

pub(crate) fn purchase_from_row(row: PurchaseRow) -> ServicePurchase {
    ServicePurchase::from(row)
}

impl From<PurchaseRow> for ServicePurchase {
    fn from(row: PurchaseRow) -> Self {
        Self {
            id: row.id,
            user_id: row.user_id,
            service_id: row.service_id,
            quantity: row.quantity,
            display_currency: row.display_currency,
            display_amount: row.display_amount.to_f64().unwrap_or(0.0),
            list_amount: row.list_amount.and_then(|value| value.to_f64()),
            credit_amount: row.credit_amount.to_f64().unwrap_or(0.0),
            charge_amount: row.charge_amount.and_then(|value| value.to_f64()),
            surplus_days: row.surplus_days,
            previous_entitlement_id: row.previous_entitlement_id,
            settlement_currency: row.settlement_currency,
            settlement_amount: row.settlement_amount.to_f64().unwrap_or(0.0),
            fx_rate: row.fx_rate.and_then(|value| value.to_f64()),
            fx_provider: row.fx_provider,
            fx_fetched_at: row.fx_fetched_at,
            fx_rate_snapshot_id: row.fx_rate_snapshot_id,
            status: PurchaseStatus::parse(&row.status).unwrap_or(PurchaseStatus::Pending),
            change_type: row.change_type.as_deref().and_then(PurchaseChangeType::parse),
            period_start: row.period_start,
            period_end: row.period_end,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// One `service_entitlements` row.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceEntitlement {
    pub id: String,
    pub user_id: String,
    pub service_id: String,
    pub status: EntitlementStatus,
    pub quantity: i64,
    pub starts_at: Option<Timestamp>,
    pub ends_at: Option<Timestamp>,
    pub grace_ends_at: Option<Timestamp>,
    pub grace_notified_at: Option<Timestamp>,
    pub source_purchase_id: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl ServiceEntitlement {
    /// `isActive()`.
    pub fn is_active(&self) -> bool {
        self.status == EntitlementStatus::Active
    }

    /// `isInGrace()`.
    pub fn is_in_grace(&self) -> bool {
        self.status == EntitlementStatus::Grace
    }

    /// `isPermanent()`.
    pub fn is_permanent(&self) -> bool {
        self.ends_at.is_none() && self.is_active()
    }

    /// `storageContributionBytes()`: unit storage × quantity, `0` for a non-storage plan.
    pub async fn storage_contribution_bytes(&self) -> laravel::Result<i64> {
        let Some(service) = service::find(&self.service_id).await? else {
            return Ok(0);
        };

        if !service.is_storage_plan() {
            return Ok(0);
        }

        Ok(service.storage_bytes.max(0) * self.quantity.max(1))
    }
}

#[derive(FromRow)]
pub(crate) struct EntitlementRow {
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
}

pub(crate) fn entitlement_from_row(row: EntitlementRow) -> ServiceEntitlement {
    ServiceEntitlement::from(row)
}

impl From<EntitlementRow> for ServiceEntitlement {
    fn from(row: EntitlementRow) -> Self {
        Self {
            id: row.id,
            user_id: row.user_id,
            service_id: row.service_id,
            status: EntitlementStatus::parse(&row.status).unwrap_or(EntitlementStatus::Active),
            quantity: row.quantity,
            starts_at: row.starts_at,
            ends_at: row.ends_at,
            grace_ends_at: row.grace_ends_at,
            grace_notified_at: row.grace_notified_at,
            source_purchase_id: row.source_purchase_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

mod service {    use laravel::db;

    use super::{ServicePrice, ServiceRow, ServicePriceRow};

    /// `Service::query()->with('prices')->orderBy('name')->get()`, with `prices` attached.
    pub async fn list_with_prices() -> laravel::Result<Vec<(super::Service, Vec<ServicePrice>)>> {
        let rows: Vec<ServiceRow> = db::table("services")
            .filter(db::col("deleted_at").is_null())
            .order_by("name")
            .get()
            .await?;

        let services: Vec<super::Service> = rows.into_iter().map(super::Service::from).collect();
        let ids: Vec<String> = services.iter().map(|service| service.id.clone()).collect();
        let mut prices = prices_for(&ids).await?;

        Ok(services
            .into_iter()
            .map(|service| {
                let rows = prices.remove(&service.id).unwrap_or_default();
                (service, rows)
            })
            .collect())
    }

    /// `ServicePrice::query()->whereIn('service_id', $ids)->get()`, grouped.
    pub async fn prices_for(ids: &[String]) -> laravel::Result<std::collections::HashMap<String, Vec<ServicePrice>>> {
        use std::collections::HashMap;

        let mut grouped: HashMap<String, Vec<ServicePrice>> = HashMap::new();
        if ids.is_empty() {
            return Ok(grouped);
        }

        let rows: Vec<ServicePriceRow> = db::table("service_prices")
            .filter(db::col("service_id").is_in(ids.iter().cloned()))
            .order_by("currency")
            .get()
            .await?;

        for row in rows {
            let price = ServicePrice::from(row);
            grouped.entry(price.service_id.clone()).or_default().push(price);
        }

        Ok(grouped)
    }

    /// `Service::query()->find($id)` (soft-delete aware).
    pub async fn find(id: &str) -> laravel::Result<Option<super::Service>> {
        let row: Option<ServiceRow> = db::table("services")
            .filter(db::col("id").eq(id) & db::col("deleted_at").is_null())
            .first()
            .await?;

        Ok(row.map(super::Service::from))
    }

    /// `Service::query()->findOrFail($id)`, the `404` the route-model binding raises.
    pub async fn find_or_fail(id: &str) -> laravel::Result<super::Service> {
        match find(id).await? {
            Some(service) => Ok(service),
            None => Err(core_platform::support::envelope::error_of(
                core_platform::localization::get(core_platform::localization::FALLBACK, "api/common.data_not_found"),
                404,
                None,
            )),
        }
    }

    /// `Service::query()->where('code', $code)->[whereKeyNot($ignore)]->exists()`.
    pub async fn code_taken(code: &str, ignore_id: Option<&str>) -> laravel::Result<bool> {
        let mut query = db::table("services").filter(db::col("code").eq(code) & db::col("deleted_at").is_null());
        if let Some(ignore_id) = ignore_id {
            query = query.filter(db::col("id").ne(ignore_id));
        }

        query.exists().await
    }

    /// One price row's `amount` lookup by (service, currency), the fallback when the relation
    /// was not eager-loaded.
    pub async fn price_for(service_id: &str, currency: &str) -> laravel::Result<Option<ServicePrice>> {
        let row: Option<ServicePriceRow> = db::table("service_prices")
            .filter(db::col("service_id").eq(service_id) & db::col("currency").eq(currency))
            .first()
            .await?;

        Ok(row.map(ServicePrice::from))
    }

    /// `$service->prices()->delete()`, then one row per `(currency, amount)`.
    pub async fn replace_prices(service_id: &str, prices: &[(String, f64)]) -> laravel::Result<()> {
        db::table("service_prices")
            .filter(db::col("service_id").eq(service_id))
            .delete()
            .await?;

        let now = core_platform::support::instant();
        for (currency, amount) in prices {
            db::table("service_prices")
                .insert(db::values! {
                    id: crate::currency::exchange_rates::uuid_v7(),
                    service_id: service_id,
                    currency: currency.as_str(),
                    amount: crate::currency::model::decimal_bind(*amount),
                    created_at: now,
                    updated_at: now,
                })
                .await?;
        }

        Ok(())
    }

    /// `Service::query()->create($payload)` returning the stored row.
    pub async fn create(service: &super::Service) -> laravel::Result<super::Service> {
        let now = core_platform::support::instant();

        db::table("services")
            .insert(db::values! {
                id: service.id.as_str(),
                code: service.code.as_str(),
                name: service.name.as_str(),
                description: service.description.clone(),
                billing_interval: service.billing_interval.as_str(),
                fulfillment_target: service.fulfillment_target.clone(),
                entitlement: service.entitlement.clone(),
                plan_kind: service.plan_kind.map(|kind| kind.as_str()),
                storage_bytes: service.storage_bytes,
                status: service.status.as_str(),
                created_at: now,
                updated_at: now,
            })
            .await?;

        find_or_fail(&service.id).await
    }
    /// `$repository->update(Service::class, $id, $payload)` returning the stored row.
    pub async fn update(service: &super::Service) -> laravel::Result<super::Service> {
        db::table("services")
            .filter(db::col("id").eq(service.id.as_str()))
            .update(db::values! {
                code: service.code.as_str(),
                name: service.name.as_str(),
                description: service.description.clone(),
                billing_interval: service.billing_interval.as_str(),
                fulfillment_target: service.fulfillment_target.clone(),
                entitlement: service.entitlement.clone(),
                plan_kind: service.plan_kind.map(|kind| kind.as_str()),
                storage_bytes: service.storage_bytes,
                status: service.status.as_str(),
                updated_at: core_platform::support::instant(),
            })
            .await?;

        find_or_fail(&service.id).await
    }

    /// `$repository->delete(Service::class, $id)`: the soft delete.
    pub async fn soft_delete(id: &str) -> laravel::Result<()> {
        let now = core_platform::support::instant();
        db::table("services")
            .filter(db::col("id").eq(id))
            .update(db::values! { deleted_at: now, updated_at: now })
            .await?;

        Ok(())
    }

    /// A count helper shared by tests: the catalog size, soft-deleted rows excluded.
    #[allow(dead_code)]
    pub async fn count() -> laravel::Result<u64> {
        db::table("services")
            .filter(db::col("deleted_at").is_null())
            .count()
            .await
    }
}

pub use service::price_for;
pub use service::{code_taken, create, find, find_or_fail, list_with_prices, prices_for, replace_prices, soft_delete, update};
