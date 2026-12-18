use laravel::http::{Next, Request, Response, middleware};
use laravel::time::Timestamp;

use core_navigation::repository::Viewer;
use core_platform::identity::auth::JwtEngine;

use crate::config::Jwt;

/// What a verified bearer token puts on the request: the viewer the tree's gates read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiViewer(pub Viewer);

/// `jwt.optional`, ported from `JwtOptionalAuthenticate`.
///
/// A request with no `Authorization: Bearer` header stays a guest and the handler runs; a
/// token that verifies replaces the guest with its subject; a token that does not verifies
/// is swallowed exactly as PHP swallows it, and the request continues as a guest.
///
/// The 401 for an unverifiable token belongs to `auth:api`, and PHP reaches it only after
/// route-model binding ran — `GET /navigation/menus/{menu}` with a junk token answers
/// `404 Data not found.` for an id that is not a row because the binding throws first. A
/// middleware that rejected the token here would answer `401` before the handler could
/// bind, so the routes behind `auth:api` ask
/// [`crate::http::middleware::authenticated::authenticated`] themselves, after binding.
#[middleware]
pub async fn optional_authenticate(mut request: Request, next: Next) -> Response {
    if *request.method() == laravel::http::Method::OPTIONS {
        return next.run(request).await;
    }

    let Some(token) = credential(&request) else {
        return next.run(request).await;
    };

    let engine = JwtEngine::new(laravel::config().section::<Jwt>().rules());
    let Ok(claims) = engine.decode(token, Timestamp::now()) else {
        return next.run(request).await;
    };

    request
        .extensions_mut()
        .insert(ApiViewer(Viewer::signed_in(claims.sub, Vec::new())));

    next.run(request).await
}

/// The credential as PHP's `bearerToken()` reads it.
fn credential(request: &Request) -> Option<&str> {
    let value = request.header("authorization")?;
    let (scheme, token) = value.split_once(' ')?;
    (scheme.trim().eq_ignore_ascii_case("bearer") && !token.trim().is_empty()).then_some(token.trim())
}
