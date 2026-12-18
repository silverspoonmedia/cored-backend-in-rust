//! `MenuController` and `MenuLookupController`: the menu tree the SPA renders, the admin
//! list under it, and the CRUD behind the Dynamic Menu screen.
//!
//! Every answer is PHP's `ApiResponder::success($data, __('api/navigation.â€¦'))`: the tree
//! (`GET /navigation/menus`, guest-or-token through `jwt.optional`), the layouts the SPA
//! builds its select from, the depth-first list with its row actions, one row, the write
//! answers, and the trash screen.
//!
//! The permission gates (`view menu`, `manage menu`, `restore menu`) are PHP's
//! `permission:` middleware; they sit on top of `auth:api`, which the placeholder guard on
//! the API group still answers for, so the bodies below assume a reader the guard admitted.

use laravel::http::{IntoResponse, Json, Request, Response, StatusCode};

use core_navigation::layout;
use core_navigation::lookup::MenuLookupService;
use core_navigation::model::MenuRow;
use core_navigation::repository::{MenuRepository, Viewer};
use core_navigation::requests::{
    IndexMenuList, IndexNavigationMenu, LookupMenus, MenuTarget, StoreMenu, UpdateMenu,
};
use core_navigation::resources;
use core_navigation::service::{MenuInput, MenuPatch, MenuService};
use core_platform::localization;
use core_platform::settings::Incoming;
use core_platform::support::envelope;

use crate::http::middleware::optional_authenticate::ApiViewer;

const FALLBACK_LOCALE: &str = "en";

/// `GET /api/v1/navigation/menus`: the viewer's tree, filtered when `q` is filled.
pub async fn index(request: Request) -> Response {
    let locale = locale(&request);
    let mut query_input = Incoming::Json(query_object(&request));
    let validated = match IndexNavigationMenu::validate(&mut query_input, &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let config = laravel::config();
    let broadcaster = config.section::<laravel::config::broadcasting::Broadcasting>();
    let realtime = core_navigation::events::NavigationRealtime::new(broadcaster);
    let store = core_navigation::database::DatabaseMenuStore;
    let repository = MenuRepository::new(&store);
    let viewer = request
        .extension::<ApiViewer>()
        .map_or_else(Viewer::guest, |viewer| viewer.0.clone());

    match service(&repository, &realtime)
        .navigation_tree(
            &viewer,
            validated.search.as_deref(),
            Some(&validated.layout),
            &locale,
            FALLBACK_LOCALE,
            &core_navigation::repository::NoProducts,
        )
        .await
    {
        Ok(tree) => success(&request, serde_json::Value::Array(tree), "api/navigation.tree_success"),
        Err(error) => server_error(error),
    }
}

/// `GET /api/v1/navigation/menus/layouts`: `{layouts: [...]}` from `MenuLayout::all()`.
pub async fn layouts(request: Request) -> Response {
    let layouts: Vec<serde_json::Value> = layout::all()
        .iter()
        .map(|name| serde_json::Value::String((*name).to_owned()))
        .collect();

    success(
        &request,
        serde_json::json!({ "layouts": layouts }),
        "api/navigation.layouts_success",
    )
}

/// `GET /api/v1/navigation/menus/list`: the admin list, depth-first, with row actions.
pub async fn list(request: Request) -> Response {
    if let Some(refusal) = guard(&request) {
        return refusal;
    }
    let locale = locale(&request);
    let mut input = Incoming::Json(query_object(&request));
    let validated = match IndexMenuList::validate(&mut input, &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let config = laravel::config();
    let broadcaster = config.section::<laravel::config::broadcasting::Broadcasting>();
    let realtime = core_navigation::events::NavigationRealtime::new(broadcaster);
    let store = core_navigation::database::DatabaseMenuStore;
    let repository = MenuRepository::new(&store);
    let rows = match service(&repository, &realtime)
        .admin_list(validated.load_type.as_deref(), Some(&validated.layout))
        .await
    {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };

    let mut presented = resources::list_rows(&rows);
    let actions: Vec<_> = rows
        .iter()
        .map(|row| resources::menu_row_actions(row, &validated.layout, &locale))
        .collect();
    resources::attach_actions(&mut presented, &actions);

    success(
        &request,
        serde_json::Value::Array(presented),
        "api/navigation.list_success",
    )
}

/// `GET /api/v1/navigation/menus/trashed`: the trash screen, with the restore action.
pub async fn trashed(request: Request) -> Response {
    if let Some(refusal) = guard(&request) {
        return refusal;
    }
    let locale = locale(&request);
    let mut input = Incoming::Json(query_object(&request));
    let validated = match IndexMenuList::validate(&mut input, &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let config = laravel::config();
    let broadcaster = config.section::<laravel::config::broadcasting::Broadcasting>();
    let realtime = core_navigation::events::NavigationRealtime::new(broadcaster);
    let store = core_navigation::database::DatabaseMenuStore;
    let repository = MenuRepository::new(&store);
    let rows = match service(&repository, &realtime)
        .trashed_list(validated.load_type.as_deref(), Some(&validated.layout))
        .await
    {
        Ok(rows) => rows,
        Err(error) => return server_error(error),
    };
    let catalog = match store.catalog().await {
        Ok(catalog) => catalog,
        Err(error) => return server_error(error),
    };

    let mut presented = resources::trashed_rows(&rows, &catalog, &locale, FALLBACK_LOCALE);
    let actions: Vec<_> = rows
        .iter()
        .map(|row| resources::trashed_row_actions(row, true, &locale))
        .collect();
    resources::attach_actions(&mut presented, &actions);

    success(
        &request,
        serde_json::Value::Array(presented),
        "api/navigation.trashed_success",
    )
}

/// `GET /api/v1/navigation/menus/{menu}`: one row, `404` for an unknown (and untrashed) id.
pub async fn show(request: Request) -> Response {
    let locale = locale(&request);
    let Some(row) = bound(&request).await else {
        return not_found();
    };
    if let Some(refusal) = guard(&request) {
        return refusal;
    }

    success(
        &request,
        resources::detail_row(&row, &locale),
        "api/navigation.show_success",
    )
}

/// `POST /api/v1/navigation/menus`: validate, create, and the fresh detail as `201`.
pub async fn store(request: Request) -> Response {
    if let Some(refusal) = guard(&request) {
        return refusal;
    }
    let locale = locale(&request);
    let body = match body_object(&request).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let mut input = Incoming::Json(body);

    let store = core_navigation::database::DatabaseMenuStore;
    let repository = MenuRepository::new(&store);

    let validated = match StoreMenu::validate(&mut input, &store, &locale).await {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let config = laravel::config();
    let broadcaster = config.section::<laravel::config::broadcasting::Broadcasting>();
    let realtime = core_navigation::events::NavigationRealtime::new(broadcaster);
    let created = match service(&repository, &realtime).create(&input_of(&validated)).await {
        Ok(row) => row,
        Err(error) => return menu_error(error),
    };

    let message = localization::get(&locale, "api/navigation.created");
    envelope::created(
        Some(resources::detail_row(&created, &locale)),
        Some(message),
    )
}

/// `PUT|PATCH /api/v1/navigation/menus/{menu}`: validate against the bound row, then save.
pub async fn update(request: Request) -> Response {
    let locale = locale(&request);
    let Some(row) = bound(&request).await else {
        return not_found();
    };
    if let Some(refusal) = guard(&request) {
        return refusal;
    }

    let store = core_navigation::database::DatabaseMenuStore;
    let repository = MenuRepository::new(&store);
    let mut input = match body_object(&request).await {
        Ok(body) => Incoming::Json(body),
        Err(response) => return response,
    };

    let target = MenuTarget {
        id: row.id.clone(),
        kind: row.kind.clone(),
        parent_id: row.parent_id.clone(),
        layout: row.layout.clone(),
        audience: row.audience,
    };

    let validated = match UpdateMenu::validate(&mut input, &target, &store, &locale).await {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let config = laravel::config();
    let broadcaster = config.section::<laravel::config::broadcasting::Broadcasting>();
    let realtime = core_navigation::events::NavigationRealtime::new(broadcaster);
    let updated = match service(&repository, &realtime).update(row, &patch_of(&validated)).await {
        Ok(row) => row,
        Err(error) => return menu_error(error),
    };

    success(
        &request,
        resources::detail_row(&updated, &locale),
        "api/navigation.updated",
    )
}

/// `DELETE /api/v1/navigation/menus/{menu}`: `?cascade=1` takes the subtree, else `409`.
pub async fn destroy(request: Request) -> Response {
    let Some(row) = bound(&request).await else {
        return not_found();
    };
    if let Some(refusal) = guard(&request) {
        return refusal;
    }

    let cascade = query_object(&request)
        .get("cascade")
        .and_then(|value| match value {
            serde_json::Value::Bool(flag) => Some(*flag),
            serde_json::Value::String(text) => Some(matches!(text.as_str(), "1" | "true" | "on" | "yes")),
            serde_json::Value::Number(number) => Some(number.as_i64().is_some_and(|value| value != 0)),
            _ => None,
        })
        .unwrap_or(false);

    let config = laravel::config();
    let broadcaster = config.section::<laravel::config::broadcasting::Broadcasting>();
    let realtime = core_navigation::events::NavigationRealtime::new(broadcaster);
    let store = core_navigation::database::DatabaseMenuStore;
    let repository = MenuRepository::new(&store);
    if let Err(error) = service(&repository, &realtime).delete(&row, cascade).await {
        return menu_error(error);
    }

    success(&request, serde_json::Value::Null, "api/navigation.deleted")
}

/// `POST /api/v1/navigation/menus/{menu}/restore`: the row back, with its subtree.
pub async fn restore(request: Request) -> Response {
    let locale = locale(&request);
    let Some(row) = bound(&request).await else {
        return not_found();
    };
    if let Some(refusal) = guard(&request) {
        return refusal;
    }

    let config = laravel::config();
    let broadcaster = config.section::<laravel::config::broadcasting::Broadcasting>();
    let realtime = core_navigation::events::NavigationRealtime::new(broadcaster);
    let store = core_navigation::database::DatabaseMenuStore;
    let repository = MenuRepository::new(&store);
    let menus = service(&repository, &realtime);
    if let Err(error) = menus.restore(&row).await {
        return menu_error(error);
    }

    let restored = match menus.detail(&row.id).await {
        Ok(row) => row,
        Err(error) => return menu_error(error),
    };

    success(
        &request,
        resources::detail_row(&restored, &locale),
        "api/navigation.restored",
    )
}

/// `GET /api/v1/navigation/lookups/menus`: the Select2 dropdown, nested or hydrated by ids.
pub async fn lookup_menus(request: Request) -> Response {
    if let Some(refusal) = guard(&request) {
        return refusal;
    }
    let locale = locale(&request);
    let mut input = Incoming::Json(query_object(&request));
    let validated = match LookupMenus::validate(&mut input, &locale) {
        Ok(validated) => validated,
        Err(errors) => return errors.into_response(&locale),
    };

    let store = core_navigation::database::DatabaseMenuStore;
    let lookup = MenuLookupService::new(&store, &locale, FALLBACK_LOCALE);
    match lookup
        .menus(
            validated.search.as_deref(),
            validated.page,
            validated.per_page,
            &validated.layout,
            validated.exclude.as_deref(),
            &validated.ids,
        )
        .await
    {
        Ok(page) => success(&request, page.to_value(), "api/navigation.lookup_success"),
        Err(error) => server_error(error),
    }
}

/// The bound `{menu}` row: PHP binds with `withTrashed()`, so a trashed id still resolves,
/// and a value its `uuid` key rejects is Laravel's `404 Resource not found.` — never the
/// model-not-found `Data not found.` a missing row answers.
async fn bound(request: &Request) -> Option<MenuRow> {
    let id = request.current_route()?.param("menu")?.to_owned();

    if !core_platform::identity::is_uuid(&id) {
        return None;
    }

    let store = core_navigation::database::DatabaseMenuStore;

    MenuRepository::new(&store).read(&id).await.ok()
}

/// `auth:api` after the route's own binding: PHP's `{menu}` resolves (and 404s) before the
/// guard speaks, so a handler that bound a row asks for the token only now. A request with
/// no verifiable credential is the guard's `401`, exactly as `auth:api` renders it.
fn guard(request: &Request) -> Option<Response> {
    crate::http::middleware::authenticated::refusal(request)
}

fn service<'a>(repository: &'a MenuRepository<'a>, realtime: &'a core_navigation::events::NavigationRealtime<'a>) -> MenuService<'a> {
    MenuService::new(
        MenuRepository::new(repository.store()),
        core_navigation::events::NavigationRealtime::new(realtime.broadcasting),
    )
}

fn input_of(validated: &StoreMenu) -> MenuInput {
    MenuInput {
        parent: validated.parent.clone(),
        name: validated.name.clone(),
        description: validated.description.clone(),
        kind: Some(validated.kind.clone()),
        layout: Some(validated.layout.clone()),
        icon: validated.icon.clone(),
        route: validated.route.clone(),
        hash: validated.hash.clone(),
        audience: validated.audience,
        position: validated.position.clone(),
        reference_id: validated.reference_id.clone(),
        roles: validated.roles.clone(),
        user_includes: validated.user_includes.clone(),
        user_excludes: validated.user_excludes.clone(),
    }
}

fn patch_of(validated: &UpdateMenu) -> MenuPatch {
    MenuPatch {
        parent: validated.parent.clone(),
        name: validated.name.clone(),
        description: validated.description.clone(),
        kind: validated.kind.clone(),
        icon: validated.icon.clone(),
        route: validated.route.clone(),
        hash: validated.hash.clone(),
        audience: validated.audience,
        position: validated.position.clone(),
        reference_id: validated.reference_id.clone(),
        roles: validated.roles.clone(),
        user_includes: validated.user_includes.clone(),
        user_excludes: validated.user_excludes.clone(),
    }
}

fn menu_error(error: core_navigation::errors::MenuError) -> Response {
    IntoResponse::into_response(error.into_error())
}
fn server_error(error: laravel::Error) -> Response {
    envelope::error(error.to_string(), 500, None)
}
fn not_found() -> Response {
    envelope::error(localization::get(FALLBACK_LOCALE, "api/common.data_not_found"), 404, None)
}

fn success(request: &Request, data: serde_json::Value, key: &str) -> Response {
    let message = localization::get(&locale(request), key);
    envelope::success(Some(data), Some(message), 200)
}

/// `__()` in the request's locale, as `SetLocale` resolved it a moment ago.
pub(crate) fn locale(request: &Request) -> String {
    localization::LocaleRequest {
        stored: None,
        spa_header: request.header("x-spa-locale").map(str::to_owned),
        cookie: request.cookie("locale"),
    }
    .resolve()
}

/// The query string as PHP's `$request->all()` sees it for a GET route.
fn query_object(request: &Request) -> serde_json::Value {
    let query = request.uri().query().unwrap_or_default();
    let mut object = serde_json::Map::new();

    for (key, value) in url_pairs(query) {
        object.insert(key, value);
    }

    serde_json::Value::Object(object)
}

/// `parse_str`'s flat reading: `a=1&b[]=2&b[]=3` leaves `b` an array, `ids[0]=x` an array too.
fn url_pairs(query: &str) -> Vec<(String, serde_json::Value)> {
    let mut pairs: Vec<(String, serde_json::Value)> = Vec::new();

    for part in query.split('&').filter(|part| !part.is_empty()) {
        let (raw_key, raw_value) = part.split_once('=').unwrap_or((part, ""));
        let key = decode_form_component(raw_key);
        let value = decode_form_component(raw_value);

        // `ids[]=a` and `ids[0]=a` both collect under `ids`, in arrival order.
        let (name, collected) = match key.split_once('[') {
            Some((name, rest)) if rest.ends_with(']') => (name.to_owned(), true),
            _ => (key, false),
        };

        if collected {
            match pairs.iter_mut().find(|(existing, _)| existing == &name) {
                Some((_, serde_json::Value::Array(items))) => items.push(serde_json::Value::String(value)),
                Some(pair) => {
                    let first = std::mem::replace(&mut pair.1, serde_json::Value::Null);
                    pair.1 = serde_json::Value::Array(vec![first, serde_json::Value::String(value)]);
                }
                None => pairs.push((name, serde_json::Value::Array(vec![serde_json::Value::String(value)]))),
            }

            continue;
        }

        pairs.push((name, serde_json::Value::String(value)));
    }

    pairs
}

/// `urldecode()` without the `+`-to-space rule PHP applies to query strings.
fn decode_form_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                match u8::from_str_radix(&text[index + 1..index + 3], 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

/// The JSON body, with no lifetime tie to the request it came from.
pub(crate) async fn body_object(request: &Request) -> Result<serde_json::Value, Response> {
    match request.content() {
        Some(bytes) if !bytes.is_empty() => match serde_json::from_slice::<serde_json::Value>(bytes) {
            Ok(serde_json::Value::Object(object)) => Ok(serde_json::Value::Object(object)),
            Ok(_) => Ok(serde_json::Value::Object(serde_json::Map::new())),
            Err(_) => Err(IntoResponse::into_response((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({
                    "message": "The given data was invalid.",
                    "errors": {},
                })),
            ))),
        },
        _ => Ok(serde_json::Value::Object(serde_json::Map::new())),
    }
}
