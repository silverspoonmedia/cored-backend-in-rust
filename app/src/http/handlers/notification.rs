//! `NotificationController` and `AdminNotificationAudienceController`: the bell feed and the
//! admin screen that decides who hears which type.
//!
//! Every answer is PHP's `ApiResponder::success($data, __('api/notifications.â€¦'))`. The feed
//! rows render at read time in the caller's locale, so a language switch rewrites the list
//! without touching a stored row. The admin surface is gated by `view settings` / `manage
//! settings` on top of `auth:api`, and `{notification}` binds to a row before the guard speaks
//! so an unknown id answers PHP's `404` even to a caller without a token.

use laravel::http::{Request, Response};

use core_notification::audience::NotificationAudienceService;
use core_notification::model::{self, Viewer as NotificationViewer};
use core_notification::requests::{self, UpdateAudience};
use core_notification::resources;
use core_notification::row_action;
use core_notification::service::NotificationService;
use core_platform::identity::rbac_database::DatabaseRbac;
use core_platform::identity::role::RoleService;
use core_platform::localization;
use core_platform::settings::Incoming;
use core_platform::support::envelope;

use crate::http::middleware::optional_authenticate::ApiViewer;

/// `GET /api/v1/notifications`: the viewer's visible feed, newest first.
pub async fn index(request: Request) -> Response {
    let Some(viewer) = authorised(&request, "view notification").await else {
        return refusal(&request);
    };

    let locale = crate::http::handlers::navigation::locale(&request);
    let validated = match requests::limit(&Incoming::Json(query_object(&request)), &locale) {
        Ok(limit) => limit,
        Err(errors) => return errors.into_response(&locale),
    };

    match service().list_for_viewer(&viewer, validated).await {
        Ok(items) => {
            let presented: Vec<serde_json::Value> =
                items.iter().map(|item| resources::present(item, &locale)).collect();

            success(&locale, serde_json::Value::Array(presented), "api/notifications.list_success")
        }
        Err(error) => server_error(error),
    }
}

/// `GET /api/v1/notifications/unread-count`: `{unread: n}` for the bell badge.
pub async fn unread_count(request: Request) -> Response {
    let Some(viewer) = authorised(&request, "view notification").await else {
        return refusal(&request);
    };

    let locale = crate::http::handlers::navigation::locale(&request);

    match service().unread_count(&viewer).await {
        Ok(unread) => success(
            &locale,
            serde_json::json!({ "unread": unread }),
            "api/notifications.unread_count_success",
        ),
        Err(error) => server_error(error),
    }
}

/// `POST /api/v1/notifications/read-all`: `{marked: n, unread: 0}` after marking every row.
pub async fn mark_all_as_read(request: Request) -> Response {
    let Some(viewer) = authorised(&request, "view notification").await else {
        return refusal(&request);
    };

    let locale = crate::http::handlers::navigation::locale(&request);

    match service().mark_all_as_read(&viewer).await {
        Ok(marked) => success(
            &locale,
            serde_json::json!({ "marked": marked, "unread": 0 }),
            "api/notifications.marked_all_read",
        ),
        Err(error) => server_error(error),
    }
}

/// `POST /api/v1/notifications/{notification}/read`: `403` when the row is out of scope.
pub async fn mark_as_read(request: Request) -> Response {
    let notification = match bound(&request).await {
        Ok(notification) => notification,
        Err(response) => return response,
    };

    let Some(viewer) = authorised(&request, "view notification").await else {
        return refusal(&request);
    };

    let locale = crate::http::handlers::navigation::locale(&request);
    let service = service();

    match service.is_visible_to(&notification, &viewer).await {
        Ok(true) => {}
        Ok(false) => {
            return envelope::error(
                localization::get(&locale, "api/notifications.not_visible"),
                403,
                None,
            )
        }
        Err(error) => return server_error(error),
    }

    match service.mark_as_read(&notification, &viewer).await {
        Ok(()) => success(&locale, serde_json::Value::Null, "api/notifications.marked_read"),
        Err(error) => server_error(error),
    }
}

/// `GET /api/v1/admin/notification-audiences`: every type with its `edit` row action.
pub async fn audiences_index(request: Request) -> Response {
    let Some(viewer) = authorised(&request, "view settings").await else {
        return refusal(&request);
    };

    let locale = crate::http::handlers::navigation::locale(&request);
    let manage = viewer_can(&viewer.id, "manage settings").await;
    let service = NotificationAudienceService::new();

    let rows = match service.list_presented(&locale).await {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };
    let mut presented = rows.clone();
    core_platform::support::row_action::attach(&mut presented, &rows, |row| {
        row_action::resolve(row, manage, &locale)
    });

    let assignable_roles = match service.assignable_roles().await {
        Ok(roles) => roles,
        Err(error) => return server_error(error),
    };

    success(
        &locale,
        serde_json::json!({ "items": presented, "assignable_roles": assignable_roles }),
        "api/notifications.audiences.list_success",
    )
}

/// `GET /api/v1/admin/notification-audiences/{type}`: one type, or PHP's `404`.
pub async fn audiences_show(request: Request) -> Response {
    let Some(viewer) = authorised(&request, "view settings").await else {
        return refusal(&request);
    };

    let locale = crate::http::handlers::navigation::locale(&request);
    let Ok(kind) = bound_id(&request, "type") else {
        return not_found();
    };

    match NotificationAudienceService::new().present_type(&kind, &locale).await {
        Ok(Some(row)) => {
            let manage = viewer_can(&viewer.id, "manage settings").await;
            success(&locale, with_actions(row, manage, &locale), "api/notifications.audiences.show_success")
        }
        // `NotificationAudienceService::presentType()` throws `ValidationException` for a
        // type the enum does not know, so the answer is the 422, not the guard's 404.
        Ok(None) => unknown_type(&locale),
        Err(error) => server_error(error),
    }
}

/// `PUT /api/v1/admin/notification-audiences/{type}`: force the audience and present it back.
pub async fn audiences_update(request: Request) -> Response {
    let locale = crate::http::handlers::navigation::locale(&request);
    let kind = match bound_id(&request, "type") {
        Ok(kind) => kind,
        Err(response) => return response,
    };
    if core_notification::kind::NotificationType::parse(&kind).is_none() {
        return unknown_type(&locale);
    }

    // `UpdateNotificationAudienceRequest::authorize()`: `manage settings`, asked after binding.
    let Some(viewer) = authorised(&request, "view settings").await else {
        return refusal(&request);
    };
    if !viewer_can(&viewer.id, "manage settings").await {
        return refusal(&request);
    }

    let body = match body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let validated = match UpdateAudience::validate(&Incoming::Json(body), &locale).await {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    match NotificationAudienceService::new()
        .update(&kind, validated.notify_subject_user, &validated.roles, &validated.users, &locale)
        .await
    {
        Ok(Some(row)) => {
            let manage = viewer_can(&viewer.id, "manage settings").await;
            success(&locale, with_actions(row, manage, &locale), "api/notifications.audiences.updated")
        }
        Ok(None) => not_found(),
        Err(error) => server_error(error),
    }
}

/// `ValidationException::withMessages(['type' => [unknown_type]])` for a type not in the enum.
fn unknown_type(locale: &str) -> Response {
    let message = localization::get(locale, "api/notifications.audiences.unknown_type");

    core_platform::identity::requests::FieldErrors::from_pairs(vec![(
        "type".to_owned(),
        vec![message],
    )])
    .into_response(locale)
}

fn with_actions(row: serde_json::Value, manage: bool, locale: &str) -> serde_json::Value {
    let actions: Vec<serde_json::Value> = row_action::resolve(&row, manage, locale)
        .iter()
        .map(core_platform::support::row_action::QueryRowAction::to_array)
        .collect();

    match row {
        serde_json::Value::Object(mut object) => {
            object.insert("actions".to_owned(), serde_json::Value::Array(actions));
            serde_json::Value::Object(object)
        }
        other => other,
    }
}

/// The reader the route's badge admits, or `None` when `auth:api` or the permission refuses.
async fn authorised(request: &Request, permission: &str) -> Option<NotificationViewer> {
    let viewer = request.extension::<ApiViewer>()?.0.clone();
    let id = viewer.id?;

    if viewer_can(&id, permission).await {
        Some(NotificationViewer::new(id))
    } else {
        None
    }
}

/// `$request->user()?->can($permission)` when the guard admitted a caller.
async fn viewer_can(user_id: &str, permission: &str) -> bool {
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

    let locale = crate::http::handlers::navigation::locale(request);
    envelope::error(localization::get(&locale, "api/common.unauthorized"), 403, None)
}

fn service() -> NotificationService {
    let config = laravel::config();
    let broadcaster = config.section::<laravel::config::broadcasting::Broadcasting>();
    let delivery = config.section::<crate::config::Notifications>().delivery.clone();

    NotificationService::new(broadcaster.clone(), Some(delivery))
}

fn bound_id(request: &Request, name: &str) -> Result<String, Response> {
    let value = request
        .current_route()
        .and_then(|route| route.param(name))
        .map(str::to_owned)
        .ok_or_else(not_found)?;

    // Laravel's `{notification}` binding is not keyed on uuid: any value reaches the lookup,
    // so an id that is not a row is the model-not-found `Data not found.` PHP renders.
    Ok(value)
}

/// `{notification}` as route-model binding resolves it, before `auth:api` speaks.
///
/// PHP answers `404 Data not found.` for an id that is not a row even to a caller without a
/// token, which is why the handler runs the lookup first and asks the guard second.
async fn bound(request: &Request) -> Result<model::ActivityNotification, Response> {
    let id = bound_id(request, "notification")?;

    model::read(&id).await.map_err(|_| not_found())
}

fn not_found() -> Response {
    envelope::error(
        localization::get(localization::FALLBACK, "api/common.data_not_found"),
        404,
        None,
    )
}

fn success(locale: &str, data: serde_json::Value, key: &str) -> Response {
    envelope::success(Some(data), Some(localization::get(locale, key)), 200)
}

fn server_error(error: laravel::Error) -> Response {
    envelope::error(error.to_string(), 500, None)
}

async fn body_object(request: &Request) -> Result<serde_json::Value, Response> {
    crate::http::handlers::navigation::body_object(request).await
}

fn query_object(request: &Request) -> serde_json::Value {
    let query = request.uri().query().unwrap_or_default();
    let mut object = serde_json::Map::new();

    for part in query.split('&').filter(|part| !part.is_empty()) {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        object.insert(key.to_owned(), serde_json::Value::String(value.to_owned()));
    }

    serde_json::Value::Object(object)
}
