use laravel::http::{Method, Next, Request, Response, middleware};

use crate::http::errors::envelope;

/// The SPA request marker, ported from `App\Http\Middleware\RequireSpaRequestHeader`.
///
/// The marker is an anti-noise signal, not authentication: a client can inspect and
/// replay it. JWT, RBAC, CSRF, throttling and the provider webhooks stay the security
/// boundaries, which is why the two webhook paths are exempt — their signature decides.
#[middleware]
pub async fn require_spa_request_header(request: Request, next: Next) -> Response {
    const HEADER: &str = "x-spa-origin";
    const VALUE: &str = "1";
    const EXEMPT: [&str; 2] = [
        "/api/v1/payments/providers/midtrans/webhook",
        "/api/v1/payments/providers/ipaymu/webhook",
    ];

    let path = request.path();
    let in_api_v1 = path == "/api/v1" || path.starts_with("/api/v1/");

    if !in_api_v1 || *request.method() == Method::OPTIONS || EXEMPT.contains(&path) {
        return next.run(request).await;
    }

    if request.header(HEADER) == Some(VALUE) {
        return next.run(request).await;
    }

    envelope(403, "api/common.spa_origin_required")
}
