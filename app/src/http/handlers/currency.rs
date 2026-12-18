//! `CurrencyController`: the admin list and the settlement switch.
//!
//! `GET /api/v1/currencies` (`view settings`) and `PUT /api/v1/currencies/{code}`
//! (`manage settings`). Both answer `ApiResponder::success($data, __('api/currencies.…'))`;
//! the update also pings `settings.currencies` and re-renders the row with its actions.

use laravel::http::{Request, Response};

use core_billing::currency::{requests, resources, row_action, service};
use core_platform::identity::rbac_database::DatabaseRbac;
use core_platform::identity::role::RoleService;
use core_platform::localization;
use core_platform::settings::Incoming;
use core_platform::support::envelope;
use core_platform::support::row_action::QueryRowAction;

use crate::http::handlers::navigation::locale;
use crate::http::middleware::optional_authenticate::ApiViewer;

/// `GET /api/v1/currencies`: every row in code order, with the toggle row actions.
pub async fn index(request: Request) -> Response {
    let locale = locale(&request);
    let Some(user_id) = viewer(request.extension::<ApiViewer>().map(|viewer| viewer.0.clone())) else {
        return refusal(&request);
    };

    if !permission(&user_id, "view settings").await {
        return refusal(&request);
    }

    let currencies = match service::list().await {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };

    let manage = permission(&user_id, "manage settings").await;
    let mut rows: Vec<serde_json::Value> = currencies.iter().map(resources::present).collect();
    for (row, currency) in rows.iter_mut().zip(currencies.iter()) {
        let actions: Vec<serde_json::Value> = row_action::resolve(currency, manage, &locale)
            .iter()
            .map(QueryRowAction::to_array)
            .collect();
        if let serde_json::Value::Object(object) = row {
            object.insert("actions".to_owned(), serde_json::Value::Array(actions));
        }
    }

    success(&locale, serde_json::Value::Array(rows), "api/currencies.list")
}

/// `PUT /api/v1/currencies/{code}`: the two flags, the settlement pointer, the realtime ping.
pub async fn update(request: Request) -> Response {
    let locale = locale(&request);
    let code = match request
        .current_route()
        .and_then(|route| route.param("code"))
        .map(|code| code.trim().to_uppercase())
    {
        Some(code) if !code.is_empty() => code,
        _ => return not_found(&locale),
    };

    let Some(user_id) = viewer(request.extension::<ApiViewer>().map(|viewer| viewer.0.clone())) else {
        return refusal(&request);
    };

    if !permission(&user_id, "view settings").await {
        return refusal(&request);
    }

    let body = match crate::http::handlers::navigation::body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let validated = match requests::UpdateCurrency::validate(&Incoming::Json(body)) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    // `UpdateCurrencyRequest::authorize()`: `manage settings`, asked before validated() runs.
    if !permission(&user_id, "manage settings").await {
        return refusal(&request);
    }

    // `Route::apiResource('currencies')->only(['update'])` binds on `code`, which here is the
    // primary key: a code with no row is the route-model 404, not a 422.
    match service::find(&code).await {
        Ok(Some(_)) => {}
        Ok(None) => return not_found(&locale),
        Err(error) => return server_error(error),
    }

    let currency = match service::update(&code, &validated).await {
        Ok(currency) => currency,
        Err(error) => return server_error(error),
    };

    core_billing::events::changed("updated", Some(&currency.code)).await;

    let mut row = resources::present(&currency);
    let actions: Vec<serde_json::Value> = row_action::resolve(&currency, true, &locale)
        .iter()
        .map(QueryRowAction::to_array)
        .collect();
    if let serde_json::Value::Object(object) = &mut row {
        object.insert("actions".to_owned(), serde_json::Value::Array(actions));
    }

    success(&locale, row, "api/currencies.updated")
}

fn viewer(viewer: Option<core_navigation::repository::Viewer>) -> Option<String> {
    viewer.and_then(|viewer| viewer.id)
}

/// `$request->user()?->can($permission)`.
async fn permission(user_id: &str, permission: &str) -> bool {
    RoleService::new(DatabaseRbac)
        .can(user_id, permission)
        .await
        .unwrap_or(false)
}

/// The guard's refusal, or the permission's: a guest gets PHP's `401` message.
fn refusal(request: &Request) -> Response {
    if let Some(refusal) = crate::http::handlers::auth::guard_refusal(request) {
        return refusal;
    }

    let locale = locale(request);
    envelope::error(localization::get(&locale, "api/common.unauthorized"), 403, None)
}

fn not_found(locale: &str) -> Response {
    envelope::error(localization::get(locale, "api/common.data_not_found"), 404, None)
}

fn success(locale: &str, data: serde_json::Value, key: &str) -> Response {
    envelope::success(Some(data), Some(localization::get(locale, key)), 200)
}

fn server_error(error: laravel::Error) -> Response {
    envelope::error(error.to_string(), 500, None)
}
