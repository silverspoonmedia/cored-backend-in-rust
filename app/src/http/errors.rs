use laravel::config::Config;
use laravel::container::Registrar;
use laravel::errors::Errors;
use laravel::foundation::ServiceProvider;
use laravel::http::{IntoResponse, Json, Request, Response, StatusCode};

/// The API error envelope: the Rust counterpart of `App\Support\Http\ApiExceptionEnvelope`.
///
/// Every `/api/*` failure answers `{status: "error", message: …}`, exactly as the PHP
/// handler renders it.
///
/// **The envelope is always English, and that is parity, not an oversight.** PHP's
/// middleware priority lists `Authenticate` and `OptionalJwtAuthenticate` ahead of
/// `SetLocale`, so a 401 is thrown before the locale is resolved, and the exception
/// handler renders `__('api/auth.bearer_required')` in whatever locale the app booted
/// with. A probe of the live oracle confirms it: `X-SPA-Locale: id` on an unauthenticated
/// `GET /api/v1/currencies` still answers `Bearer token is required.` The port reads the
/// message from the `en` tree so a later phase can add `SetLocale` only where PHP has it.
///
/// It hooks `respond`, not `render`, on purpose. The framework's renderers answer first
/// where a failure is more specific than a status code — a browser guest is redirected,
/// a validation failure carries a per-field `errors` object, `APP_DEBUG` failures carry
/// their type, file and line — and PHP keeps the same exceptions. Running afterwards
/// reshapes only the bodies PHP also reshapes.
pub struct ApiExceptionEnvelope;

impl ApiExceptionEnvelope {
    pub fn register(errors: &mut Errors, _config: &Config) {
        errors.respond(move |response: Response, error: &laravel::Error, request: &Request| {
            if !is_api(request.path()) {
                return response;
            }

            let status = response.status();

            // The API has no login page and no form to flash back to; a redirect here is
            // the framework's browser answer, not a wire contract the SPA can use.
            if status.is_redirection() {
                return response;
            }

            // A validation failure owns its body shape (`errors` per field); PHP renders it.
            if status == StatusCode::UNPROCESSABLE_ENTITY {
                return response;
            }

            // A failure keeps the framework's diagnostic body while `APP_DEBUG` is on, the way
            // PHP's handler keeps its debug detail.
            if status.is_server_error() && debug_enabled() {
                return response;
            }

            let message = message_for(status, error, request);
            with_json_error(status, message)
        });
    }
}

/// Registered by the host so the envelope has one owner.
pub struct ApiErrorsProvider;

impl ServiceProvider for ApiErrorsProvider {
    fn register(&self, app: &mut Registrar) {
        let config = app.config().clone();
        ApiExceptionEnvelope::register(app.errors(), &config);
    }
}

fn is_api(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

fn debug_enabled() -> bool {
    std::env::var("APP_DEBUG")
        .map(|value| value.eq_ignore_ascii_case("true") || value == "1")
        .unwrap_or(false)
}

/// The sentence PHP answers for a status, resolved from the `en` tree.
///
/// `401` splits on whether the caller presented a credential — PHP checks `bearerToken()`
/// and answers `Bearer token is required.` to an anonymous call, `Token is invalid.` to a
/// call that carried one.
fn message_for(status: StatusCode, error: &laravel::Error, request: &Request) -> String {
    let localized = |key: &str| core_platform::localization::get(core_platform::localization::FALLBACK, key);

    match status {
        StatusCode::UNAUTHORIZED => {
            if presented_credential(request) {
                localized("api/auth.token_invalid")
            } else {
                localized("api/auth.bearer_required")
            }
        }
        StatusCode::FORBIDDEN => localized("api/common.unauthorized"),
        StatusCode::NOT_FOUND => {
            // PHP routes by attempting every path: a pattern whose segment constraint refuses
            // the value (`whereNumber('activity')`, `whereUuid('errorLog')`) never matches and
            // the router's `NotFoundHttpException` answers. A pattern that *does* match hands the
            // value to route-model binding, which misses with the model's own `Data not found.`
            match error.to_string() {
                message if message.starts_with("Data not found.") => message,
                _ => localized("api/common.resource_not_found"),
            }
        }
        StatusCode::TOO_MANY_REQUESTS => localized("api/common.too_many_requests"),
        StatusCode::METHOD_NOT_ALLOWED => localized("api/common.resource_not_found"),
        _ => localized("api/common.data_not_found"),
    }
}

fn presented_credential(request: &Request) -> bool {
    request
        .header("authorization")
        .is_some_and(|value| !value.trim().is_empty())
}

/// Rebuild a response as the envelope for `status`.
///
/// The body is rebuilt through `IntoResponse` instead of patched in place: a renderer that
/// already answered owns `content-length`, and a patched body under a stale length is a
/// truncated response on the wire.
fn with_json_error(status: StatusCode, message: String) -> Response {
    let body = serde_json::json!({ "status": "error", "message": message });

    IntoResponse::into_response((status, Json(body)))
}

/// Build an error response straight from the language tree, for middleware that fails
/// before a handler and therefore before the error pipeline runs.
pub fn envelope(status: u16, key: &str) -> Response {
    let message = core_platform::localization::get(core_platform::localization::FALLBACK, key);
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);

    with_json_error(status, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_api_paths_are_enveloped() {
        assert!(is_api("/api"));
        assert!(is_api("/api/v1/currencies"));
        assert!(!is_api("/apiary"));
        assert!(!is_api("/"));
        assert!(!is_api("/web/oauth/discord/callback"));
    }

    #[test]
    fn messages_come_from_the_english_tree() {
        assert_eq!(
            core_platform::localization::get(core_platform::localization::FALLBACK, "api/auth.bearer_required"),
            "Bearer token is required."
        );
    }
}
