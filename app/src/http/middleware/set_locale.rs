use laravel::http::{Next, Request, Response, middleware};

use core_platform::localization::LocaleRequest;

/// Resolve the request's locale, ported from `App\Http\Middleware\SetLocale`.
///
/// PHP's priority is: the authenticated user's `users.locale` column, then the SPA's
/// `X-SPA-Locale` hint (it always sends one), then the locale cookie, then the app default.
///
/// The stored column is the one rule still missing: the API group is stateless, so there is
/// no guard to ask for a user yet. It joins the chain with the JWT guard, which is the only
/// thing that can name the reader; until then this resolves the two headers a guest has.
///
/// `Accept-Language` is deliberately absent: PHP never consults it, so a browser asking for
/// Indonesian still gets English. The port follows the oracle, not the browser.
#[middleware]
pub async fn set_locale(request: Request, next: Next) -> Response {
    let cookie = request
        .header("cookie")
        .and_then(|cookies| cookie_value(cookies, "locale"));

    let _locale = LocaleRequest {
        stored: None,
        spa_header: request.header("x-spa-locale").map(str::to_owned),
        cookie,
    }
    .resolve();

    next.run(request).await
}

/// Read one cookie's value out of a `Cookie:` header.
fn cookie_value(cookies: &str, name: &str) -> Option<String> {
    cookies.split(';').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key.trim() == name).then(|| value.trim().to_owned())
    })
}
