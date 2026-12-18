//! `Http\Resources\PaymentGatewayResource`.

use serde_json::{Map, Value};

use core_platform::support::presentation::date;

use crate::payment_gateway::model::PaymentGateway;

/// `PaymentGatewayResource::toArray()`.
pub fn gateway(gateway: &PaymentGateway, locale: &str) -> Value {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(gateway.id.clone()));
    object.insert("name".to_owned(), Value::String(gateway.name.clone()));
    object.insert("display_name".to_owned(), Value::String(gateway.display_name.clone()));
    object.insert("is_active".to_owned(), Value::Bool(gateway.is_active));
    object.insert("priority".to_owned(), Value::from(gateway.priority));
    insert_dates(&mut object, "created_at", gateway.created_at, locale);
    insert_dates(&mut object, "updated_at", gateway.updated_at, locale);
    Value::Object(object)
}

/// `FormatsPresentation::dateFields()`: ISO raw, absolute and relative companions.
fn insert_dates(
    object: &mut Map<String, Value>,
    key: &str,
    value: Option<laravel::time::Timestamp>,
    locale: &str,
) {
    let (iso, formatted, human) = date::pack(value, locale);
    object.insert(key.to_owned(), option(iso));
    object.insert(format!("{key}_formatted"), option(formatted));
    object.insert(format!("{key}_human"), option(human));
}

fn option<T: Into<Value>>(value: Option<T>) -> Value {
    value.map_or(Value::Null, Into::into)
}
