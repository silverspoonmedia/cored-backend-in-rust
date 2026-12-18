//! `Http\Resources\{ServiceResource,ServicePriceResource,ServiceEntitlementResource}` — and
//! `ServicePurchaseResource` with the invoice block left to the PaymentGateway slice.
//!
//! Every field set mirrors `FormatsPresentation`: the raw value stays under the base key and the
//! display companion sits beside it, in the request's locale.

use serde_json::{Map, Value};

use core_platform::support::presentation::{bytes, date, fx, money};

use crate::service::model::{Service, ServiceEntitlement, ServicePrice, ServicePurchase};

/// One catalog row with its prices attached (`whenLoaded('prices')`).
pub fn service(service: &Service, prices: Option<&[ServicePrice]>, locale: &str) -> Value {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(service.id.clone()));
    object.insert("code".to_owned(), Value::String(service.code.clone()));
    object.insert("name".to_owned(), Value::String(service.name.clone()));
    object.insert("description".to_owned(), nullable(service.description.clone()));
    object.insert(
        "billing_interval".to_owned(),
        Value::String(service.billing_interval.as_str().to_owned()),
    );
    object.insert("fulfillment_target".to_owned(), nullable(service.fulfillment_target.clone()));
    object.insert("entitlement".to_owned(), nullable(service.entitlement.clone()));
    object.insert(
        "plan_kind".to_owned(),
        nullable(service.plan_kind.map(|kind| kind.as_str().to_owned())),
    );
    insert_bytes(&mut object, "storage_bytes", service.storage_bytes);
    object.insert("status".to_owned(), Value::String(service.status.as_str().to_owned()));

    if let Some(prices) = prices {
        object.insert(
            "prices".to_owned(),
            Value::Array(prices.iter().map(price).collect()),
        );
    }

    insert_dates(&mut object, "created_at", service.created_at, locale);
    insert_dates(&mut object, "updated_at", service.updated_at, locale);

    Value::Object(object)
}

/// `ServicePriceResource::toArray()`.
pub fn price(price: &ServicePrice) -> Value {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(price.id.clone()));
    object.insert("currency".to_owned(), Value::String(price.currency.clone()));
    insert_money_float(&mut object, "amount", Some(price.amount), Some(&price.currency));

    Value::Object(object)
}

/// `ServiceEntitlementResource::toArray()`.
pub fn entitlement(entitlement: &ServiceEntitlement, locale: &str) -> Value {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(entitlement.id.clone()));
    object.insert("user_id".to_owned(), Value::String(entitlement.user_id.clone()));
    object.insert("service_id".to_owned(), Value::String(entitlement.service_id.clone()));
    object.insert("status".to_owned(), Value::String(entitlement.status.as_str().to_owned()));
    object.insert("quantity".to_owned(), Value::from(entitlement.quantity));
    insert_dates(&mut object, "starts_at", entitlement.starts_at, locale);
    insert_dates(&mut object, "ends_at", entitlement.ends_at, locale);
    insert_dates(&mut object, "grace_ends_at", entitlement.grace_ends_at, locale);
    insert_dates(&mut object, "grace_notified_at", entitlement.grace_notified_at, locale);
    object.insert(
        "source_purchase_id".to_owned(),
        nullable(entitlement.source_purchase_id.clone()),
    );
    insert_dates(&mut object, "created_at", entitlement.created_at, locale);
    insert_dates(&mut object, "updated_at", entitlement.updated_at, locale);

    Value::Object(object)
}

/// The relations `ServicePurchaseResource` reads when the caller loaded them.
pub struct PurchaseRelations<'a> {
    pub service: Option<&'a Service>,
    pub service_prices: Option<&'a [ServicePrice]>,
    pub entitlement: Option<&'a ServiceEntitlement>,
    pub invoice: Option<Value>,
}

/// `ServicePurchaseResource::toArray()`.
///
/// The settlement/FX block is staff-only (`view invoice`), and the invoice block stays `null`
/// until the PaymentGateway slice renders it.
pub fn purchase(purchase: &ServicePurchase, relations: &PurchaseRelations<'_>, locale: &str, staff: bool) -> Value {
    let quantity = purchase.quantity.max(1);
    let charge_amount = purchase.charge_amount.unwrap_or(purchase.display_amount);
    let unit_list = purchase.list_amount.map(|list| round_to(list / quantity as f64, 2));
    let unit_charge = if charge_amount > 0.0 {
        Some(round_to(charge_amount / quantity as f64, 2))
    } else {
        unit_list
    };

    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(purchase.id.clone()));
    object.insert("user_id".to_owned(), Value::String(purchase.user_id.clone()));
    object.insert("service_id".to_owned(), Value::String(purchase.service_id.clone()));
    object.insert("quantity".to_owned(), Value::from(quantity));
    object.insert("display_currency".to_owned(), Value::String(purchase.display_currency.clone()));
    insert_money_float(
        &mut object,
        "display_amount",
        Some(purchase.display_amount),
        Some(&purchase.display_currency),
    );
    insert_money_float(&mut object, "list_amount", purchase.list_amount, Some(&purchase.display_currency));
    insert_money_float(&mut object, "unit_list_amount", unit_list, Some(&purchase.display_currency));
    insert_money_float(&mut object, "unit_charge_amount", unit_charge, Some(&purchase.display_currency));

    let storage_gain = relations.service.and_then(|service| {
        (service.is_addon_plan() && service.storage_bytes > 0)
            .then(|| bytes::human(Some(&Value::from(service.storage_bytes * quantity))))
    });
    object.insert("storage_gain_human".to_owned(), nullable(storage_gain.flatten()));

    insert_money_float(
        &mut object,
        "credit_amount",
        Some(purchase.credit_amount),
        Some(&purchase.display_currency),
    );
    insert_money_float(
        &mut object,
        "charge_amount",
        Some(charge_amount),
        Some(&purchase.display_currency),
    );
    object.insert("surplus_days".to_owned(), Value::from(purchase.surplus_days));
    object.insert(
        "change_type".to_owned(),
        nullable(purchase.change_type.map(|kind| kind.as_str().to_owned())),
    );
    object.insert(
        "previous_entitlement_id".to_owned(),
        nullable(purchase.previous_entitlement_id.clone()),
    );

    if staff {
        object.insert(
            "settlement_currency".to_owned(),
            Value::String(purchase.settlement_currency.clone()),
        );
        insert_money_float(
            &mut object,
            "settlement_amount",
            Some(purchase.settlement_amount),
            Some(&purchase.settlement_currency),
        );
        let rate = purchase.fx_rate.map(Value::from);
        object.insert("fx_rate".to_owned(), nullable(purchase.fx_rate));
        object.insert(
            "fx_rate_formatted".to_owned(),
            nullable(fx::formatted_rate(rate.as_ref(), locale)),
        );
        object.insert(
            "fx_rate_label".to_owned(),
            nullable(fx::label(
                rate.as_ref(),
                Some(&purchase.display_currency),
                Some(&purchase.settlement_currency),
                locale,
            )),
        );
        object.insert("fx_provider".to_owned(), nullable(purchase.fx_provider.clone()));
        insert_dates(&mut object, "fx_fetched_at", purchase.fx_fetched_at, locale);
        object.insert(
            "fx_rate_snapshot_id".to_owned(),
            nullable(purchase.fx_rate_snapshot_id.clone()),
        );
    }

    insert_dates(&mut object, "period_start", purchase.period_start, locale);
    insert_dates(&mut object, "period_end", purchase.period_end, locale);
    object.insert("status".to_owned(), Value::String(purchase.status.as_str().to_owned()));

    if let Some(service) = relations.service {
        object.insert(
            "service".to_owned(),
            self::service(service, relations.service_prices, locale),
        );
    }
    object.insert("invoice".to_owned(), relations.invoice.clone().unwrap_or(Value::Null));
    if let Some(entitlement) = relations.entitlement {
        object.insert("entitlement".to_owned(), self::entitlement(entitlement, locale));
    }

    insert_dates(&mut object, "created_at", purchase.created_at, locale);
    insert_dates(&mut object, "updated_at", purchase.updated_at, locale);

    Value::Object(object)
}

/// PHP's `round()`: half away from zero.
fn round_to(value: f64, places: u32) -> f64 {
    let factor = 10f64.powi(places as i32);

    (value * factor).round() / factor
}

fn nullable<T: Into<Value>>(value: Option<T>) -> Value {
    value.map_or(Value::Null, Into::into)
}

fn insert_dates(object: &mut Map<String, Value>, key: &str, value: Option<core_platform::support::Instant>, locale: &str) {
    let (iso, formatted, human) = date::pack(value, locale);
    object.insert(key.to_owned(), nullable(iso));
    object.insert(format!("{key}_formatted"), nullable(formatted));
    object.insert(format!("{key}_human"), nullable(human));
}

fn insert_bytes(object: &mut Map<String, Value>, key: &str, value: i64) {
    object.insert(key.to_owned(), Value::from(value));
    object.insert(format!("{key}_human"), nullable(bytes::human(Some(&Value::from(value)))));
}

fn insert_money_float(object: &mut Map<String, Value>, key: &str, amount: Option<f64>, currency: Option<&str>) {
    object.insert(key.to_owned(), nullable(amount));
    let raw = amount.map(Value::from);
    object.insert(
        format!("{key}_formatted"),
        nullable(money::formatted(raw.as_ref(), currency, "en")),
    );
}
