//! `Services\PaymentGatewayService`: the gateway registry row's list, read, create, update, and
//! delete. Every write broadcasts `PaymentGatewayChanged` on the admin channel.

use laravel::db::{self, FromRow};
use laravel::time::Timestamp;
use serde_json::Value;

use core_platform::support::{envelope, instant};

use crate::payment_gateway::gateways::requests::{StorePaymentGateway, UpdatePaymentGateway};
use crate::payment_gateway::model::PaymentGateway;
use crate::payment_gateway::realtime;

#[derive(FromRow)]
struct GatewayRow {
    id: String,
    name: String,
    display_name: String,
    is_active: bool,
    priority: i64,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl From<GatewayRow> for PaymentGateway {
    fn from(row: GatewayRow) -> Self {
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

/// `all()`: every gateway in `priority`, then `display_name` order.
pub async fn list() -> laravel::Result<Vec<PaymentGateway>> {
    let rows: Vec<GatewayRow> = db::table("payment_gateways")
        .order_by("priority")
        .order_by("display_name")
        .get()
        .await?;

    Ok(rows.into_iter().map(PaymentGateway::from).collect())
}

/// `findOrFail($id)`: the gateway or PHP's `404 Data not found.`.
pub async fn get(id: &str) -> laravel::Result<PaymentGateway> {
    get_optional(id).await?.ok_or_else(binding_miss)
}

/// `PaymentGateway::query()->find($id)` without the binding's `404`.
pub async fn get_optional(id: &str) -> laravel::Result<Option<PaymentGateway>> {
    let row: Option<GatewayRow> = db::table("payment_gateways")
        .filter(db::col("id").eq(id))
        .first()
        .await?;

    Ok(row.map(PaymentGateway::from))
}

/// `create($data)`: insert the row, broadcast `created`, and answer it fresh.
pub async fn create(input: StorePaymentGateway) -> laravel::Result<PaymentGateway> {
    let now = instant();
    let id = crate::currency::exchange_rates::uuid_v7();

    db::table("payment_gateways")
        .insert(db::values! {
            id: id.as_str(),
            name: input.name.as_str(),
            display_name: input.display_name.as_str(),
            is_active: input.is_active.unwrap_or(true),
            priority: input.priority.unwrap_or(0),
            created_at: now,
            updated_at: now,
        })
        .await?;

    realtime::gateway_changed("created", Some(&id)).await;

    get(&id).await
}

/// `update($id, $data)`: find or `404`, patch the supplied columns, broadcast `updated`.
pub async fn update(id: &str, input: UpdatePaymentGateway) -> laravel::Result<PaymentGateway> {
    let existing = get(id).await?;

    let name = input.name.unwrap_or(existing.name);
    let display_name = input.display_name.unwrap_or(existing.display_name);
    let is_active = input.is_active.unwrap_or(existing.is_active);
    let priority = input.priority.unwrap_or(existing.priority);
    let now = instant();

    db::table("payment_gateways")
        .filter(db::col("id").eq(id))
        .update(db::values! {
            name: name.as_str(),
            display_name: display_name.as_str(),
            is_active: is_active,
            priority: priority,
            updated_at: now,
        })
        .await?;

    realtime::gateway_changed("updated", Some(id)).await;

    get(id).await
}

/// `delete($id)`: find or `404`, drop the row, broadcast `deleted`.
pub async fn delete(id: &str) -> laravel::Result<()> {
    get(id).await?;

    db::table("payment_gateways")
        .filter(db::col("id").eq(id))
        .delete()
        .await?;

    realtime::gateway_changed("deleted", Some(id)).await;

    Ok(())
}

/// `findOrFail()`: the envelope the route-model binding answers.
fn binding_miss() -> laravel::Error {
    envelope::error_of(
        core_platform::localization::get(core_platform::localization::FALLBACK, "api/common.data_not_found"),
        404,
        None,
    )
}

/// Unused marker to keep the `Value` import available for callers that stringify payloads.
#[allow(dead_code)]
fn _touch(_: Value) {}
