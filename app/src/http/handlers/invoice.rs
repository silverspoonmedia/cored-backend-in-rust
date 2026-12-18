//! `InvoiceController` and `PaymentIncomeController`: the invoice list, its CSV download, the
//! single-invoice read, and the finance overview with its drill-down.
//!
//! Every route sits behind `auth:api` plus `permission:view invoice`. PHP's `{invoice}` is an
//! implicit route-model binding, so the row resolves **before** the guard: a path that is not a
//! uuid never matches (`Resource not found.`), a uuid that is not a row is the binding's
//! `Data not found.`, and only an invoice that bound asks the credential and the permission.
//! The export and the two income reads bind nothing, so the guard speaks first.
//!
//! `GET /invoices` stays a flat `T[]` until the query carries `page`, `per_page`, or a filled
//! `search`; then it answers `{items, pagination}`. The row actions are attached after the
//! resource is rendered, exactly as `QueryRowActionAttacher::attach` zips them.

use laravel::http::{Download, IntoResponse, Request, Response};
use serde_json::{Map, Value};

use core_billing::payment_gateway::invoices::{
    analytics, authorizer, checkout_service, csv_export, requests, resources, row_action, service,
    session,
};
use core_billing::payment_gateway::channels::{resources as channel_resources, service as channel_service};
use core_billing::payment_gateway::routing::RoutingPolicyLoader;
use core_platform::identity::rbac_database::DatabaseRbac;
use core_platform::identity::role::RoleService;
use core_platform::localization;
use core_platform::settings::{setting_config, CachedSettingsStore, DatabaseSettingsTable, Incoming};
use core_platform::support::envelope;
use core_platform::support::pagination;
use core_platform::support::row_action::QueryRowAction;

use crate::http::handlers::auth::guard_refusal;
use crate::http::handlers::navigation::locale;
use crate::http::middleware::optional_authenticate::ApiViewer;

const VIEW_INVOICE: &str = "view invoice";
const INITIATE_PAYMENT: &str = "initiate payment";
const DEFAULT_MAX_QUANTITY: i64 = 99;

/// `GET /api/v1/invoices`: the whole list, newest first, flat or paged.
pub async fn index(request: Request) -> Response {
    if let Some(refusal) = guard(&request).await {
        return refusal;
    }
    let locale = locale(&request);
    let query = query_object(&request);

    let validated = match requests::IndexInvoice::validate(&Incoming::Json(query.clone()), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let rows = match service::list().await {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };

    let mut presented: Vec<Value> = Vec::with_capacity(rows.len());
    for row in &rows {
        let checkout_session = session::resolve(Some(&row.invoice.id), &locale).await;
        let mut relations = row.relations();
        relations.checkout_session = checkout_session;

        let mut presented_row = resources::invoice(&row.invoice, &relations, &locale, true);
        let actions: Vec<Value> = row_action::resolve(&row.invoice, &locale)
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
            "api/payments.invoices.list",
        );
    }

    success(&locale, Value::Array(presented), "api/payments.invoices.list")
}

/// `GET /api/v1/invoices/export`: the finance download, `text/csv; charset=UTF-8`.
pub async fn export(request: Request) -> Response {
    if let Some(refusal) = guard(&request).await {
        return refusal;
    }
    let locale = locale(&request);

    let validated = match requests::ExportInvoice::validate(&Incoming::Json(query_object(&request)), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    match csv_export::stream(&validated).await {
        Ok((filename, body)) => IntoResponse::into_response(
            Download::new(filename, body).content_type("text/csv; charset=UTF-8"),
        ),
        Err(error) => server_error(error),
    }
}

/// `GET /api/v1/invoices/{invoice}`: one invoice, with the relations the resource reads.
pub async fn show(request: Request) -> Response {
    let locale = locale(&request);

    // `whereUuid('invoice')`: a segment that is not a uuid never matches the route.
    let Some(id) = route_param(&request, "invoice").filter(|id| is_uuid(id)) else {
        return resource_not_found(&locale);
    };

    // The implicit binding answers before the guard: an unknown uuid is `404 Data not found.`
    let row = match service::get(id).await {
        Ok(row) => row,
        Err(error) => return binding_error(error, &locale),
    };

    if let Some(refusal) = guard(&request).await {
        return refusal;
    }

    let checkout_session = session::resolve(Some(&row.invoice.id), &locale).await;
    let mut relations = row.relations();
    relations.checkout_session = checkout_session;

    success(
        &locale,
        resources::invoice(&row.invoice, &relations, &locale, true),
        "api/payments.invoices.show",
    )
}

/// `GET /api/v1/invoices/{invoice}/checkout-channels`: buyer channels available for this invoice.
///
/// PHP binds `{invoice}` before `auth:api`, so a non-uuid is the router's `404` and an unknown
/// uuid is the binding's `404 Data not found.` before the guard. Behind the guard,
/// `InvoiceCheckoutChannelsRequest::authorize()` asks `canSubscribe($user, $invoice)` — staff with
/// `view invoice` or the invoiceable's owner. An invoice not `pending`/`challenge` is `422`, and
/// the channels are the resolver's viable list quoted against the invoice subtotal.
pub async fn checkout_channels(request: Request) -> Response {
    let locale = locale(&request);

    let Some(id) = route_param(&request, "invoice").filter(|id| is_uuid(id)) else {
        return resource_not_found(&locale);
    };
    let row = match service::get(id).await {
        Ok(row) => row,
        Err(error) => return binding_error(error, &locale),
    };

    if let Some(refusal) = guard_refusal(&request) {
        return refusal;
    }

    let Some(actor) = request_viewer(&request) else {
        return refusal(&request);
    };

    if !authorizer::can_subscribe(&actor, &row.invoice).await {
        return forbidden_action();
    }

    if !matches!(row.invoice.status.as_str(), "pending" | "challenge") {
        return envelope::error(
            localization::get(&locale, "api/payments.invoices.checkout_channels_not_payable"),
            422,
            None,
        );
    }

    let policy = match load_policy() {
        Ok(policy) => policy,
        Err(response) => return response,
    };
    let credentials = laravel::config().section::<crate::config::Payment>().credentials();

    let quoted = match channel_service::list_available_with_quotes(
        row.invoice.subtotal,
        &policy,
        &credentials,
        &locale,
    )
    .await
    {
        Ok(quoted) => quoted,
        Err(error) => return server_error(error),
    };

    let data: Vec<Value> = quoted
        .iter()
        .map(|(channel, quote)| channel_resources::channel(&channel.channel, None, quote.clone()))
        .collect();

    success(&locale, Value::Array(data), "api/payments.invoices.checkout_channels")
}

/// `POST /api/v1/invoices/{invoice}/channel-checkout`: create a provider payment session.
///
/// `{invoice}` binds before the guard (`whereUuid` + `findOrFail`). The route's middleware is
/// `auth:api` plus `permission:initiate payment`; `InvoiceChannelCheckoutRequest::authorize()`
/// returns `true`, so no `canSubscribe` check runs here. The body rules run before the checkout
/// service: `channel_code` must exist in `payment_channels`, `quantity` is bounded by
/// `service.purchase.max_quantity`, and `buyer.*` are required only when `buyer` is present.
pub async fn channel_checkout(request: Request) -> Response {
    let locale = locale(&request);

    let Some(id) = route_param(&request, "invoice").filter(|id| is_uuid(id)) else {
        return resource_not_found(&locale);
    };
    let row = match service::get(id).await {
        Ok(row) => row,
        Err(error) => return binding_error(error, &locale),
    };

    if let Some(refusal) = guard_refusal(&request) {
        return refusal;
    }
    let Some(actor) = request_viewer(&request) else {
        return refusal(&request);
    };
    if !can(&actor, INITIATE_PAYMENT).await {
        return refusal(&request);
    }

    let body = match crate::http::handlers::navigation::body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let max_quantity = purchase_max_quantity().await;

    let validated = match requests::InvoiceChannelCheckout::validate(
        &Incoming::Json(body),
        &locale,
        max_quantity,
    )
    .await
    {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let policy = match load_policy() {
        Ok(policy) => policy,
        Err(response) => return response,
    };
    let credentials = laravel::config().section::<crate::config::Payment>().credentials();

    let input = checkout_service::CheckoutInput {
        channel_code: validated.channel_code,
        quantity: validated.quantity,
        buyer: validated.buyer.map(|buyer| checkout_service::Buyer {
            name: buyer.name,
            email: buyer.email,
            phone: buyer.phone,
        }),
    };

    match checkout_service::checkout(
        &row.invoice,
        &input,
        Some(&actor),
        &policy,
        &credentials,
        &locale,
    )
    .await
    {
        Ok(checkout_service::CheckoutOutcome::Success {
            data,
            http,
            message_key,
        }) => envelope::success(Some(data), Some(localization::get(&locale, message_key)), http),
        Ok(checkout_service::CheckoutOutcome::Failure {
            message,
            http,
            snap_fallback_available,
            failed_routes,
            ..
        }) => {
            let data = snap_fallback_available.then(|| {
                serde_json::json!({
                    "snap_fallback_available": true,
                    "failed_routes": failed_routes,
                })
            });

            envelope::error(message, http, data)
        }
        Err(error) => server_error(error),
    }
}

/// `GET /api/v1/payments/income`: the overview, its three breakdowns and the daily series.
pub async fn income_overview(request: Request) -> Response {
    if let Some(refusal) = guard(&request).await {
        return refusal;
    }
    let locale = locale(&request);

    let validated = match requests::PaymentIncome::validate(&Incoming::Json(query_object(&request)), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    match analytics::overview(&validated.filters()).await {
        Ok(body) => success(&locale, body, "api/payments.income.overview"),
        Err(error) => server_error(error),
    }
}

/// `GET /api/v1/payments/income/invoices`: one page of the drill-down.
pub async fn income_invoices(request: Request) -> Response {
    if let Some(refusal) = guard(&request).await {
        return refusal;
    }
    let locale = locale(&request);
    let query = query_object(&request);

    let validated = match requests::PaymentIncome::validate(&Incoming::Json(query.clone()), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    // `Paginator::resolveCurrentPage()`: `(int) $request->input('page', 1)`, never below one.
    let page = query
        .get("page")
        .and_then(Value::as_str)
        .and_then(|page| page.trim().parse::<i64>().ok())
        .unwrap_or(1)
        .clamp(1, i64::from(u32::MAX)) as u32;

    let paginated = match analytics::invoices_paginated(
        &validated.filters(),
        validated.per_page_or_default(),
        page,
    )
    .await
    {
        Ok(paginated) => paginated,
        Err(error) => return server_error(error),
    };

    let items: Vec<Value> = paginated
        .rows
        .iter()
        .map(|row| {
            resources::payment_income_invoice(
                &row.invoice,
                &resources::IncomeInvoiceRelations {
                    gateway: row.gateway.as_ref(),
                    route_snapshot: row.route_snapshot.as_ref(),
                },
                &locale,
                &show_url(row),
            )
        })
        .collect();

    success(&locale, paginated.body(items), "api/payments.income.invoices")
}

/// `InvoiceWebDestination::showUrl()`: the purchase hub for a purchase-backed invoice, the
/// invoice screen otherwise, always on the SPA origin (`services.spa.url`, else `app.url`).
fn show_url(row: &service::InvoiceRow) -> String {
    let origin = spa_origin();

    if row.invoice.invoiceable_type == "service_purchase" {
        return format!("{origin}/apps/service-purchases/{}", row.invoice.invoiceable_id);
    }

    format!("{origin}/apps/invoices/{}", row.invoice.id)
}

/// `rtrim(config('services.spa.url'), '/') ?: rtrim(config('app.url'), '/')`.
///
/// `SPA_URL` stays one value even when it holds a comma-separated pair — the oracle appends it
/// unsplit, and the joined URL is the defect the parity run compares against.
fn spa_origin() -> String {
    let spa = std::env::var("SPA_URL").unwrap_or_default();
    let spa = spa.trim().trim_end_matches('/');

    if !spa.is_empty() {
        return spa.to_owned();
    }

    std::env::var("APP_URL")
        .unwrap_or_default()
        .trim()
        .trim_end_matches('/')
        .to_owned()
}

/// `auth:api` then `permission:view invoice`, in PHP's order.
async fn guard(request: &Request) -> Option<Response> {
    if let Some(refusal) = guard_refusal(request) {
        return Some(refusal);
    }

    let Some(actor) = request
        .extension::<ApiViewer>()
        .and_then(|viewer| viewer.0.id.clone())
    else {
        return Some(refusal(request));
    };

    (!can(&actor, VIEW_INVOICE).await).then(|| refusal(request))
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

fn success(locale: &str, data: Value, key: &str) -> Response {
    envelope::success(Some(data), Some(localization::get(locale, key)), 200)
}

fn server_error(error: laravel::Error) -> Response {
    envelope::error(error.to_string(), 500, None)
}

fn request_viewer(request: &Request) -> Option<String> {
    request.extension::<ApiViewer>().and_then(|viewer| viewer.0.id.clone())
}

/// `FormRequest::authorize()` false: the framework's `AuthorizationException` sentence, never
/// translated — PHP answers this literal under every locale.
fn forbidden_action() -> Response {
    envelope::error("This action is unauthorized.".to_owned(), 403, None)
}

fn load_policy() -> Result<core_billing::payment_gateway::routing::RoutingPolicy, Response> {
    RoutingPolicyLoader::load(&core_billing::payment_gateway::default_policy_path())
        .map_err(|error| envelope::error(error.to_string(), 500, None))
}

/// `max(1, (int) setting_config('service.purchase.max_quantity', 99))`.
async fn purchase_max_quantity() -> i64 {
    let store = CachedSettingsStore {
        table: DatabaseSettingsTable,
    };
    let value = setting_config(&store, "service.purchase.max_quantity", Some(Value::from(DEFAULT_MAX_QUANTITY)))
        .await
        .ok()
        .flatten()
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_f64().map(|number| number as i64))
                .or_else(|| value.as_str().and_then(|text| text.trim().parse::<i64>().ok()))
        })
        .unwrap_or(DEFAULT_MAX_QUANTITY);

    value.max(1)
}
