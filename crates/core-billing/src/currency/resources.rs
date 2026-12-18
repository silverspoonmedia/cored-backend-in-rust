//! `Http\Resources\CurrencyResource`: the six fields the admin list reads.

use serde_json::{Map, Value};

use crate::currency::model::Currency;

/// `toArray($request)`.
pub fn present(currency: &Currency) -> Value {
    let mut object = Map::new();
    object.insert("code".to_owned(), Value::String(currency.code.clone()));
    object.insert("name".to_owned(), Value::String(currency.name.clone()));
    object.insert("symbol".to_owned(), option(currency.symbol.clone()));
    object.insert("decimal_places".to_owned(), Value::from(currency.decimal_places));
    object.insert("is_active".to_owned(), Value::Bool(currency.is_active));
    object.insert("is_settlement".to_owned(), Value::Bool(currency.is_settlement));

    Value::Object(object)
}

fn option(value: Option<String>) -> Value {
    value.map_or(Value::Null, Value::String)
}
