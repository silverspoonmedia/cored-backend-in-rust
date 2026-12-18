//! `App\Support\Auth\SpaAuthCookie` + `SpaCsrf`: the two cookies the SPA survives on.
//!
//! The SPA is a different origin from this API and authenticates every data request by
//! letting the browser attach a cross-site cookie, so the JWT cookie is
//! `SameSite=None; Secure` behind the `__Host-` prefix — no `Domain`, `Path=/`, which is
//! what makes the prefix legal and stops a sibling host from planting one.
//!
//! The CSRF cookie is the double submit's second half: JavaScript must read it (so not
//! `HttpOnly`) and echo it in `X-CSRF-Token`. It lives for the session, which is how a
//! browser's own cookie handling spells "until the tab set closes".
//!
//! PHP builds these with `cookie()->make(..., minutes: …)`, counting in minutes and
//! deleting with `-1`. The port hands the response `Max-Age` seconds instead, which is the
//! same instruction in the wire's own unit.

use laravel::cookie::{Cookie, SameSite};
use laravel::time::ToSpan;

/// `SpaAuthCookie::NAME`.
pub const AUTH_COOKIE_NAME: &str = "__Host-spa_jwt";

/// `SpaCsrf::COOKIE_NAME`.
pub const CSRF_COOKIE_NAME: &str = "__Host-spa_csrf";

/// `SpaCsrf::HEADER`.
pub const CSRF_HEADER: &str = "X-CSRF-Token";

/// `SpaAuthCookie::make($token, $ttlSeconds)`: `ceil(seconds / 60)` minutes of life.
///
/// PHP rounds up because its API is in minutes; a token issued for 90 seconds gets two
/// minutes, which is slack a caller never sees because the JWT's own `exp` still refuses it.
pub fn auth_cookie(token: &str, ttl_seconds: i64) -> Cookie {
    Cookie::new(AUTH_COOKIE_NAME, token)
        .max_age(ceil_minutes(ttl_seconds).minutes())
        .path("/")
        .secure(true)
        .http_only(true)
        .same_site(SameSite::None)
}

/// `SpaAuthCookie::forget()`: the same cookie, empty, already expired.
pub fn forget_auth_cookie() -> Cookie {
    Cookie::new(AUTH_COOKIE_NAME, "")
        .max_age(0.seconds())
        .path("/")
        .secure(true)
        .http_only(true)
        .same_site(SameSite::None)
}

/// `SpaCsrf::makeCookie($token)`: a session cookie JavaScript may read.
pub fn csrf_cookie(token: &str) -> Cookie {
    Cookie::new(CSRF_COOKIE_NAME, token)
        .path("/")
        .secure(true)
        .http_only(false)
        .same_site(SameSite::None)
}

/// `(int) ceil($ttlSeconds / 60)`.
fn ceil_minutes(ttl_seconds: i64) -> i64 {
    if ttl_seconds <= 0 {
        return 0;
    }

    (ttl_seconds + 59) / 60
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(cookie: Cookie) -> String {
        let raw: ::cookie::Cookie<'static> = cookie.into();

        raw.to_string()
    }

    #[test]
    fn a_token_lives_for_whole_minutes_rounded_up() {
        assert_eq!(ceil_minutes(14400), 240);
        assert_eq!(ceil_minutes(90), 2);
        assert_eq!(ceil_minutes(0), 0);
    }

    #[test]
    fn the_auth_cookie_is_host_only_secure_and_http_only() {
        let header = rendered(auth_cookie("jwt", 14400));

        assert!(header.starts_with("__Host-spa_jwt=jwt"), "{header}");
        assert!(header.contains("Max-Age=14400"), "{header}");
        assert!(header.contains("Path=/"), "{header}");
        assert!(header.contains("Secure"), "{header}");
        assert!(header.contains("HttpOnly"), "{header}");
        assert!(header.contains("SameSite=None"), "{header}");
        assert!(
            !header.contains("Domain="),
            "a __Host- cookie may not name a domain: {header}"
        );
    }

    #[test]
    fn forgetting_the_auth_cookie_expires_it() {
        let header = rendered(forget_auth_cookie());

        assert!(header.starts_with("__Host-spa_jwt=;"), "{header}");
        assert!(header.contains("Max-Age=0"), "{header}");
    }

    #[test]
    fn the_csrf_cookie_is_readable_by_javascript() {
        let header = rendered(csrf_cookie("nonce"));

        assert!(header.starts_with("__Host-spa_csrf=nonce"), "{header}");
        assert!(!header.contains("HttpOnly"), "the SPA must read it: {header}");
        assert!(header.contains("Secure"), "{header}");
        assert!(!header.contains("Max-Age"), "a session cookie carries no age: {header}");
    }
}
