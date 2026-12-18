//! `SubscriptionController`: the gateway subscription mirror's list, read, create, update, and
//! delete.
//!
//! Every route sits behind `auth:api` plus a permission and declares `whereUuid('subscription')`.
//! PHP's implicit route-model binding resolves the row **before** the guard, so:
//!
//! | Route | Order |
//! | --- | --- |
//! | `GET /subscriptions` | `auth:api` → `permission:view subscription` → `rules()` |
//! | `GET /subscriptions/{subscription}` | `whereUuid` → binding (`findOrFail`) → guard → permission |
//! | `POST /subscriptions` | `auth:api` → `permission:manage subscription` → `rules()` |
//! | `PUT|PATCH /subscriptions/{subscription}` | `whereUuid` → binding → guard → permission → `rules()` |
//! | `DELETE /subscriptions/{subscription}` | `whereUuid` → binding → guard → permission |
//!
//! A non-uuid segment never matches the route (`404 Resource not found.`); a uuid that is not a
//! row is the binding's `404 Data not found.` — both before the credential is read. Only the
//! `index` and `store` routes bind nothing, so their guard speaks first.
//!
//! `GET /subscriptions` stays a flat `T[]` until the query carries `page`, `per_page`, or a
//! filled `search`; then it answers `{items, pagination}`. Row actions are attached after the
//! resource is rendered, exactly as `QueryRowActionAttacher::attach` zips them.

use laravel::http::{Request, Response};
use serde_json::{Map, Value};

use core_billing::payment_gateway::subscriptions::{requests, row_action, service};
use core_platform::identity::rbac_database::DatabaseRbac;
use core_platform::identity::role::RoleService;
use core_platform::localization;
use core_platform::settings::Incoming;
use core_platform::support::envelope;
use core_platform::support::pagination;
use core_platform::support::row_action::QueryRowAction;

use crate::http::handlers::auth::guard_refusal;
use crate::http::handlers::navigation::locale;
use crate::http::middleware::optional_authenticate::ApiViewer;

const VIEW_SUBSCRIPTION: &str = "view subscription";
const MANAGE_SUBSCRIPTION: &str = "manage subscription";

/// `GET /api/v1/subscriptions`: the whole list, newest first, flat or paged.
pub async fn index(request: Request) -> Response {
    if let Some(refusal) = guard(&request, VIEW_SUBSCRIPTION).await {
        return refusal;
    }
    let locale = locale(&request);
    let query = query_object(&request);

    let validated = match requests::IndexSubscription::validate(&Incoming::Json(query), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let rows = match service::list().await {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };

    let mut presented: Vec<Value> = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut presented_row = service::presented_row(row, &locale);
        let actions: Vec<Value> = row_action::resolve(&row.subscription, &locale)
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
            "api/payments.subscriptions.list",
        );
    }

    success(&locale, Value::Array(presented), "api/payments.subscriptions.list")
}

/// `GET /api/v1/subscriptions/{subscription}`: one subscription with its invoice relation.
pub async fn show(request: Request) -> Response {
    let locale = locale(&request);

    // `whereUuid('subscription')`: a segment that is not a uuid never matches the route.
    let Some(id) = route_param(&request, "subscription").filter(|id| is_uuid(id)) else {
        return resource_not_found(&locale);
    };

    // The implicit binding answers before the guard: an unknown uuid is `404 Data not found.`
    let bound = match service::get(id).await {
        Ok(bound) => bound,
        Err(error) => return binding_error(error, &locale),
    };

    if let Some(refusal) = guard(&request, VIEW_SUBSCRIPTION).await {
        return refusal;
    }

    success(
        &locale,
        bound.presented(&locale),
        "api/payments.subscriptions.show",
    )
}

/// `POST /api/v1/subscriptions`: create the mirror and its pending invoice.
pub async fn store(request: Request) -> Response {
    if let Some(refusal) = guard(&request, MANAGE_SUBSCRIPTION).await {
        return refusal;
    }
    let locale = locale(&request);

    let body = match crate::http::handlers::navigation::body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };

    let input = match requests::StoreSubscription::validate(&Incoming::Json(body), &locale) {
        Ok(input) => input,
        Err(errors) => return errors.into_response(&locale),
    };

    match service::create(input).await {
        Ok(bound) => created(
            &locale,
            bound.presented(&locale),
            "api/payments.subscriptions.created",
        ),
        Err(error) => error_response(error, &locale),
    }
}

/// `PUT|PATCH /api/v1/subscriptions/{subscription}`: patch the row and answer it fresh.
pub async fn update(request: Request) -> Response {
    let locale = locale(&request);

    let Some(id) = route_param(&request, "subscription").filter(|id| is_uuid(id)) else {
        return resource_not_found(&locale);
    };

    if let Err(error) = service::get(id).await {
        return binding_error(error, &locale);
    }

    if let Some(refusal) = guard(&request, MANAGE_SUBSCRIPTION).await {
        return refusal;
    }

    let body = match crate::http::handlers::navigation::body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };

    let input = match requests::UpdateSubscription::validate(&Incoming::Json(body), &locale) {
        Ok(input) => input,
        Err(errors) => return errors.into_response(&locale),
    };

    match service::update(id, input).await {
        Ok(bound) => success(
            &locale,
            bound.presented(&locale),
            "api/payments.subscriptions.updated",
        ),
        Err(error) => error_response(error, &locale),
    }
}

/// `DELETE /api/v1/subscriptions/{subscription}`: drop the pending invoice, then the row.
pub async fn destroy(request: Request) -> Response {
    let locale = locale(&request);

    let Some(id) = route_param(&request, "subscription").filter(|id| is_uuid(id)) else {
        return resource_not_found(&locale);
    };

    if let Err(error) = service::get(id).await {
        return binding_error(error, &locale);
    }

    if let Some(refusal) = guard(&request, MANAGE_SUBSCRIPTION).await {
        return refusal;
    }

    match service::delete(id).await {
        Ok(()) => success(&locale, Value::Null, "api/payments.subscriptions.deleted"),
        Err(error) => error_response(error, &locale),
    }
}

/// `auth:api` then `permission:{permission}`, in PHP's order.
async fn guard(request: &Request, permission_name: &str) -> Option<Response> {
    if let Some(refusal) = guard_refusal(request) {
        return Some(refusal);
    }

    let Some(actor) = request.extension::<ApiViewer>().and_then(|viewer| viewer.0.id.clone()) else {
        return Some(refusal(request));
    };

    (!can(&actor, permission_name).await).then(|| refusal(request))
}

async fn can(actor: &str, permission: &str) -> bool {
    RoleService::new(DatabaseRbac)
        .can(actor, permission)
        .await
        .unwrap_or(false)
}

fn route_param<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request.current_route().and_then(|route| route.param(name))
}

/// Laravel's `whereUuid` pattern: eight hex, four, four, four, twelve, case-insensitive.
fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }

    bytes.iter().enumerate().all(|(index, byte)| match index {
        8 | 13 | 18 | 23 => *byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    })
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

fn refusal(request: &Request) -> Response {
    let locale = locale(request);
    envelope::error(localization::get(&locale, "api/common.unauthorized"), 403, None)
}

fn not_found(locale: &str) -> Response {
    envelope::error(localization::get(locale, "api/common.data_not_found"), 404, None)
}

/// The router's own miss: a route parameter that fails its pattern never matches a route.
fn resource_not_found(locale: &str) -> Response {
    envelope::error(localization::get(locale, "api/common.resource_not_found"), 404, None)
}

/// `findOrFail()`: the binding's `404`, every other failure the `500` the framework reports.
fn binding_error(error: laravel::Error, locale: &str) -> Response {
    if error.status().is_server_error() {
        return server_error(error);
    }

    not_found(locale)
}

/// A domain failure already carries its envelope status (404 binding, 500 generation).
fn error_response(error: laravel::Error, locale: &str) -> Response {
    let status = error.status();

    if status.is_server_error() {
        return envelope::error(error.to_string(), 500, None);
    }

    if status.as_u16() == 404 {
        return not_found(locale);
    }

    envelope::error(error.to_string(), status.as_u16(), None)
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
