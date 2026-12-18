//! `ServiceController` and `ServicePurchaseController`: the catalog CRUD, its options, the
//! checkout entry, and the addon quantity edit.
//!
//! Every row is gated by `jwt.optional` (so a credential becomes the viewer the permission
//! checks read) and then the policy: `view service` to read, `manage service` to write,
//! `purchase service` or `initiate payment` to check out, and the buyer or staff to read a
//! purchase. `{service}` and `{purchase}` bind before the guard answers, so an unknown id is
//! PHP's `404` even to a guest.

use std::collections::BTreeMap;

use laravel::http::{IntoResponse, Request, Response};
use laravel::Error;

use core_billing::currency::exchange_rates::{self, ExchangeRateSettings, Conversion};
use core_billing::service::{
    catalog, checkout, enums, entitlements, fulfillment_service, model, quote, requests, resources,
    row_action,
};
use core_billing::service::model::{Service, ServicePurchase};
use core_platform::identity::rbac_database::DatabaseRbac;
use core_platform::identity::requests::FieldErrors;
use core_platform::identity::role::RoleService;
use core_platform::localization;
use core_platform::settings::Incoming;
use core_platform::support::envelope;
use core_platform::support::pagination::{self, ListQuery};
use core_platform::support::row_action::QueryRowAction;

use crate::http::handlers::auth::guard_refusal;
use crate::http::handlers::navigation::{body_object, locale};
use crate::http::middleware::optional_authenticate::ApiViewer;

/// `GET /api/v1/services`: the whole catalog in name order, or one page when the query asks for
/// paging (`page`, `per_page`, a filled `search`).
pub async fn index(request: Request) -> Response {
    let locale = locale(&request);
    let Some(actor) = actor(&request) else {
        return refusal(&request);
    };

    if !can(&actor, "view service").await {
        return refusal(&request);
    }

    let query = query_object(&request);
    if let Err(errors) = validate_paging(&query) {
        return errors.into_response(&locale);
    }

    let rows = match catalog::list().await {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };

    let manage = can(&actor, "manage service").await;
    let mut presented: Vec<serde_json::Value> = rows
        .iter()
        .map(|(service, prices)| resources::service(service, Some(prices), &locale))
        .collect();

    for (row, (service, _)) in presented.iter_mut().zip(rows.iter()) {
        let actions: Vec<serde_json::Value> = row_action::resolve(service, manage, &locale)
            .iter()
            .map(QueryRowAction::to_array)
            .collect();
        if let serde_json::Value::Object(object) = row {
            object.insert("actions".to_owned(), serde_json::Value::Array(actions));
        }
    }

    if wants_paging(&query) {
        let page = pagination::paginate(&presented, &list_query(&query));

        return success(
            &locale,
            serde_json::json!({ "items": page.rows, "pagination": page.meta() }),
            "api/services.list_success",
        );
    }

    success(&locale, serde_json::Value::Array(presented), "api/services.list_success")
}

/// `GET /api/v1/services/options`: the enum values the admin form reads.
pub async fn options(request: Request) -> Response {
    let locale = locale(&request);
    let Some(actor) = actor(&request) else {
        return refusal(&request);
    };

    if !can(&actor, "view service").await {
        return refusal(&request);
    }

    success(
        &locale,
        serde_json::json!({
            "billing_intervals": enums::values(&enums::BillingInterval::VALUES),
            "plan_kinds": enums::values(&enums::PlanKind::VALUES),
            "statuses": enums::values(&enums::ServiceStatus::VALUES),
            "purchase_max_quantity": checkout::DEFAULT_MAX_QUANTITY,
        }),
        "api/services.options_success",
    )
}

/// `GET /api/v1/services/{service}`.
pub async fn show(request: Request) -> Response {
    let locale = locale(&request);

    let Some(service) = bound_service(&request, &locale).await else {
        return not_found(&locale);
    };

    let Some(actor) = actor(&request) else {
        return refusal(&request);
    };

    if !can(&actor, "view service").await {
        return refusal(&request);
    }

    match catalog::get(&service.id).await {
        Ok((service, prices)) => success(
            &locale,
            resources::service(&service, Some(&prices), &locale),
            "api/services.show_success",
        ),
        Err(error) => error_response(error),
    }
}

/// `POST /api/v1/services`.
pub async fn store(request: Request) -> Response {
    let locale = locale(&request);
    let Some(actor) = actor(&request) else {
        return refusal(&request);
    };

    if !can(&actor, "manage service").await {
        return refusal(&request);
    }

    let body = match body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };

    let input = match requests::validate(&Incoming::Json(body), false) {
        Ok(input) => input,
        Err(errors) => return errors.into_response(&locale),
    };

    match catalog::create(input).await {
        Ok((service, prices)) => created(
            &locale,
            resources::service(&service, Some(&prices), &locale),
            "api/services.created",
        ),
        Err(error) => error_response(error),
    }
}

/// `PUT /api/v1/services/{service}`.
pub async fn update(request: Request) -> Response {
    let locale = locale(&request);

    let Some(service) = bound_service(&request, &locale).await else {
        return not_found(&locale);
    };

    let Some(actor) = actor(&request) else {
        return refusal(&request);
    };

    if !can(&actor, "manage service").await {
        return refusal(&request);
    }

    let body = match body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };

    let input = match requests::validate(&Incoming::Json(body), true) {
        Ok(input) => input,
        Err(errors) => return errors.into_response(&locale),
    };

    match catalog::update(&service.id, input).await {
        Ok((service, prices)) => success(
            &locale,
            resources::service(&service, Some(&prices), &locale),
            "api/services.updated",
        ),
        Err(error) => error_response(error),
    }
}

/// `DELETE /api/v1/services/{service}`: `data` is `null` on this route.
pub async fn destroy(request: Request) -> Response {
    let locale = locale(&request);

    let Some(service) = bound_service(&request, &locale).await else {
        return not_found(&locale);
    };

    let Some(actor) = actor(&request) else {
        return refusal(&request);
    };

    if !can(&actor, "manage service").await {
        return refusal(&request);
    }

    match catalog::delete(&service.id).await {
        Ok(()) => success(&locale, serde_json::Value::Null, "api/services.deleted"),
        Err(error) => error_response(error),
    }
}

/// `POST /api/v1/services/{service}/checkout`.
pub async fn checkout_service(request: Request) -> Response {
    let locale = locale(&request);

    let Some(service) = bound_service(&request, &locale).await else {
        return not_found(&locale);
    };

    let Some(actor) = actor(&request) else {
        return refusal(&request);
    };

    if !can(&actor, "purchase service").await && !can(&actor, "initiate payment").await {
        return refusal(&request);
    }

    let body = match body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };

    // `CheckoutServiceRequest`: `currency` required and size 3, `quantity` defaulting to one.
    let raw_currency = body.get("currency").and_then(|value| value.as_str()).unwrap_or_default();
    let quantity = body
        .get("quantity")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(1);
    let max_quantity = checkout::DEFAULT_MAX_QUANTITY;

    let mut field_errors: Vec<(String, Vec<String>)> = Vec::new();

    if raw_currency.trim().is_empty() {
        field_errors.push(("currency".to_owned(), vec![validation(&locale, "required", "currency")]));
    } else if raw_currency.trim().chars().count() != 3 {
        field_errors.push(("currency".to_owned(), vec![validation(&locale, "size_string", "currency").replace(":size", "3")]));
    }

    if quantity < 1 || quantity > max_quantity {
        field_errors.push((
            "quantity".to_owned(),
            vec![between(&locale, "quantity", 1, max_quantity)],
        ));
    }

    if !field_errors.is_empty() {
        return FieldErrors::from_pairs(field_errors).into_response(&locale);
    }

    match checkout::checkout(&service, &actor, raw_currency, quantity, max_quantity).await {
        Ok(result) => {
            let presented = purchase_resource(&result.purchase, &locale, false).await;
            created(&locale, presented, "api/services.checkout_success")
        }
        Err(error) => error_response(error),
    }
}

/// `GET /api/v1/service-purchases/{purchase}`.
pub async fn purchase_show(request: Request) -> Response {
    let locale = locale(&request);

    // `whereUuid('purchase')`: a segment that is not a uuid never matches the route, so the
    // router answers its own `404`.
    let Some(id) = route_param(&request, "purchase").filter(|id| is_uuid(id)) else {
        return resource_not_found(&locale);
    };

    // `ServiceCheckoutService::getPurchase()` runs inside the controller, so the guard speaks
    // first here: without a credential the answer is `401`, not the missing row's `404`.
    let Some(actor) = actor(&request) else {
        return refusal(&request);
    };

    let Ok(purchase) = checkout::get_purchase(id).await else {
        return not_found(&locale);
    };

    if !can_view_purchase(&actor, &purchase.user_id).await {
        return refusal(&request);
    }

    let staff = can(&actor, "view invoice").await;
    let presented = purchase_resource(&purchase, &locale, staff).await;

    success(&locale, presented, "api/services.purchase_show_success")
}

/// `PATCH /api/v1/service-purchases/{purchase}/quantity`.
pub async fn purchase_update_quantity(request: Request) -> Response {
    let locale = locale(&request);

    // `whereUuid('purchase')` answers a non-uuid segment as the router's `404`.
    let Some(id) = route_param(&request, "purchase").filter(|id| is_uuid(id)) else {
        return resource_not_found(&locale);
    };

    // `{purchase}` is an implicit route-model binding on this controller signature, so the row
    // must exist before the guard: an unknown uuid is `404` even without a credential.
    let Ok(purchase) = checkout::get_purchase(id).await else {
        return not_found(&locale);
    };

    let Some(actor) = actor(&request) else {
        return refusal(&request);
    };

    if !can_view_purchase(&actor, &purchase.user_id).await {
        return refusal(&request);
    }

    let body = match body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };

    let max_quantity = checkout::DEFAULT_MAX_QUANTITY;
    let quantity = body.get("quantity").and_then(serde_json::Value::as_i64);

    let Some(quantity) = quantity.filter(|quantity| (1..=max_quantity).contains(quantity)) else {
        let message = if body.get("quantity").is_none() {
            validation(&locale, "required", "quantity")
        } else {
            between(&locale, "quantity", 1, max_quantity)
        };

        return FieldErrors::from_pairs(vec![("quantity".to_owned(), vec![message])]).into_response(&locale);
    };

    // `ServicePurchaseQuantityService::updateQuantity()`: pending addon only, invoice collectable.
    if purchase.status != enums::PurchaseStatus::Pending {
        return service_error(&locale, "api/services.quantity_not_editable");
    }

    let service = match model::find(&purchase.service_id).await {
        Ok(Some(service)) if service.is_addon_plan() => service,
        Ok(_) => return service_error(&locale, "api/services.quantity_addon_only"),
        Err(error) => return server_error(error),
    };

    if let Err(error) = checkout::assert_addon_unit_purchase_allowed(&purchase.user_id).await {
        return error_response(error);
    }

    let currency = purchase.display_currency.trim().to_uppercase();
    let price = match model::price_for(&service.id, &currency).await {
        Ok(Some(price)) => price,
        Ok(None) => {
            let message = localization::get_with(
                &locale,
                "api/services.price_not_found",
                &[(":currency", currency.clone())],
            );
            return envelope::error(message, 422, None);
        }
        Err(error) => return server_error(error),
    };

    let plan_quote = match quote::quote(&service, &purchase.user_id, price.amount).await {
        Ok(plan_quote) => plan_quote,
        Err(error) => return server_error(error),
    };

    let charge_amount = quote::round_to(plan_quote.charge_amount * quantity as f64, 2);

    let conversion = if charge_amount <= 0.0 {
        Conversion {
            rate: 1.0,
            provider: "zero_charge".to_owned(),
            fetched_at: core_platform::support::instant(),
            amount: 0.0,
            from: currency.clone(),
            to: exchange_rates::SETTLEMENT_CURRENCY.to_owned(),
            snapshot_id: None,
        }
    } else {
        match exchange_rates::convert(&ExchangeRateSettings::default(), charge_amount, &currency, None).await {
            Ok(conversion) => conversion,
            Err(error) => return server_error(error),
        }
    };

    match fulfillment_service::update_quantity(&purchase, quantity, price.amount, &plan_quote, &conversion).await {
        Ok(updated) => match checkout::get_purchase(&updated.id).await {
            Ok(record) => {
                let presented = purchase_resource(&record, &locale, false).await;
                success(&locale, presented, "api/services.quantity_updated")
            }
            Err(error) => error_response(error),
        },
        Err(error) => error_response(error),
    }
}

/// `ServicePurchaseResource` with every relation the resource reads.
async fn purchase_resource(purchase: &ServicePurchase, locale: &str, staff: bool) -> serde_json::Value {
    let service = model::find(&purchase.service_id).await.ok().flatten();
    let prices = match &service {
        Some(service) => model::prices_for(&[service.id.clone()])
            .await
            .ok()
            .and_then(|mut grouped| grouped.remove(&service.id)),
        None => None,
    };
    let entitlement = entitlements::entitlement_for(&purchase.user_id, &purchase.service_id)
        .await
        .ok()
        .flatten();

    resources::purchase(
        purchase,
        &resources::PurchaseRelations {
            service: service.as_ref(),
            service_prices: prices.as_deref(),
            entitlement: entitlement.as_ref(),
            invoice: None,
        },
        locale,
        staff,
    )
}

/// The `{service}` binding: the row must exist before the guard speaks (PHP's order).
/// The route declares `whereUuid('service')`, so a segment that is not a uuid never matches
/// and the router answers its own `404` — before the guard and before the binding.
async fn bound_service(request: &Request, locale: &str) -> Option<Service> {
    let id = route_param(request, "service").filter(|id| is_uuid(id))?;
    let _ = locale;

    model::find(id).await.ok().flatten()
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

fn actor(request: &Request) -> Option<String> {
    request.extension::<ApiViewer>().and_then(|viewer| viewer.0.id.clone())
}

/// `$actor->can($permission)` over the RBAC store.
async fn can(actor: &str, permission: &str) -> bool {
    RoleService::new(DatabaseRbac)
        .can(actor, permission)
        .await
        .unwrap_or(false)
}

/// `ServicePurchasePolicy::view()`: staff, or the buyer themselves.
async fn can_view_purchase(actor: &str, owner: &str) -> bool {
    if actor == owner {
        return true;
    }

    can(actor, "view service").await || can(actor, "view invoice").await
}

fn query_object(request: &Request) -> serde_json::Map<String, serde_json::Value> {
    let mut object = serde_json::Map::new();

    for (key, value) in form_pairs(request.uri().query().unwrap_or_default()) {
        object.insert(key, serde_json::Value::String(value));
    }

    object
}

fn list_query(query: &serde_json::Map<String, serde_json::Value>) -> ListQuery {
    let number = |field: &str| {
        query
            .get(field)
            .and_then(|value| value.as_str())
            .and_then(|text| text.parse::<i64>().ok())
    };

    ListQuery::new(
        query
            .get("search")
            .and_then(|value| value.as_str())
            .map(str::to_owned),
        number("per_page"),
        number("page"),
    )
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

/// `listQueryPagingRules()`: `page`/`per_page` integers (`per_page` at most 100), `search` at
/// most 255 characters.
fn validate_paging(query: &serde_json::Map<String, serde_json::Value>) -> Result<(), FieldErrors> {
    let mut errors = Vec::new();

    for (field, max) in [("page", None), ("per_page", Some(100))] {
        let Some(value) = query.get(field).and_then(|value| value.as_str()) else {
            continue;
        };

        match value.parse::<i64>() {
            Ok(number) if number >= 1 && max.is_none_or(|max| number <= max) => {}
            Ok(number) if number < 1 => errors.push((
                field.to_owned(),
                vec![validation(localization::FALLBACK, "min_numeric", field).replace(":min", "1")],
            )),
            Ok(_) => errors.push((
                field.to_owned(),
                vec![validation(localization::FALLBACK, "max_numeric", field).replace(":max", "100")],
            )),
            Err(_) => errors.push((field.to_owned(), vec![validation(localization::FALLBACK, "integer", field)])),
        }
    }

    if let Some(value) = query.get("search").and_then(|value| value.as_str()) {
        if value.chars().count() > 255 {
            errors.push((
                "search".to_owned(),
                vec![validation(localization::FALLBACK, "max_string", "search").replace(":max", "255")],
            ));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(FieldErrors::from_pairs(errors))
    }
}

fn wants_paging(query: &serde_json::Map<String, serde_json::Value>) -> bool {
    query.contains_key("page")
        || query.contains_key("per_page")
        || query
            .get("search")
            .and_then(|value| value.as_str())
            .is_some_and(|text| !text.trim().is_empty())
}

fn attribute_name(field: &str) -> String {
    let key = format!("validation.attributes.{field}");
    let name = localization::get(localization::FALLBACK, &key);

    if name == key { field.to_owned() } else { name }
}

fn validation(locale: &str, rule: &str, field: &str) -> String {
    localization::get_with(locale, &format!("validation.{rule}"), &[(":attribute", attribute_name(field))])
}

fn between(locale: &str, field: &str, min: i64, max: i64) -> String {
    localization::get_with(
        locale,
        "validation.between.numeric",
        &[
            (":attribute", attribute_name(field)),
            (":min", min.to_string()),
            (":max", max.to_string()),
        ],
    )
}

fn refusal(request: &Request) -> Response {
    if let Some(refusal) = guard_refusal(request) {
        return refusal;
    }

    let locale = locale(request);
    envelope::error(localization::get(&locale, "api/services.policy.denied"), 403, None)
}

fn service_error(locale: &str, key: &str) -> Response {
    envelope::error(localization::get(locale, key), 422, None)
}

fn not_found(locale: &str) -> Response {
    envelope::error(localization::get(locale, "api/common.data_not_found"), 404, None)
}

/// The router's own miss: a route parameter that fails its pattern never matches a route.
fn resource_not_found(locale: &str) -> Response {
    envelope::error(localization::get(locale, "api/common.resource_not_found"), 404, None)
}

fn success(locale: &str, data: serde_json::Value, key: &str) -> Response {
    envelope::success(Some(data), Some(localization::get(locale, key)), 200)
}

fn created(locale: &str, data: serde_json::Value, key: &str) -> Response {
    envelope::success(Some(data), Some(localization::get(locale, key)), 201)
}

fn server_error(error: Error) -> Response {
    envelope::error(error.to_string(), 500, None)
}

/// A domain failure already carries its envelope status (422 duplicate code, 404 binding).
fn error_response(error: Error) -> Response {
    let message = error.to_string();
    let response = IntoResponse::into_response(error);

    if response.status().is_server_error() {
        return envelope::error(message, 500, None);
    }

    response
}

#[allow(dead_code)]
fn empty_params() -> BTreeMap<String, serde_json::Value> {
    BTreeMap::new()
}
