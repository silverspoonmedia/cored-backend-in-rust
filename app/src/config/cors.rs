use laravel::config;
use laravel::config::cors::{Allowed, Cors};
use laravel::time::ToSpan;

/// CORS preflight answers, ported from `config/cors.php`.
///
/// The origin list is explicit — `APP_URL`, `SPA_URL` and `CORS_EXTRA_ORIGINS` — never a
/// wildcard: the SPA authenticates cross-site with `credentials: 'include'`, and a
/// credentialed wildcard is both illegal for browsers and a POST from any page.
///
/// **`credentials: false` on purpose.** This section only shapes the framework's preflight
/// answer. The framework's use of the flag on a normal response is to stamp
/// `Access-Control-Allow-Credentials: true` on *every* answer, `Origin` or not; PHP's
/// Fruitcake service skips a non-CORS request entirely. Ordinary responses are instead
/// completed by [crate::http::middleware::normalize_cors] (the `StampApiCors` counterpart),
/// which stamps the credentialed pair only for an allowlisted `Origin`.
#[config::section]
fn cors() -> Cors {
    Cors {
        // `broadcasting/auth` is a web-group route, so `api/*` does not match it; PHP lists
        // both for the same reason.
        paths: vec!["api/*".to_owned(), "broadcasting/auth".to_owned()],
        // Explicit verbs: the API serves GET/POST/PUT/PATCH/DELETE, plus the CORS preflight.
        methods: Allowed::only(["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"]),
        origins: Allowed::only(allowed_origins()),
        origin_patterns: Vec::new(),
        // Explicit header list: credentials, the CSRF header, and the SPA's two markers.
        headers: Allowed::only([
            "Authorization",
            "Content-Type",
            "Accept",
            "Accept-Language",
            "X-Requested-With",
            "X-CSRF-Token",
            "X-SPA-Origin",
            "X-SPA-Locale",
        ]),
        // The SPA's `getBlob()` reads this to name CSV/file downloads.
        exposed_headers: vec!["Content-Disposition".try_into().expect("valid header name")],
        // Cacheable preflights, so a post-login credentialed GET does not OPTIONS every call.
        max_age: Some(600.seconds().into()),
        credentials: false,
    }
}

/// `APP_URL` + `SPA_URL` + `CORS_EXTRA_ORIGINS`, exactly as PHP's `config/cors.php` builds it.
///
/// Only `CORS_EXTRA_ORIGINS` is split on commas; `SPA_URL` is appended as **one trimmed
/// value**, even when it holds a comma-separated pair. That is a defect in the PHP config,
/// and it is reproduced here on purpose: a probe of the oracle shows
/// `cors.allowed_origins` carrying `"http://localhost:5173,http://cored-frontend.test"` as a
/// single unparseable origin, so a credentialed `Origin: http://localhost:5173` gets **no**
/// `Access-Control-Allow-Origin` at all. Splitting it here would make Rust more permissive
/// than the oracle and hide a live CORS defect from the diff.
pub fn allowed_origins() -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut origins = Vec::new();

    for source in ["APP_URL", "SPA_URL"] {
        let Ok(raw) = std::env::var(source) else {
            continue;
        };
        let origin = raw.trim().trim_end_matches('/');
        if !origin.is_empty() && seen.insert(origin.to_owned()) {
            origins.push(origin.to_owned());
        }
    }

    if let Ok(raw) = std::env::var("CORS_EXTRA_ORIGINS") {
        for origin in raw.split(',') {
            let origin = origin.trim().trim_end_matches('/');
            if !origin.is_empty() && seen.insert(origin.to_owned()) {
                origins.push(origin.to_owned());
            }
        }
    }

    origins
}
