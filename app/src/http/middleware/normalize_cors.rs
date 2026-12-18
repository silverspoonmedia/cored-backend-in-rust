use laravel::http::{Next, Request, Response, middleware};

use crate::config::allowed_origins;

/// `App\Support\Http\StampApiCors` — the CORS contract on every response.
///
/// The framework's `HandleCors` answers the preflight; PHP's Fruitcake service is stricter on
/// ordinary answers in two ways, and this middleware restores both:
///
/// 1. **No `Origin`, no CORS.** A same-origin call — curl, the parity harness, a server-to-
///    server POST — carries no `Access-Control-*` header, because `isCorsRequest()` requires
///    `Origin`.
/// 2. **The allowlist decides.** An `Origin` off `APP_URL` / `SPA_URL` / `CORS_EXTRA_ORIGINS`
///    is dropped, never echoed. `AllowlistCorsService` re-checks `isOriginAllowed()` after
///    both of PHP's writers for exactly this reason.
///
/// Installed as global middleware, so it is the last writer on the way out.
#[middleware]
pub async fn normalize_cors(request: Request, next: Next) -> Response {
    let origin = request
        .header("origin")
        .map(|origin| origin.trim().trim_end_matches('/').to_owned());

    let mut response = next.run(request).await;

    let allowed = origin
        .as_deref()
        .is_some_and(|origin| allowed_origins().iter().any(|allowed| allowed == origin));

    strip(&mut response);
    if let (true, Some(origin)) = (allowed, origin) {
        let headers = response.headers_mut();
        if let Ok(origin) = origin.parse() {
            headers.insert("access-control-allow-origin", origin);
        }
        headers.insert("access-control-allow-credentials", "true".parse().expect("static"));
        headers.insert(
            "access-control-expose-headers",
            "Content-Disposition".parse().expect("static"),
        );
    }

    response
}

fn strip(response: &mut Response) {
    let headers = response.headers_mut();
    headers.remove("access-control-allow-origin");
    headers.remove("access-control-allow-credentials");
    headers.remove("access-control-expose-headers");
}
