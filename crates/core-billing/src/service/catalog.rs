//! `Services\ServiceCatalogService`: the admin CRUD path over `services` and `service_prices`.
//!
//! `normalize()` is the shape the store/update request leaves behind (lowercased code, cast
//! enums, empty strings as `null`, a non-negative byte count), `prices` is a full replace, and
//! a duplicate code is PHP's `DuplicateServiceCodeException` — a `422` with its own sentence.

use core_platform::support::instant;

use crate::service::events;
use crate::service::model::{self, Service, ServicePrice};
use crate::service::quote::round_to;

/// The writable catalog fields after validation.
#[derive(Debug, Clone, Default)]
pub struct CatalogInput {
    pub code: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub billing_interval: Option<String>,
    pub fulfillment_target: Option<String>,
    pub entitlement: Option<String>,
    pub plan_kind: Option<String>,
    pub storage_bytes: Option<i64>,
    pub status: Option<String>,
    /// `Some` means the body carried `prices`, so the rows are replaced; `None` leaves them.
    pub prices: Option<Vec<(String, f64)>>,
}

/// `list()`: every live service in name order, with its prices.
pub async fn list() -> laravel::Result<Vec<(Service, Vec<ServicePrice>)>> {
    model::list_with_prices().await
}

/// `get($id)`: the row plus its prices, `404` when soft-deleted or absent.
pub async fn get(id: &str) -> laravel::Result<(Service, Vec<ServicePrice>)> {
    let service = model::find_or_fail(id).await?;
    let prices = model::prices_for(&[service.id.clone()])
        .await?
        .remove(&service.id)
        .unwrap_or_default();

    Ok((service, prices))
}

/// `create($data)`.
pub async fn create(input: CatalogInput) -> laravel::Result<(Service, Vec<ServicePrice>)> {
    let payload = normalize(&input);
    let code = payload.code.clone().unwrap_or_default();

    if model::code_taken(&code, None).await? {
        return Err(duplicate_code());
    }

    let prices = input.prices.unwrap_or_default();
    let service = Service {
        id: crate::currency::exchange_rates::uuid_v7(),
        code,
        name: payload.name.clone().unwrap_or_default(),
        description: payload.description.clone(),
        billing_interval: payload.billing_interval.unwrap_or(crate::service::enums::BillingInterval::Monthly),
        fulfillment_target: payload.fulfillment_target.clone(),
        entitlement: payload.entitlement.clone(),
        plan_kind: payload.plan_kind,
        storage_bytes: payload.storage_bytes.unwrap_or(0),
        status: payload.status.unwrap_or(crate::service::enums::ServiceStatus::Draft),
        created_at: Some(instant()),
        updated_at: Some(instant()),
        deleted_at: None,
    };

    let stored = model::create(&service).await?;
    sync_prices(&stored.id, &prices).await?;

    events::catalog_changed("created", Some(&stored.id)).await;

    get(&stored.id).await
}

/// `update($id, $data)`.
pub async fn update(id: &str, input: CatalogInput) -> laravel::Result<(Service, Vec<ServicePrice>)> {
    let payload = normalize(&input);

    if let Some(code) = payload.code.as_deref() {
        if model::code_taken(code, Some(id)).await? {
            return Err(duplicate_code());
        }
    }

    let existing = model::find_or_fail(id).await?;

    let service = Service {
        code: payload.code.unwrap_or(existing.code),
        name: payload.name.unwrap_or(existing.name),
        description: payload.description.or(existing.description),
        billing_interval: payload.billing_interval.unwrap_or(existing.billing_interval),
        fulfillment_target: payload.fulfillment_target.or(existing.fulfillment_target),
        entitlement: payload.entitlement.or(existing.entitlement),
        plan_kind: payload.plan_kind.or(existing.plan_kind),
        storage_bytes: payload.storage_bytes.unwrap_or(existing.storage_bytes),
        status: payload.status.unwrap_or(existing.status),
        ..existing
    };

    let stored = model::update(&service).await?;

    if let Some(prices) = input.prices {
        sync_prices(&stored.id, &prices).await?;
    }

    events::catalog_changed("updated", Some(&stored.id)).await;

    get(&stored.id).await
}

/// `delete($id)`: the soft delete, then the catalog ping.
pub async fn delete(id: &str) -> laravel::Result<()> {
    model::soft_delete(id).await?;
    events::catalog_changed("deleted", Some(id)).await;

    Ok(())
}

/// The normalized field set, mirroring `normalize()`.
#[derive(Debug, Clone, Default)]
struct Normalized {
    code: Option<String>,
    name: Option<String>,
    description: Option<String>,
    billing_interval: Option<crate::service::enums::BillingInterval>,
    fulfillment_target: Option<String>,
    entitlement: Option<String>,
    plan_kind: Option<crate::service::enums::PlanKind>,
    storage_bytes: Option<i64>,
    status: Option<crate::service::enums::ServiceStatus>,
}

fn normalize(input: &CatalogInput) -> Normalized {
    let blank_to_none = |value: &Option<String>| {
        value
            .clone()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    };

    Normalized {
        code: input
            .code
            .as_deref()
            .map(|code| code.trim().to_lowercase())
            .filter(|code| !code.is_empty()),
        name: input.name.clone(),
        description: blank_to_none(&input.description),
        billing_interval: input
            .billing_interval
            .as_deref()
            .and_then(crate::service::enums::BillingInterval::parse),
        fulfillment_target: blank_to_none(&input.fulfillment_target),
        entitlement: blank_to_none(&input.entitlement),
        plan_kind: input
            .plan_kind
            .as_deref()
            .filter(|kind| !kind.is_empty())
            .and_then(crate::service::enums::PlanKind::parse),
        storage_bytes: input.storage_bytes.map(|bytes| bytes.max(0)),
        status: input
            .status
            .as_deref()
            .and_then(crate::service::enums::ServiceStatus::parse),
    }
}

/// `syncPrices()`: replace every row for the service.
async fn sync_prices(service_id: &str, prices: &[(String, f64)]) -> laravel::Result<()> {
    let rows: Vec<(String, f64)> = prices
        .iter()
        .map(|(currency, amount)| (currency.trim().to_uppercase(), round_to(*amount, 2)))
        .collect();

    model::replace_prices(service_id, &rows).await
}

/// `DuplicateServiceCodeException`.
pub fn duplicate_code() -> laravel::Error {
    core_platform::support::envelope::error_of(
        core_platform::localization::get(
            core_platform::localization::FALLBACK,
            "api/services.duplicate_code",
        ),
        422,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_lowercases_and_a_blank_plan_kind_is_null() {
        let input = CatalogInput {
            code: Some("  Storage_Pro  ".to_owned()),
            plan_kind: Some(String::new()),
            fulfillment_target: Some("  ".to_owned()),
            storage_bytes: Some(-5),
            ..CatalogInput::default()
        };

        let normalized = normalize(&input);

        assert_eq!(normalized.code.as_deref(), Some("storage_pro"));
        assert!(normalized.plan_kind.is_none());
        assert!(normalized.fulfillment_target.is_none());
        assert_eq!(normalized.storage_bytes, Some(0));
    }
}
