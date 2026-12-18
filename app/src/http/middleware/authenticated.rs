use laravel::http::{Next, Request, Response, middleware};

use crate::http::errors::envelope;
use crate::http::middleware::optional_authenticate::ApiViewer;

/// The placeholder `auth:api`, ported from `App\Http\Middleware\Authenticate`
/// (`auth:api`) and `JwtAuthenticate`.
///
/// PHP answers a request without a bearer token with `401 Bearer token is required.` and
/// a token it cannot verify with `401 Token is invalid.` — the message is the guard's, and
/// `ApiExceptionEnvelope` shapes both into `{status: "error", message}`.
///
/// This is a placeholder in the same sense as the route table: every route Identity will
/// claim is already registered, so the SPA and the parity harness see the oracle's answer
/// on day one. The JWT guard replaces this middleware on the API group when it lands; a
/// route left behind it after that is a defect `route-lock` cannot see, so the swap is one
/// edit in `routes/api.rs`, not a hunt.
#[middleware]
pub async fn authenticated(request: Request, next: Next) -> Response {
    match refusal(&request) {
        Some(response) => response,
        None => next.run(request).await,
    }
}

/// The guard's 401 for a request that carried no verifiable credential, or `None` when the
/// request may continue.
///
/// A handler behind `auth:api` calls this itself once its own route-model binding ran, so
/// the precedence is PHP's: the binding answers `404` for an id that is not a row, and only
/// a request that bound asks the guard. The message splits on whether a credential was
/// presented, exactly as PHP's `AuthenticationException` branch does — a credential that
/// `jwt.optional` could not verify is present, so it answers `Token is invalid.`
pub(crate) fn refusal(request: &Request) -> Option<Response> {
    match request.extension::<ApiViewer>() {
        Some(viewer) if viewer.0.id.is_some() => None,
        Some(_) => Some(envelope(401, "api/auth.token_invalid")),
        None => match credential(request) {
            None => Some(envelope(401, "api/auth.bearer_required")),
            Some(_) => Some(envelope(401, "api/auth.token_invalid")),
        },
    }
}

/// The credential as PHP's `bearerToken()` reads it: `Authorization: Bearer <token>`. A
/// header naming another scheme is no credential the guard understands.
fn credential(request: &Request) -> Option<&str> {
    let value = request.header("authorization")?;
    let (scheme, token) = value.split_once(' ')?;
    (scheme.trim().eq_ignore_ascii_case("bearer") && !token.trim().is_empty()).then_some(token.trim())
}
