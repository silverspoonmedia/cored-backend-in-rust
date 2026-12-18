/// `App\Support\Broadcasting\BroadcastAuthEndpoint`: the single source of truth for the
/// browser-facing broadcast auth endpoint.
///
/// PHP's `withRouting(channels: ...)` registers a second `POST /broadcasting/auth` under the
/// `web` group (session + CSRF). That twin is not CORS-covered, so any client that resolves
/// the auth URL without the `/api/v1` prefix sees an opaque browser CORS error instead of the
/// real status. Every server-issued client config reads [`BroadcastAuthEndpoint::url`], so the
/// route definition and the Echo `authEndpoint` can never drift.
pub struct BroadcastAuthEndpoint;

impl BroadcastAuthEndpoint {
    /// Version prefix of the API surface (`bootstrap/app.php`).
    pub const API_PREFIX: &'static str = "api/v1";

    /// Path relative to the API prefix (used inside the route group).
    pub const SUBPATH: &'static str = "broadcasting/auth";

    /// Absolute app path, e.g. `api/v1/broadcasting/auth`.
    pub const PATH: &'static str = "api/v1/broadcasting/auth";

    /// Absolute URL clients should POST to. PHP's `url()` prefixes the application root, so a
    /// `base` with a trailing slash is trimmed rather than doubled.
    pub fn url(base: &str) -> String {
        format!("{}/{}", base.trim_end_matches('/'), Self::PATH)
    }
}
