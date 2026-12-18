//! The credential surface's wire: validation and the guard's answers, before any service.
//!
//! F1h ported the services (`AuthService`, TOTP, the sealed OAuth state, the throttle) and
//! `crates/core-platform/tests/auth.rs` proves them. What a guest can reach without them is
//! this module: the 422 an empty credential body gets, in PHP's rule order and with its
//! `errors` map, and the guard's `401` split for a request that carries no token versus one
//! that carries an unverifiable token.
//!
//! A body that validates is refused `501` on purpose: the flow it would start (a login, a
//! reset mail, a TOTP confirmation) owns stores the host has not bound yet. A `501` is loud
//! in the parity run, which is the property a silent `404` placeholder lacks.

use laravel::http::{Request, Response};

use core_platform::identity::auth::requests::{
    ForgotPassword, Login, Register, ResetPassword, TwoFactorLogin,
};
use core_platform::identity::requests::FieldErrors;
use core_platform::settings::Incoming;
use core_platform::support::envelope;

use crate::http::handlers::navigation::{body_object, locale};

/// `POST /api/v1/auth/login`.
pub async fn login(request: Request) -> Response {
    with_body(&request, |body, locale| {
        Login::validate(&Incoming::Json(body), false, locale).map(|_| ())
    })
    .await
}

/// `POST /api/v1/auth/register`: the `unique:users` lookup belongs to a store, so the e-mail
/// reads as free here; a body that passes is refused until F7 binds that store.
pub async fn register(request: Request) -> Response {
    with_body(&request, |body, locale| {
        Register::validate(&Incoming::Json(body), false, false, locale).map(|_| ())
    })
    .await
}

/// `POST /api/v1/auth/forgot-password`.
pub async fn forgot_password(request: Request) -> Response {
    with_body(&request, |body, locale| {
        ForgotPassword::validate(&Incoming::Json(body), false, locale).map(|_| ())
    })
    .await
}

/// `POST /api/v1/auth/reset-password`.
pub async fn reset_password(request: Request) -> Response {
    with_body(&request, |body, locale| {
        ResetPassword::validate(&Incoming::Json(body), false, locale).map(|_| ())
    })
    .await
}

/// `POST /api/v1/auth/two-factor/login`.
pub async fn two_factor_login(request: Request) -> Response {
    with_body(&request, |body, locale| {
        TwoFactorLogin::validate(&Incoming::Json(body), false, locale).map(|_| ())
    })
    .await
}

/// The one refusal a guest meets behind `auth:api`: PHP's guard message for the credential
/// the request did (or did not) present. A handler that binds `{menu}` first calls this
/// second, so an id that is not a row still answers PHP's `404` before the guard speaks.
pub fn require_bearer(request: &Request) -> Option<Response> {
    match request.bearer_token() {
        Some(_) => None,
        None => Some(crate::http::errors::envelope(401, "api/auth.bearer_required")),
    }
}

/// `auth:api`'s 401 for a request the guard refuses, or `None` when it continues.
///
/// The message splits on whether the caller presented a credential, as PHP's
/// `AuthenticationException` branch does. A handler behind `auth:api` calls this itself
/// once its route-model binding ran, so an unknown id still answers `404` first.
pub fn guard_refusal(request: &Request) -> Option<Response> {
    crate::http::middleware::authenticated::refusal(request)
}

/// The one refusal a guest meets behind `auth:api`: PHP's guard message for the credential
/// the request did (or did not) present.
pub async fn guard_401(request: Request) -> Response {
    let key = if request.bearer_token().is_some() {
        "api/auth.token_invalid"
    } else {
        "api/auth.bearer_required"
    };

    crate::http::errors::envelope(401, key)
}

/// Read the JSON body, run one request's rules, and answer its 422 or the `501` behind it.
async fn with_body<F>(request: &Request, rules: F) -> Response
where
    F: FnOnce(serde_json::Value, &str) -> Result<(), FieldErrors>,
{
    let locale = locale(request);
    let body = match body_object(request).await {
        Ok(body) => body,
        Err(response) => return response,
    };

    match rules(body, &locale) {
        Ok(()) => envelope::error("Not implemented.".to_owned(), 501, None),
        Err(errors) => errors.into_response(&locale),
    }
}
