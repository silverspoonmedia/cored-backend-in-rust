//! `AdminDomainAccessController`: the product-domain visibility registry.
//!
//! `GET /admin/domain-access` lists every registered **product** domain with its stored
//! visibility and the beta role that unlocks it; `PUT /admin/domain-access/{productKey}`
//! flips one. The rows are `domain-access.list_success` / `domain-access.updated` wrapped by
//! `ApiResponder::success`, in the catalog's order.
//!
//! Identity's RBAC cache is F1g, so the adapters below answer the two role questions from an
//! in-process table — a privileged role set that is addable — and the permission question
//! with "nobody holds it yet". The service's own contract (`hasAnyRole`, `hasRole`, `can`)
//! is what a store implements, so the swap is these three functions, not the gates.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

use async_trait::async_trait;
use core_platform::domain::{
    AccessStore, DomainManager, DomainMeta, DomainVisibility, ProductNames, SetVisibilityError, VisibilityRow,
};
use core_platform::localization;
use core_platform::support::envelope;
use laravel::http::{IntoResponse, Json, Request, Response};

/// `config/domains.php` as the kernel reads it: `kind` decides, a key without one is skipped.
pub fn domain_config() -> BTreeMap<String, DomainMeta> {
    let mut raw = BTreeMap::new();
    for name in core_platform::domain::PLATFORM_CORE {
        raw.insert(
            name.to_owned(),
            BTreeMap::from([("kind".to_owned(), "core".to_owned())]),
        );
    }

    raw
}

pub fn domains() -> DomainManager {
    DomainManager::from_config(&domain_config())
}

/// `GET /api/v1/admin/domain-access`.
pub async fn index(request: Request) -> Response {
    let domains = domains();
    let store = RegistryStore::default();
    let visibilities = match AccessStore::visibilities(&store).await {
        Ok(rows) => rows
            .into_iter()
            .map(|row| (row.product_key, row.visibility))
            .collect::<BTreeMap<_, _>>(),
        Err(error) => return server_error(error),
    };

    let rows: Vec<serde_json::Value> = domains
        .all()
        .iter()
        .filter(|(_, entry)| entry.kind == core_platform::domain::DomainKind::Product)
        .map(|(key, _)| present(key, visibilities.get(key).copied().unwrap_or(DomainVisibility::Public)))
        .collect();

    success(&request, serde_json::Value::Array(rows), "domain-access.list_success")
}

/// `PUT /api/v1/admin/domain-access/{productKey}`: `404` for a key that is not a product,
/// `422` for a visibility outside `public|private`, otherwise the upsert and the fresh row.
pub async fn update(request: Request) -> Response {
    let product_key = request
        .current_route()
        .and_then(|route| route.param("productKey"))
        .map(str::to_owned)
        .unwrap_or_default();

    let domains = domains();
    let product_key = resolve_key(&domains, &product_key);
    if !domains.is_registered(&product_key) || !domains.is_product(&product_key) {
        return error(
            &request,
            localization::get_with(
                &locale(&request),
                "domain-access.unknown_product",
                &[(":product", product_key)],
            ),
            404,
        );
    }

    let body: UpdateDomainVisibility = request.parse().unwrap_or_default();

    let Some(visibility) = body.visibility.as_deref().and_then(DomainVisibility::parse) else {
        return invalid_visibility(&request);
    };

    let service = core_platform::domain::DomainAccessService::new(domains);
    let store = RegistryStore::default();
    match service.set_visibility(&store, &product_key, visibility).await {
        Ok(()) => {}
        Err(SetVisibilityError::Store(error)) => return server_error(error),
        Err(SetVisibilityError::NotAProduct(_)) => {
            return error(
                &request,
                localization::get_with(
                    &locale(&request),
                    "domain-access.unknown_product",
                    &[(":product", product_key)],
                ),
                404,
            );
        }
    }

    success(&request, present(&product_key, visibility), "domain-access.updated")
}

/// `UpdateDomainVisibilityRequest`: `visibility` is `required` and must be one of the enum.
///
/// A plain struct rather than `Valid<T>` because `new Enum(DomainVisibility::class)` is a
/// PHP rule with a PHP sentence (`domain-access.invalid_visibility`), not the framework's
/// `validation.in` line. Both refusals are 422s with the message repeated under
/// `errors.visibility`.
#[laravel::input]
#[validate(anyone)]
#[derive(Debug, Default)]
struct UpdateDomainVisibility {
    visibility: Option<String>,
}
/// `present($productKey)`: the four keys the SPA reads, in PHP's order.
fn present(product_key: &str, visibility: DomainVisibility) -> serde_json::Value {
    serde_json::json!({
        "key": product_key,
        "label": ProductNames::label(product_key),
        "visibility": visibility.as_str(),
        "beta_role": ProductNames::beta_role(product_key),
    })
}

/// A guessed key that the registry knows under another spelling (`archivd` → `Archivd`),
/// so the list's own link round-trips; an unknown key is left as submitted for the `404`.
fn resolve_key(domains: &DomainManager, submitted: &str) -> String {
    if domains.is_registered(submitted) {
        return submitted.to_owned();
    }

    domains
        .normalize_name(submitted)
        .ok()
        .filter(|normalized| domains.is_registered(normalized))
        .unwrap_or_else(|| submitted.to_owned())
}

fn invalid_visibility(request: &Request) -> Response {
    let message = localization::get(&locale(request), "domain-access.invalid_visibility");

    // `new Enum(DomainVisibility::class)` fails the `visibility` attribute, so the 422's
    // `message` is the first (only) error and `errors.visibility` repeats it.
    IntoResponse::into_response((
        laravel::http::StatusCode::UNPROCESSABLE_ENTITY,
        Json(serde_json::json!({
            "message": message,
            "errors": { "visibility": [message] },
        })),
    ))
}

/// `ApiResponder::success($data, __('domain-access.…'))`.
fn success(request: &Request, data: serde_json::Value, key: &str) -> Response {
    let message = localization::get(&locale(request), key);
    envelope::success(Some(data), Some(message), 200)
}

fn error(request: &Request, message: String, code: u16) -> Response {
    let _ = request;
    envelope::error(message, code, None)
}

fn server_error(error: laravel::Error) -> Response {
    envelope::error(error.to_string(), 500, None)
}

/// `__()` in the request's locale, exactly as `SetLocale` resolved it a moment ago.
fn locale(request: &Request) -> String {
    localization::LocaleRequest {
        stored: None,
        spa_header: request.header("x-spa-locale").map(str::to_owned),
        cookie: request.cookie("locale"),
    }
    .resolve()
}

/// `product_domain_visibilities`, and the role questions the gate asks — until the RBAC
/// cache is the one answering them.
///
/// The store keeps the visibility rows in-process (`ProductDomainVisibility::query()` in
/// PHP) and the privileged roles in a settable table, so a test can promote a reader
/// without an Identity model existing yet.
#[derive(Default)]
pub struct RegistryStore {
    rows: Mutex<BTreeMap<String, DomainVisibility>>,
    privileges: OnceLock<Mutex<BTreeMap<String, BTreeSet<String>>>>,
}

impl RegistryStore {
    pub fn grant_role(&self, user_id: &str, role: &str) {
        self.privileges
            .get_or_init(|| Mutex::new(BTreeMap::new()))
            .lock()
            .expect("privileges")
            .entry(user_id.to_owned())
            .or_default()
            .insert(role.to_owned());
    }
}

#[async_trait]
impl AccessStore for RegistryStore {
    async fn visibilities(&self) -> laravel::Result<Vec<VisibilityRow>> {
        Ok(self
            .rows
            .lock()
            .expect("rows")
            .iter()
            .map(|(product_key, visibility)| VisibilityRow {
                product_key: product_key.clone(),
                visibility: *visibility,
            })
            .collect())
    }

    async fn save_visibility(&self, row: &VisibilityRow) -> laravel::Result<()> {
        self.rows
            .lock()
            .expect("rows")
            .insert(row.product_key.clone(), row.visibility);

        Ok(())
    }

    async fn has_any_role(&self, user_id: &str, roles: &[&str]) -> laravel::Result<bool> {
        let held = self.privileges.get_or_init(|| Mutex::new(BTreeMap::new()));
        let held = held.lock().expect("privileges");

        Ok(roles
            .iter()
            .any(|role| held.get(user_id).is_some_and(|set| set.contains(*role))))
    }

    async fn has_role(&self, user_id: &str, role: &str) -> laravel::Result<bool> {
        self.has_any_role(user_id, &[role]).await
    }

    async fn can(&self, _user_id: &str, _permission: &str) -> laravel::Result<bool> {
        Ok(false)
    }
}
