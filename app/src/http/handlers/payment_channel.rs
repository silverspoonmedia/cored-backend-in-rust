//! `PaymentChannelController` and `PaymentChannelRouteController`: the channel list (buyer or
//! admin), the single-channel read, the two activation switches, and the routing-policy sync.
//!
//! PHP's order is the whole contract here, and it is not the invoice order:
//!
//! | Route | Order |
//! | --- | --- |
//! | `GET /payment-channels` | `auth:api` → `permission:view invoice` → `authorize()` (`scope=admin` needs `manage payment gateway`) → `rules()` |
//! | `GET /payment-channels/{code}` | guard → permission → handler (`404 Payment channel not found.`) |
//! | `PUT /payment-channels/{code}` | guard → permission → `rules()` → `firstOrFail()` |
//! | `PUT /payment-channel-routes/{route}` | `whereUuid` → guard → permission → `rules()` + the policy hook → `findOrFail()` |
//! | `POST /payment-channels/sync-policy` | guard → permission → sync |
//!
//! `{route}` is a plain `string` the controller looks up itself, so nothing binds before the
//! guard: a non-uuid segment never matches the route (`404 Resource not found.`), but a uuid
//! that is not a row answers the credential first (`401`) and the model only after the rules
//! (`404 Data not found.`). `{code}` is never bound either, so a guest on
//! `PUT /payment-channels/va_bca` gets `401`, not `404`.
//!
//! Two different 403s travel here: the `permission:` middleware answers
//! `api/common.unauthorized` from the route group, while the request's own `authorize()` throws
//! the framework's `AuthorizationException`, whose sentence the envelope prints verbatim.

use laravel::http::{Request, Response};
use serde_json::{Map, Value};

use core_billing::payment_gateway::channels::{requests, resources, service};
use core_billing::payment_gateway::routing::RoutingPolicyLoader;
use core_platform::identity::rbac_database::DatabaseRbac;
use core_platform::identity::role::RoleService;
use core_platform::localization;
use core_platform::settings::Incoming;
use core_platform::support::envelope;

use crate::http::handlers::auth::guard_refusal;
use crate::http::handlers::navigation::locale;
use crate::http::middleware::optional_authenticate::ApiViewer;

const VIEW_INVOICE: &str = "view invoice";
const MANAGE_PAYMENT_GATEWAY: &str = "manage payment gateway";
const DEFAULT_CURRENCY: &str = "IDR";

/// `GET /api/v1/payment-channels`: the buyer list, or the admin list with `scope=admin`.
pub async fn index(request: Request) -> Response {
    if let Some(refusal) = guard(request_viewer(&request).as_deref(), &request, VIEW_INVOICE).await {
        return refusal;
    }

    let locale = locale(&request);
    let query = query_object(&request);

    // `IndexPaymentChannelRequest::authorize()` reads the **raw** input and runs before
    // `rules()`, so `scope=admin&subtotal=abc` is a 403 for a caller without the second
    // permission, never the 422 the rules would answer. The message is the framework's own
    // `AuthorizationException` sentence, which the envelope prints untranslated.
    if query.get("scope").and_then(Value::as_str) == Some(requests::ADMIN_SCOPE)
        && !permission(request_viewer(&request).as_deref(), MANAGE_PAYMENT_GATEWAY).await
    {
        return forbidden_action();
    }

    let validated = match requests::IndexPaymentChannel::validate(&Incoming::Json(query), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let policy = match load_policy() {
        Ok(policy) => policy,
        Err(response) => return response,
    };
    let credentials = laravel::config().section::<crate::config::Payment>().credentials();

    let rows = if validated.wants_admin() {
        service::list_all().await
    } else {
        service::list_available(&policy, &credentials).await
    };

    let rows = match rows {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };

    let mut presented: Vec<Value> = Vec::with_capacity(rows.len());
    for row in &rows {
        let quote = match (validated.subtotal_value(), validated.wants_admin()) {
            // `listAvailable()` quotes only the buyer list; `listAll()` never sets the relation.
            (Some(subtotal), false) => quote_for(row, subtotal, &policy, &credentials, &locale).await,
            _ => None,
        };

        let route_rows = validated.wants_admin().then_some(row.routes.as_slice());
        presented.push(resources::channel(&row.channel, route_rows, quote));
    }

    success(&locale, Value::Array(presented), "api/payments.channels.list")
}

/// `GET /api/v1/payment-channels/{code}`: the buyer read, `404` when the channel is not payable.
pub async fn show(request: Request) -> Response {
    if let Some(refusal) = guard(request_viewer(&request).as_deref(), &request, VIEW_INVOICE).await {
        return refusal;
    }

    let locale = locale(&request);
    let Some(code) = route_param(&request, "code") else {
        return channel_not_found(&locale);
    };

    let policy = match load_policy() {
        Ok(policy) => policy,
        Err(response) => return response,
    };
    let credentials = laravel::config().section::<crate::config::Payment>().credentials();

    match service::get_by_code(code, &policy, &credentials).await {
        Ok(Some(row)) => success(&locale, resources::channel(&row.channel, None, None), "api/payments.channels.show"),
        Ok(None) => channel_not_found(&locale),
        Err(error) => server_error(error),
    }
}

/// `PUT /api/v1/payment-channels/{code}`: `is_active`, then the realtime pings.
pub async fn update(request: Request) -> Response {
    if let Some(refusal) = guard(request_viewer(&request).as_deref(), &request, MANAGE_PAYMENT_GATEWAY).await {
        return refusal;
    }

    let locale = locale(&request);
    let Some(code) = route_param(&request, "code") else {
        return not_found(&locale);
    };

    let body = match crate::http::handlers::navigation::body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let validated = match requests::UpdatePaymentChannel::validate(&Incoming::Json(body), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    // `firstOrFail()`: the code is not a route-model binding, so a miss here is PHP's `404`.
    match service::update(code, validated.is_active).await {
        Ok(channel) => success(&locale, resources::channel(&channel, None, None), "api/payments.channels.updated"),
        Err(error) => binding_or_server(error, &locale),
    }
}

/// `PUT /api/v1/payment-channel-routes/{route}`: the activation and the (unmanaged) priority.
pub async fn update_route(request: Request) -> Response {
    let locale = locale(&request);

    // `whereUuid('route')`: a segment that is not a uuid never matches the route.
    let Some(route_id) = route_param(&request, "route").filter(|id| is_uuid(id)) else {
        return resource_not_found(&locale);
    };

    // The controller takes a plain `string $route` — no implicit binding — so the middleware
    // and the request speak before the lookup: a guest is `401`, a caller without the
    // permission `403`, and only a request that passes both reaches the rules.
    if let Some(refusal) = guard(request_viewer(&request).as_deref(), &request, MANAGE_PAYMENT_GATEWAY).await {
        return refusal;
    }

    let body = match crate::http::handlers::navigation::body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };

    // `UpdatePaymentChannelRouteRequest::withValidator()`'s `after` hook: a lookup by id, and
    // only a row that is policy-managed refuses the edit. An id that is not a row adds nothing
    // here, so its `404` is the controller's `findOrFail()` below — after the rules.
    let is_policy_managed = match core_billing::payment_gateway::model::route(route_id).await {
        Ok(route) => route.is_some_and(|route| route.is_policy_managed),
        Err(error) => return server_error(error),
    };

    let validated = match requests::UpdatePaymentChannelRoute::validate(
        &Incoming::Json(body),
        &locale,
        is_policy_managed,
    ) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    match service::update_route(route_id, validated.is_active, validated.priority).await {
        Ok(row) => success(&locale, resources::route(&row), "api/payments.channels.route_updated"),
        Err(error) => binding_or_server(error, &locale),
    }
}

/// `POST /api/v1/payment-channels/sync-policy`: the materializer, non-dry.
pub async fn sync_policy(request: Request) -> Response {
    if let Some(refusal) = guard(request_viewer(&request).as_deref(), &request, MANAGE_PAYMENT_GATEWAY).await {
        return refusal;
    }

    let locale = locale(&request);
    let policy = match load_policy() {
        Ok(policy) => policy,
        Err(response) => return response,
    };

    match core_billing::payment_gateway::materializer::sync(&policy, false).await {
        Ok(stats) => {
            let message = localization::get_with(&locale, "web/payments.channels.sync_policy_done", &[
                (":channels", stats.channels.to_string()),
                (":routes", stats.routes.to_string()),
            ]);

            envelope::success(
                Some(serde_json::json!({
                    "channels": stats.channels,
                    "routes": stats.routes,
                    "skipped": stats.skipped,
                })),
                Some(message),
                200,
            )
        }
        Err(error) => server_error(error),
    }
}

/// `listAvailable()->each(... quoteForChannel ...)`.
async fn quote_for(
    row: &core_billing::payment_gateway::channels::ChannelRow,
    subtotal: f64,
    policy: &core_billing::payment_gateway::routing::RoutingPolicy,
    credentials: &core_billing::payment_gateway::channels::GatewayCredentials,
    locale: &str,
) -> Option<Value> {
    let resolver = core_billing::payment_gateway::channels::resolver::Resolver { policy, credentials };
    let winner = resolver.winner(&row.channel, &row.routes)?;

    resources::quote(&winner, subtotal, DEFAULT_CURRENCY, locale)
}

/// `config('payment-routing.policy_path')` resolved to the crate's shipped copy.
fn load_policy() -> Result<core_billing::payment_gateway::routing::RoutingPolicy, Response> {
    RoutingPolicyLoader::load(&core_billing::payment_gateway::default_policy_path())
        .map_err(|error| envelope::error(error.to_string(), 500, None))
}

fn request_viewer(request: &Request) -> Option<String> {
    request.extension::<ApiViewer>().and_then(|viewer| viewer.0.id.clone())
}

/// `auth:api` then `permission:{permission}`, in PHP's order.
async fn guard(actor: Option<&str>, request: &Request, permission_name: &str) -> Option<Response> {
    if let Some(refusal) = guard_refusal(request) {
        return Some(refusal);
    }

    let Some(actor) = actor else {
        return Some(unauthorized(&locale(request)));
    };

    (!permission(Some(actor), permission_name).await).then(|| unauthorized(&locale(request)))
}

/// `$user?->can($permission)`, `false` for a guest.
async fn permission(actor: Option<&str>, name: &str) -> bool {
    let Some(actor) = actor else {
        return false;
    };

    RoleService::new(DatabaseRbac)
        .can(actor, name)
        .await
        .unwrap_or(false)
}

fn route_param<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request.current_route().and_then(|route| route.param(name))
}

fn query_object(request: &Request) -> Value {
    let mut object = Map::new();

    for (key, value) in form_pairs(request.uri().query().unwrap_or_default()) {
        // `ConvertEmptyStringsToNull`: `?scope=` reaches the rules as a null, which fails
        // `string` **and** `in`, two messages on one field.
        let value = if value.is_empty() {
            Value::Null
        } else {
            Value::String(value)
        };
        object.insert(key, value);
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

fn unauthorized(locale: &str) -> Response {
    envelope::error(localization::get(locale, "api/common.unauthorized"), 403, None)
}

/// The sentence `AuthorizationException` carries, verbatim and never translated: the framework
/// sets it as a literal English message on the exception and the envelope prints
/// `$e->getMessage()` before it ever reaches `__()`. A localised body would be a divergence —
/// the oracle answers this one in English under `X-SPA-Locale: id` too.
fn forbidden_action() -> Response {
    envelope::error("This action is unauthorized.".to_owned(), 403, None)
}

fn not_found(locale: &str) -> Response {
    envelope::error(localization::get(locale, "api/common.data_not_found"), 404, None)
}

fn channel_not_found(locale: &str) -> Response {
    envelope::error(localization::get(locale, "api/payments.channels.not_found"), 404, None)
}

/// The router's own miss: a route parameter that fails its pattern never matches a route.
fn resource_not_found(locale: &str) -> Response {
    envelope::error(localization::get(locale, "api/common.resource_not_found"), 404, None)
}

/// `findOrFail()`: the binding's `404`, every other failure the `500` the framework reports.
fn binding_or_server(error: laravel::Error, locale: &str) -> Response {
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
