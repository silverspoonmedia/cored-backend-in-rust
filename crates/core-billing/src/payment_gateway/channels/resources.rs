//! `Http\Resources\{PaymentChannelResource,PaymentChannelRouteResource}`.
//!
//! The channel row is the nine flat columns; the admin's `scope=admin` read appends `routes`
//! only when the relation was loaded, and a `subtotal` quote merges its estimation fields on
//! top. A route carries the gateway it points at, its `H+{n}` settlement label, and the fee
//! label `PaymentChannelFeeCalculator::formatFeeLabel()` prints.

use serde_json::{Map, Value};

use crate::payment_gateway::channels::{RouteRow, fee_service};
use crate::payment_gateway::model::{PaymentChannel, PaymentChannelRoute, PaymentGateway};
use crate::payment_gateway::routing::{PaymentChannelFeeCalculator, RouteFee};

/// `PaymentChannelResource::toArray()`: `routes` only for the admin scope, then the quote.
pub fn channel(channel: &PaymentChannel, route_rows: Option<&[RouteRow]>, quote: Option<Value>) -> Value {
    let mut object = Map::new();

    object.insert("code".to_owned(), Value::String(channel.code.clone()));
    object.insert("display_name".to_owned(), Value::String(channel.display_name.clone()));
    object.insert("kind".to_owned(), Value::String(channel.kind.as_str().to_owned()));
    object.insert("is_active".to_owned(), Value::Bool(channel.is_active));
    object.insert("sort_order".to_owned(), Value::from(channel.sort_order));
    object.insert("cheap_alt_code".to_owned(), option(channel.cheap_alt_code.clone()));
    object.insert("routing_type".to_owned(), Value::String(channel.routing_type.as_str().to_owned()));
    object.insert("policy_key".to_owned(), option(channel.policy_key.clone()));

    if let Some(rows) = route_rows {
        let routes: Vec<Value> = rows.iter().map(route).collect();
        object.insert("routes".to_owned(), Value::Array(routes));
    }

    if let Some(Value::Object(extra)) = quote {
        for (key, value) in extra {
            object.insert(key, value);
        }
    }

    Value::Object(object)
}

/// `PaymentChannelRouteResource::toArray()`.
pub fn route(row: &RouteRow) -> Value {
    let route = &row.route;
    let mut object = Map::new();

    object.insert("id".to_owned(), Value::String(route.id.clone()));
    object.insert(
        "gateway".to_owned(),
        match row.gateway.as_ref() {
            Some(gateway) => gateway_pair(gateway),
            None => Value::Null,
        },
    );
    object.insert(
        "provider_payment_type".to_owned(),
        Value::String(route.provider_payment_type.clone()),
    );
    object.insert(
        "provider_payment_channel".to_owned(),
        option(route.provider_payment_channel.clone()),
    );
    object.insert("priority".to_owned(), Value::from(route.priority));
    object.insert("route_role".to_owned(), Value::String(route.route_role.as_str().to_owned()));
    object.insert("settlement_days".to_owned(), Value::from(route.settlement_days));
    object.insert(
        "settlement_label".to_owned(),
        option(settlement_label(route)),
    );
    object.insert("fee_flat".to_owned(), option(route.fee_flat));
    object.insert("fee_percent".to_owned(), route.fee_percent.map_or(Value::Null, number));
    object.insert("fee_label".to_owned(), Value::String(fee_label(route)));
    object.insert("fee_vat_inclusive".to_owned(), Value::Bool(route.fee_vat_inclusive));
    object.insert("policy_tag".to_owned(), option(route.policy_tag.clone()));
    object.insert("is_policy_managed".to_owned(), Value::Bool(route.is_policy_managed));
    object.insert("is_active".to_owned(), Value::Bool(route.is_active));

    Value::Object(object)
}

/// The three gateway keys every route and snapshot resource nests.
fn gateway_pair(gateway: &PaymentGateway) -> Value {
    let mut object = Map::new();

    object.insert("id".to_owned(), Value::String(gateway.id.clone()));
    object.insert("name".to_owned(), Value::String(gateway.name.clone()));
    object.insert("display_name".to_owned(), Value::String(gateway.display_name.clone()));

    Value::Object(object)
}

/// `'H+'.$settlement_days`, `null` when the column is (never, but the resource guards it).
fn settlement_label(route: &PaymentChannelRoute) -> Option<String> {
    Some(format!("H+{}", route.settlement_days))
}

/// `PaymentChannelFeeCalculator::formatFeeLabel($route)`.
pub fn fee_label(route: &PaymentChannelRoute) -> String {
    PaymentChannelFeeCalculator::format_fee_label(RouteFee {
        fee_flat: route.fee_flat,
        fee_percent: route.fee_percent,
    })
}

/// The quote fields `InvoiceChannelFeeService::quoteForChannel()` merges onto the channel.
///
/// The percent basis sentence is the only localized piece; the two `_formatted` companions come
/// from `MoneyPresenter::formatted()` in the request's locale.
pub fn quote(
    route: &RouteRow,
    subtotal: f64,
    currency: &str,
    locale: &str,
) -> Option<Value> {
    let fee = fee_service::estimate(&route.route, subtotal, currency);
    let total = subtotal + fee;
    let label = fee_label(&route.route);

    let mut object = Map::new();
    object.insert("estimated_channel_fee".to_owned(), number(fee));
    object.insert(
        "estimated_channel_fee_formatted".to_owned(),
        option(core_platform::support::presentation::money::formatted(
            Some(&Value::from(fee)),
            Some(currency),
            locale,
        )),
    );
    object.insert("estimated_customer_total".to_owned(), number(total));
    object.insert(
        "estimated_customer_total_formatted".to_owned(),
        option(core_platform::support::presentation::money::formatted(
            Some(&Value::from(total)),
            Some(currency),
            locale,
        )),
    );
    object.insert("fee_label".to_owned(), Value::String(label.clone()));
    object.insert(
        "fee_flat".to_owned(),
        option(route.route.fee_flat),
    );
    object.insert("fee_percent".to_owned(), option(route.route.fee_percent));
    object.insert(
        "gateway_name".to_owned(),
        match route.gateway.as_ref() {
            Some(gateway) => Value::String(gateway.name.clone()),
            None => Value::Null,
        },
    );
    object.insert(
        "route_role".to_owned(),
        Value::String(route.route.route_role.as_str().to_owned()),
    );

    for (key, value) in fee_service::fee_basis_from_route(Some(&route.route), locale) {
        object.insert(key, value);
    }

    Some(Value::Object(object))
}

fn option<T: Into<Value>>(value: Option<T>) -> Value {
    value.map_or(Value::Null, Into::into)
}

/// A `float` PHP would print as a whole number: `json_encode(3500.0)` writes `3500`, so the
/// port does too. Only a value with a real fraction keeps its decimal point.
pub fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_992.0 {
        return Value::from(value as i64);
    }

    Value::from(value)
}
