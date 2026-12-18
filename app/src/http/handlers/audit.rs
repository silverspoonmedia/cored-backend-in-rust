//! `ActivityLogController` and `ErrorLogController`: the two admin readers over the operational
//! domains `core-audit` owns.
//!
//! Every answer is PHP's `ApiResponder::success($data, __('api/activity-log.…'))` or
//! `__('api/error-log.…')`. The activity trail is append-only, so its surface is two reads and a
//! subject's history; the error log adds the one action that moves a group through
//! `open` / `resolved` / `ignored`. Both lists answer `display_mode=table` flat and paginate as
//! `{items, pagination}` whenever `page`, `per_page`, or a filled `search` is present.
//!
//! PHP registers `{activity}` with `whereNumber` and `{errorLog}`/`{user}` with `whereUuid`, so a
//! path that does not match answers the framework's `404` before a handler (or the `auth:api`
//! guard) runs; a matching id that is not a row is the binding's `404 Data not found.`
//! `whereUuid`, which is checked in [`route_model_binding_refusal`].

use laravel::http::{IntoResponse, Request, Response};
use serde_json::{Map, Value};

use core_audit::activity::{self, Activity};
use core_audit::error;
use core_audit::repository::{self, ActivityFilters};
use core_audit::requests::{self, ActivityIndex, ErrorIndex};
use core_audit::resources;
use core_audit::row_action;
use core_audit::subject::SubjectAliases;
use core_platform::identity::rbac_database::DatabaseRbac;
use core_platform::identity::role::RoleService;
use core_platform::localization;
use core_platform::settings::Incoming;
use core_platform::support::envelope;
use core_platform::support::pagination::{self, ListQuery};

use crate::http::middleware::optional_authenticate::ApiViewer;

const VIEW_ACTIVITY_LOG: &str = "view activity log";
const VIEW_ERROR_LOG: &str = "view error log";

/// `respondToQueryList()`'s `500`: query mode loads the whole table, then pages it in memory.
const QUERY_MODE_LIMIT: u64 = 500;

/// `GET /api/v1/activity-logs`: the filtered trail, flat or paged.
pub async fn activity_logs_index(request: Request) -> Response {
    if let Some(refusal) = guard(&request, VIEW_ACTIVITY_LOG).await {
        return refusal;
    }
    let locale = locale(&request);
    let query = query_object(&request);

    let validated = match ActivityIndex::validate(&Incoming::Json(query.clone()), SubjectAliases::supported(), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };
    if let Some(refusal) = repository::reject_unknown_alias(validated.subject.as_deref(), &locale) {
        return refusal;
    }

    let limit = if wants_query_paging(&query) { QUERY_MODE_LIMIT } else { validated.limit };
    let filters = ActivityFilters {
        log_name: validated.log_name.clone(),
        subject: validated.subject.clone(),
        subject_id: validated.subject_id.clone(),
        event: validated.event.clone(),
    };

    let rows = match repository::list(&filters, limit).await {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };

    match present_activities(&rows, &locale).await {
        Ok(presented) => list_response(request, query, presented, "api/activity-log.list_success"),
        Err(error) => server_error(error),
    }
}

/// `GET /api/v1/activity-logs/{activity}`: one trail row.
pub async fn activity_logs_show(request: Request) -> Response {
    if let Some(refusal) = route_model_binding_refusal(&request) {
        return refusal;
    }
    // `whereNumber` matched, so the binding runs — and an unknown id is `404` before the guard.
    let Some(id) = bound_id(&request, "activity").and_then(|id| id.parse::<i64>().ok()) else {
        return not_found();
    };
    let row = match activity::find_or_fail(id).await {
        Ok(row) => row,
        Err(error) => return grounded_error(error),
    };
    if let Some(refusal) = guard(&request, VIEW_ACTIVITY_LOG).await {
        return refusal;
    }
    let locale = locale(&request);

    match present_activities(&[row], &locale).await {
        Ok(mut presented) => success(&locale, single(presented.pop()), "api/activity-log.show_success"),
        Err(error) => server_error(error),
    }
}

/// `GET /api/v1/users/{user}/activity-logs`: one subject's history, newest first, no actions.
pub async fn users_activity_logs(request: Request) -> Response {
    if let Some(refusal) = route_model_binding_refusal(&request) {
        return refusal;
    }
    // `{user}` binds through route-model binding: an id that is not a row is `404` before the
    // guard and before the form request could answer.
    let Some(user_id) = bound_id(&request, "user") else {
        return user_not_found();
    };
    if !user_exists(&user_id).await {
        return user_not_found();
    }
    if let Some(refusal) = guard(&request, VIEW_ACTIVITY_LOG).await {
        return refusal;
    }
    let locale = locale(&request);

    let validated = match ActivityIndex::validate(&Incoming::Json(query_object(&request)), SubjectAliases::supported(), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    // `$request->validated()['limit'] ?? 20`: this controller's own default, and no query mode.
    let limit = if query_value(&request, "limit").is_some() { validated.limit } else { 20 };
    let rows = match repository::list_for_subject(&user_id, limit).await {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };

    match present_activities(&rows, &locale).await {
        Ok(presented) => success(&locale, Value::Array(presented), "api/activity-log.subject_list_success"),
        Err(error) => server_error(error),
    }
}

/// `GET /api/v1/error-logs`: the grouped failures, flat or paged.
pub async fn error_logs_index(request: Request) -> Response {
    if let Some(refusal) = guard(&request, VIEW_ERROR_LOG).await {
        return refusal;
    }
    let locale = locale(&request);
    let query = query_object(&request);

    let validated = match ErrorIndex::validate(&Incoming::Json(query.clone()), &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let limit = if wants_query_paging(&query) { QUERY_MODE_LIMIT } else { validated.limit };
    let filters = error::Filter {
        status: validated.status.clone(),
        level: validated.level.clone(),
        r#type: validated.r#type.clone(),
        q: validated.q.clone(),
        from: validated.from.clone(),
        to: validated.to.clone(),
    };

    let rows = match error::list(&filters, limit).await {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };

    let presented: Vec<Value> = rows.iter().map(|row| resources::present_error(row, &locale)).collect();
    list_response(request, query, presented, "api/error-log.list_success")
}

/// `GET /api/v1/error-logs/{errorLog}`: one group.
pub async fn error_logs_show(request: Request) -> Response {
    if let Some(refusal) = route_model_binding_refusal(&request) {
        return refusal;
    }
    let locale = locale(&request);

    // `whereUuid` matched, so the binding runs — and an unknown uuid is `404` before the guard.
    let Some(id) = bound_id(&request, "errorLog") else {
        return not_found();
    };
    let row = match error::find_or_fail(&id).await {
        Ok(row) => row,
        Err(error) => return grounded_error(error),
    };
    if let Some(refusal) = guard(&request, VIEW_ERROR_LOG).await {
        return refusal;
    }

    success(&locale, resources::present_error(&row, &locale), "api/error-log.show_success")
}

/// `PATCH /api/v1/error-logs/{errorLog}/status`: validate, move the group, present it back.
pub async fn error_logs_update_status(request: Request) -> Response {
    if let Some(refusal) = route_model_binding_refusal(&request) {
        return refusal;
    }
    let locale = locale(&request);

    // The binding runs first, then the form request's `authorize()` (`auth:api` + the badge),
    // then its rules — so an unknown group answers `404` to any caller.
    let Some(id) = bound_id(&request, "errorLog") else {
        return not_found();
    };
    let row = match error::find_or_fail(&id).await {
        Ok(row) => row,
        Err(error) => return grounded_error(error),
    };
    if let Some(refusal) = guard(&request, VIEW_ERROR_LOG).await {
        return refusal;
    }

    let body = match body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let status = match requests::validate_status(&body, &locale) {
        Ok(status) => status,
        Err(errors) => return errors.into_response(&locale),
    };

    let resolver = viewer_id(&request);
    match error::update_status(&row, &status, resolver.as_deref()).await {
        Ok(updated) => success(&locale, resources::present_error(&updated, &locale), "api/error-log.status_updated"),
        Err(error) => server_error(error),
    }
}

/// `ListQueryPaginator::paginate($rows, $request)`: the paging keys as the query string sent them.
fn paging_query(query: &Value) -> ListQuery {
    let number = |name: &str| match query.get(name) {
        Some(Value::Number(number)) => number.as_i64(),
        Some(Value::String(text)) => text.trim().parse().ok(),
        _ => None,
    };
    let search = query
        .get("search")
        .and_then(Value::as_str)
        .map(str::to_owned);

    ListQuery::new(search, number("per_page"), number("page"))
}

/// `respondToQueryList()`: the flat array, or `{items, pagination}` once a paging key is sent.
fn list_response(request: Request, query: Value, presented: Vec<Value>, key: &str) -> Response {
    let locale = locale(&request);
    if !wants_query_paging(&query) {
        return success(&locale, Value::Array(presented), key);
    }

    let paged = pagination::paginate(&presented, &paging_query(&query));
    success(
        &locale,
        serde_json::json!({ "items": paged.rows, "pagination": paged.meta() }),
        key,
    )
}

/// One activity row, its causer and subject label resolved, with its `view` action.
async fn present_activities(rows: &[Activity], locale: &str) -> laravel::Result<Vec<Value>> {
    let mut presented = Vec::with_capacity(rows.len());

    for row in rows {
        let causer = activity::causer(row.causer_type.as_deref(), row.causer_id.as_deref()).await?;
        let label = subject_label(row, locale).await?;
        let mut value = resources::present_activity(row, causer, label, locale);
        attach_action(&mut value, row, locale);
        presented.push(value);
    }

    Ok(presented)
}

fn attach_action(value: &mut Value, row: &Activity, locale: &str) {
    let actions: Vec<Value> = row_action::activity(row, locale)
        .iter()
        .map(core_platform::support::row_action::QueryRowAction::to_array)
        .collect();

    if let Value::Object(object) = value {
        object.insert("actions".to_owned(), Value::Array(actions));
    }
}

/// `resolveSubjectLabel()`: the registered presenter for the subject's morph class, and the
/// decrypted `email` when the subject was deleted or its domain registered none.
async fn subject_label(row: &Activity, locale: &str) -> laravel::Result<Option<String>> {
    match (row.subject_type.as_deref(), row.subject_id.as_deref()) {
        (Some(activity::USER_MORPH), Some(subject_id)) => {
            let user: Option<core_audit::activity::UserRef> = laravel::db::table("users")
                .select(["id", "name", "email"])
                .filter(laravel::db::col("id").eq(subject_id))
                .first()
                .await?;

            // `UserSubjectLabelPresenter::label()`: `name (email)`; a deleted user falls through
            // to the trail's own decrypted `email`.
            Ok(user
                .map(|user| format!("{} ({})", user.name, user.email))
                .or_else(|| properties_email(row)))
        }
        (Some(MENU_MORPH), Some(subject_id)) => {
            let store = core_navigation::database::DatabaseMenuStore;
            let menu = match core_navigation::database::DatabaseMenuStore::catalog(&store).await {
                Ok(catalog) => catalog.into_iter().find(|menu| menu.id == subject_id),
                Err(_) => None,
            };

            // `MenuSubjectLabelPresenter::label()`: the translated name, then the first entry.
            Ok(menu
                .map(|menu| menu.name_for(locale, localization::FALLBACK))
                .or_else(|| properties_email(row)))
        }
        // No presenter, or no subject at all: PHP prints the row's `email`, else `null`.
        _ => Ok(properties_email(row)),
    }
}

/// `SensitiveActivityPropertyPresenter::forApi()`'s observable half: a plaintext `email` passes
/// through, an envelope it cannot open prints `[unavailable]`. Nothing in the port writes an
/// envelope yet, so the plaintext branch is the whole rule today.
fn properties_email(row: &Activity) -> Option<String> {
    let email = row.properties.get("email")?;

    match email {
        Value::String(text) if !text.is_empty() => {
            if core_platform::encryption::EncryptedEnvelope::is_envelope_json(text) {
                Some("[unavailable]".to_owned())
            } else {
                Some(text.clone())
            }
        }
        _ => None,
    }
}

/// `Menu`'s morph class, the alias `SubjectAliases` resolves `menu` to.
const MENU_MORPH: &str = "App\\Domain\\Navigation\\Models\\Menu";

async fn user_exists(id: &str) -> bool {
    let ids: Vec<String> = laravel::db::table("users")
        .select(["id"])
        .filter(laravel::db::col("id").eq(id))
        .pluck("id")
        .await
        .unwrap_or_default();

    !ids.is_empty()
}

fn single(value: Option<Value>) -> Value {
    value.unwrap_or(Value::Null)
}

/// `whereNumber` on `{activity}`, `whereUuid` on `{errorLog}` and `{user}`, checked before the
/// guard as PHP's route matching does: a path that does not match is the router's `404`.
fn route_model_binding_refusal(request: &Request) -> Option<Response> {
    if bound_id(request, "activity").is_some_and(|id| !id.chars().all(|character| character.is_ascii_digit())) {
        return Some(unmatched_route());
    }

    for name in ["errorLog", "user"] {
        if bound_id(request, name).is_some_and(|id| !is_uuid(&id)) {
            return Some(unmatched_route());
        }
    }

    None
}

/// The router's `NotFoundHttpException`: a path no pattern matched is `Resource not found.`,
/// while a bound id that is not a row is the model's `Data not found.`
fn unmatched_route() -> Response {
    envelope::error_of(
        localization::get(localization::FALLBACK, "api/common.resource_not_found"),
        404,
        None,
    )
    .into_response()
}

/// `Str::isUuid()`: `{8}-{4}-{4}-{4}-{12}` hexadecimal, case-insensitive.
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

/// `auth:api` and the route's `permission:` badge, in PHP's order.
async fn guard(request: &Request, permission: &str) -> Option<Response> {
    if let Some(refusal) = crate::http::handlers::auth::guard_refusal(request) {
        return Some(refusal);
    }

    let id = viewer_id(request)?;
    if RoleService::new(DatabaseRbac).can(&id, permission).await.unwrap_or(false) {
        return None;
    }

    let locale = locale(request);

    Some(envelope::error(localization::get(&locale, "api/common.unauthorized"), 403, None))
}

/// The reader the route admitted, when the guard let one through.
fn viewer_id(request: &Request) -> Option<String> {
    request.extension::<ApiViewer>()?.0.id.clone()
}

/// `wantsQueryPaging()`: `page`, `per_page` (present, any value), or a filled `search`.
fn wants_query_paging(query: &Value) -> bool {
    let present = |name: &str| query.get(name).is_some();
    let filled = |name: &str| {
        query
            .get(name)
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
    };

    present("page") || present("per_page") || filled("search")
}

fn query_value(request: &Request, name: &str) -> Option<Value> {
    query_object(request).get(name).cloned()
}

fn bound_id(request: &Request, name: &str) -> Option<String> {
    request
        .current_route()
        .and_then(|route| route.param(name))
        .map(str::to_owned)
}

fn not_found() -> Response {
    envelope::error(localization::get(localization::FALLBACK, "api/common.data_not_found"), 404, None)
}

/// `ApiExceptionEnvelope`'s `ModelNotFoundException` branch for `User`: the model's own message.
fn user_not_found() -> Response {
    envelope::error(localization::get(localization::FALLBACK, "api/users.not_found"), 404, None)
}

/// A repository error that already knows its status (`findByIdOrFail`), or the 500.
fn grounded_error(error: laravel::Error) -> Response {
    match error.to_string().as_str() {
        "Data not found." => not_found(),
        message => envelope::error(message.to_owned(), 500, None),
    }
}

fn success(locale: &str, data: Value, key: &str) -> Response {
    envelope::success(Some(data), Some(localization::get(locale, key)), 200)
}

fn server_error(error: laravel::Error) -> Response {
    envelope::error(error.to_string(), 500, None)
}

fn locale(request: &Request) -> String {
    crate::http::handlers::navigation::locale(request)
}

async fn body_object(request: &Request) -> Result<Value, Response> {
    crate::http::handlers::navigation::body_object(request).await
}

fn query_object(request: &Request) -> Value {
    let query = request.uri().query().unwrap_or_default();
    let mut object = Map::new();

    for part in query.split('&').filter(|part| !part.is_empty()) {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        object.insert(decode(key), Value::String(decode(value)));
    }

    Value::Object(object)
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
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

