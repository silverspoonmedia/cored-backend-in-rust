//! `PaymentGatewayController`: the gateway admin CRUD (`/api/v1/payment-gateways`).
//!
//! Every route sits behind `auth:api` (no extra permission middleware on PHP; the controller
//! itself carries none). `{payment_gateway}` is an implicit route-model binding without a
//! `whereUuid` constraint, so an unknown id answers `404 Data not found.` before the guard on
//! `show`, `update`, and `destroy`; `index` and `store` bind nothing, so the guard speaks first.
//!
//! `GET /payment-gateways` stays a flat `T[]` until the query carries `page`, `per_page`, or a
//! filled `search`; then it answers `{items, pagination}`. Row actions are attached after the
//! resource is rendered, exactly as `QueryRowActionAttacher::attach` zips them.

use laravel::http::{Request, Response};
use serde_json::{Map, Value};

use core_billing::payment_gateway::gateways::{requests, resources, row_action, service};
use core_platform::localization;
use core_platform::settings::Incoming;
use core_platform::support::envelope;
use core_platform::support::pagination;
use core_platform::support::row_action::QueryRowAction;

use crate::http::handlers::auth::guard_refusal;
use crate::http::handlers::navigation::locale;

/// `GET /api/v1/payment-gateways`: every gateway in priority order, flat or paged.
pub async fn index(request: Request) -> Response {
    if let Some(refusal) = guard(&request).await {
        return refusal;
    }
    let locale = locale(&request);
    let query = query_object(&request);

    let validated = match requests::IndexPaymentGateway::validate(&Incoming::Json(query), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let rows = match service::list().await {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };

    let mut presented: Vec<Value> = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut presented_row = resources::gateway(row, &locale);
        let actions: Vec<Value> = row_action::resolve(row, &locale)
            .iter()
            .map(QueryRowAction::to_array)
            .collect();
        if let Value::Object(object) = &mut presented_row {
            object.insert("actions".to_owned(), Value::Array(actions));
        }
        presented.push(presented_row);
    }

    if validated.wants_query_paging() {
        let page = pagination::paginate(&presented, &validated.list_query());

        return success(
            &locale,
            serde_json::json!({ "items": page.rows, "pagination": page.meta() }),
            "api/payments.gateways.list",
        );
    }

    success(&locale, Value::Array(presented), "api/payments.gateways.list")
}

/// `GET /api/v1/payment-gateways/{payment_gateway}`: the binding, then the guard.
pub async fn show(request: Request) -> Response {
    let locale = locale(&request);
    let Some(id) = route_param(&request, "payment_gateway") else {
        return not_found(&locale);
    };

    let row = match service::get(id).await {
        Ok(row) => row,
        Err(error) => return binding_error(error, &locale),
    };

    if let Some(refusal) = guard(&request).await {
        return refusal;
    }

    success(&locale, resources::gateway(&row, &locale), "api/payments.gateways.show")
}

/// `POST /api/v1/payment-gateways`: validate and insert.
pub async fn store(request: Request) -> Response {
    if let Some(refusal) = guard(&request).await {
        return refusal;
    }
    let locale = locale(&request);

    let body = match crate::http::handlers::navigation::body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };

    let validated = match requests::StorePaymentGateway::validate(&Incoming::Json(body), &locale).await {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    match service::create(validated).await {
        Ok(row) => created(&locale, resources::gateway(&row, &locale), "api/payments.gateways.created"),
        Err(error) => server_error(error),
    }
}

/// `PUT|PATCH /api/v1/payment-gateways/{payment_gateway}`: binding, guard, validate, patch.
pub async fn update(request: Request) -> Response {
    let locale = locale(&request);
    let Some(id) = route_param(&request, "payment_gateway") else {
        return not_found(&locale);
    };

    if let Err(error) = service::get(id).await {
        return binding_error(error, &locale);
    }

    if let Some(refusal) = guard(&request).await {
        return refusal;
    }

    let body = match crate::http::handlers::navigation::body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };

    let validated = match requests::UpdatePaymentGateway::validate(&Incoming::Json(body), &locale, id).await {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    match service::update(id, validated).await {
        Ok(row) => success(&locale, resources::gateway(&row, &locale), "api/payments.gateways.updated"),
        Err(error) => binding_error(error, &locale),
    }
}

/// `DELETE /api/v1/payment-gateways/{payment_gateway}`: binding, guard, delete.
pub async fn destroy(request: Request) -> Response {
    let locale = locale(&request);
    let Some(id) = route_param(&request, "payment_gateway") else {
        return not_found(&locale);
    };

    if let Err(error) = service::get(id).await {
        return binding_error(error, &locale);
    }

    if let Some(refusal) = guard(&request).await {
        return refusal;
    }

    match service::delete(id).await {
        Ok(()) => success(&locale, Value::Null, "api/payments.gateways.deleted"),
        Err(error) => binding_error(error, &locale),
    }
}

/// `auth:api`, in PHP's order.
async fn guard(request: &Request) -> Option<Response> {
    guard_refusal(request)
}

fn route_param<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request.current_route().and_then(|route| route.param(name))
}

fn query_object(request: &Request) -> Value {
    let mut object = Map::new();

    for (key, value) in form_pairs(request.uri().query().unwrap_or_default()) {
        object.insert(key, Value::String(value));
    }

    Value::Object(object)
}

fn form_pairs(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            (urldecode(key), urldecode(value))
        })
        .collect()
}

fn urldecode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => match u8::from_str_radix(&text[index + 1..index + 3], 16) {
                Ok(byte) => {
                    out.push(byte);
                    index += 3;
                }
                Err(_) => {
                    out.push(bytes[index]);
                    index += 1;
                }
            },
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

fn not_found(locale: &str) -> Response {
    envelope::error(localization::get(locale, "api/common.data_not_found"), 404, None)
}

fn binding_error(error: laravel::Error, locale: &str) -> Response {
    if error.status().is_server_error() {
        return server_error(error);
    }

    not_found(locale)
}

fn success(locale: &str, data: Value, key: &str) -> Response {
    envelope::success(Some(data), Some(localization::get(locale, key)), 200)
}

fn created(locale: &str, data: Value, key: &str) -> Response {
    envelope::success(Some(data), Some(localization::get(locale, key)), 201)
}

fn server_error(error: laravel::Error) -> Response {
    envelope::error(error.to_string(), 500, None)
}
