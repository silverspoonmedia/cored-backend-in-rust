use laravel::http::Method;
use laravel::prelude::*;

use crate::http::handlers::admin_domain_access;
use crate::http::handlers::admin_settings;
use crate::http::handlers::audit;
use crate::http::handlers::auth;
use crate::http::handlers::currency;
use crate::http::handlers::invoice;
use crate::http::handlers::navigation;
use crate::http::handlers::notification;
use crate::http::handlers::payment_channel;
use crate::http::handlers::payment_gateway;
use crate::http::handlers::service;
use crate::http::handlers::subscription;
use crate::http::middleware::authenticated::authenticated;
use crate::http::middleware::optional_authenticate::optional_authenticate;
use crate::http::middleware::require_spa_request_header::require_spa_request_header;
use crate::http::middleware::set_locale::set_locale;

/// Versioned API routes: mounted at `/api/v1` here, matching the PHP prefix.
///
/// Until Identity lands, every data route owes the client `auth:api`'s behaviour rather
/// than a handler of its own: a guest gets the guard's 401, a request with a credential
/// gets the token's rejection. The table below is the oracle's registered surface
/// (`php artisan route:list`), so any route the SPA can call today answers exactly as PHP
/// does while the ports are built one `tools/parity/baseline/route-lock.yml` entry at a
/// time — and `route-lock` fails if this table and the lock disagree.
///
/// Each domain deletes its rows from the table as it registers the real routes; a row
/// that stays after its domain shipped is a registered shape without a handler, which is
/// the parity defect this table exists to make impossible to miss.
pub fn routes(route: &mut Router) {
    route
        .prefix("/api/v1")
        .middleware(require_spa_request_header)
        .group(|route| {
            let _ = route.middleware(set_locale);

            route.fallback(not_found);

            // The oracle's guest surface: no token, and a 404 until the port lands.
            for (methods, uri) in GUEST {
                if is_ported(uri) || is_guest_ported(uri) {
                    continue;
                }

                route.on(methods, uri, unported);
            }

            // The credential requests F1h's rules answer: a malformed body is PHP's 422.
            route.post("/auth/login", auth::login);
            route.post("/auth/register", auth::register);
            route.post("/auth/forgot-password", auth::forgot_password);
            route.post("/auth/reset-password", auth::reset_password);
            route.post("/auth/two-factor/login", auth::two_factor_login);

            // `jwt.optional`: a guest sees the tree, a token narrows it to its viewer.
            route
                .middleware(optional_authenticate)
                .group(|route| {
                    route.get("/navigation/menus", navigation::index);
                    route.get("/navigation/menus/layouts", navigation::layouts);
                });

            // F2's admin surface. PHP binds `{menu}` through route-model binding before
            // `auth:api` runs, so an id that is not a row answers `404 Data not found.` even
            // to a guest; the guard middleware must not pre-empt that, which is why these
            // rows sit outside the guarded group and the handlers ask the token themselves.
            // `jwt.optional` is what turns a credential into the viewer those checks read.
            route
                .middleware(optional_authenticate)
                .group(|route| {
                    route.get("/navigation/menus/list", navigation::list);
                    route.get("/navigation/menus/trashed", navigation::trashed);
                    route.get("/navigation/menus/{menu}", navigation::show);
                    route.post("/navigation/menus", navigation::store);
                    route.put("/navigation/menus/{menu}", navigation::update);
                    route.patch("/navigation/menus/{menu}", navigation::update);
                    route.delete("/navigation/menus/{menu}", navigation::destroy);
                    route.post("/navigation/menus/{menu}/restore", navigation::restore);
                    route.get("/navigation/lookups/menus", navigation::lookup_menus);
                });

            // The oracle's `auth:api` surface, through the placeholder guard. The guard
            // answers before a handler runs, so the handler here is only the row's shape.
            route.middleware(authenticated).group(|route| {
                for (methods, uri) in AUTHENTICATED {
                    if is_ported(uri) || is_handled(uri) {
                        continue;
                    }

                    if is_auth_guarded(uri) {
                        route.on(methods, uri, auth::guard_401);
                        continue;
                    }

                    route.on(methods, uri, placeholder);
                }

                // `POST /broadcasting/auth` — `routes/channels.php` behind `auth:api`. The
                // route lives under `/api/v1` (never the framework's CSRF-guarded web twin)
                // so it is CORS-covered, exactly as `BroadcastAuthEndpoint` promises every
                // client config it hands out. Its body is F7's wiring; until then the guard
                // answers every attempt, which is what the group around this row already does.
                route.post("/broadcasting/auth", placeholder);

                route.get("/broadcasting/auth", auth::guard_401);
                route.get("/admin/settings/{group}", admin_settings::show);
                route.put("/admin/settings/{group}", admin_settings::update);

                route.get("/admin/domain-access", admin_domain_access::index);
                route.put("/admin/domain-access/{productKey}", admin_domain_access::update);

                // F3: the bell feed and the admin audience screen. PHP binds `{notification}`
                // before `auth:api`, so an unknown id answers `404` to a guest too; the handler
                // reads the row, then asks the credential and the permission itself.
                route
                    .middleware(optional_authenticate)
                    .group(|route| {
                        route.get("/notifications", notification::index);
                        route.get("/notifications/unread-count", notification::unread_count);
                        route.post("/notifications/read-all", notification::mark_all_as_read);
                        route.get("/admin/notification-audiences", notification::audiences_index);
                        route.get("/admin/notification-audiences/{type}", notification::audiences_show);
                        route.put("/admin/notification-audiences/{type}", notification::audiences_update);
                    });
            });

            // F4: the audit readers. PHP matches `{activity}` with `whereNumber` and
            // `{errorLog}`/`{user}` with `whereUuid` before `auth:api` runs, so a path that does
            // not match is the router's `404` and a matching id that is not a row is the
            // binding's `404` — the handlers ask the guard and the permission themselves, after
            // both checks, exactly as the oracle's order answers.
            route
                .middleware(optional_authenticate)
                .group(|route| {
                    route.get("/activity-logs", audit::activity_logs_index);
                    route.get("/activity-logs/{activity}", audit::activity_logs_show);
                    route.get("/users/{user}/activity-logs", audit::users_activity_logs);
                    route.get("/error-logs", audit::error_logs_index);
                    route.get("/error-logs/{errorLog}", audit::error_logs_show);
                    route.patch("/error-logs/{errorLog}/status", audit::error_logs_update_status);
                });

            // F5a: the currency admin list and the settlement switch. No route parameter is
            // bound before the guard, so the handlers ask `jwt.optional` (which turns a
            // credential into the viewer their permission checks read) then the guard itself.
            route
                .middleware(optional_authenticate)
                .group(|route| {
                    route.get("/currencies", currency::index);
                    route.put("/currencies/{code}", currency::update);
                });

            // F5b: the service catalog, its options, the checkout entry, and the addon quantity
            // edit. `{service}` / `{purchase}` bind before the guard so an unknown id is `404`;
            // every handler asks the credential and the permission itself.
            route
                .middleware(optional_authenticate)
                .group(|route| {
                    route.get("/services", service::index);
                    route.get("/services/options", service::options);
                    route.get("/services/{service}", service::show);
                    route.post("/services", service::store);
                    route.put("/services/{service}", service::update);
                    route.delete("/services/{service}", service::destroy);
                    route.post("/services/{service}/checkout", service::checkout_service);
                    route.get("/service-purchases/{purchase}", service::purchase_show);
                    route.patch(
                        "/service-purchases/{purchase}/quantity",
                        service::purchase_update_quantity,
                    );
                });

            // F5c: the invoice list, its CSV export, the single-invoice read, and the finance
            // income reads. `{invoice}` binds before the guard (`whereUuid` + `findOrFail`), so
            // an unknown id is `404` even to a guest; `/invoices/export` registers first so the
            // literal segment wins over the parameter.
            route
                .middleware(optional_authenticate)
                .group(|route| {
                    route.get("/invoices/export", invoice::export);
                    route.get("/invoices", invoice::index);
                    route.get("/invoices/{invoice}", invoice::show);
                    route.get("/invoices/{invoice}/checkout-channels", invoice::checkout_channels);
                    route.post("/invoices/{invoice}/channel-checkout", invoice::channel_checkout);
                    route.get("/payments/income", invoice::income_overview);
                    route.get("/payments/income/invoices", invoice::income_invoices);
                });

            // F5c-6: the gateway registry admin. `{payment_gateway}` is an implicit binding, so an
            // unknown id is `404 Data not found.` before the guard on show/update/destroy; index
            // and store bind nothing and the guard speaks first.
            route
                .middleware(optional_authenticate)
                .group(|route| {
                    route.get("/payment-gateways", payment_gateway::index);
                    route.post("/payment-gateways", payment_gateway::store);
                    route.get("/payment-gateways/{payment_gateway}", payment_gateway::show);
                    route.put("/payment-gateways/{payment_gateway}", payment_gateway::update);
                    route.delete("/payment-gateways/{payment_gateway}", payment_gateway::destroy);
                });

            // F5c-4: the channel admin screen. `{code}` is a plain string the handler looks up
            // itself, so the guard speaks before any row read; `{route}` is `whereUuid` (a
            // non-uuid never matches) but the row it names answers the rules, not the binder.
            route
                .middleware(optional_authenticate)
                .group(|route| {
                    route.get("/payment-channels", payment_channel::index);
                    route.get("/payment-channels/{code}", payment_channel::show);
                    route.put("/payment-channels/{code}", payment_channel::update);
                    route.put(
                        "/payment-channel-routes/{route}",
                        payment_channel::update_route,
                    );
                    route.post("/payment-channels/sync-policy", payment_channel::sync_policy);
                });

            // F5c-5: the gateway subscription mirror. `{subscription}` is `whereUuid` and an
            // implicit route-model binding, so the non-uuid miss is the router's and the
            // unknown-uuid miss is the binding's `404 Data not found.` — both before the guard.
            // `index` and `store` bind nothing, so their guard speaks first.
            route
                .middleware(optional_authenticate)
                .group(|route| {
                    route.get("/subscriptions", subscription::index);
                    route.get("/subscriptions/{subscription}", subscription::show);
                    route.post("/subscriptions", subscription::store);
                    route.put("/subscriptions/{subscription}", subscription::update);
                    route.patch("/subscriptions/{subscription}", subscription::update);
                    route.delete("/subscriptions/{subscription}", subscription::destroy);
                });

            // `POST /notifications/{notification}/read`: the binding runs before `auth:api`, so
            // the row must exist before the guard answers; an unknown id is PHP's `404`.
            route.get("/notifications/{notification}", unported);
            route
                .middleware(optional_authenticate)
                .group(|route| {
                    route.post("/notifications/{notification}/read", notification::mark_as_read);
                });
        });
}

const GET: &[Method] = &[Method::GET];
const POST: &[Method] = &[Method::POST];
const PUT: &[Method] = &[Method::PUT];
const PATCH: &[Method] = &[Method::PATCH];
const PUT_PATCH: &[Method] = &[Method::PUT, Method::PATCH];
const DELETE: &[Method] = &[Method::DELETE];

/// PHP answers these without a token.
const GUEST: &[(&[Method], &str)] = &[
    (POST, "/auth/register"),
    (POST, "/auth/login"),
    (POST, "/auth/two-factor/login"),
    (POST, "/auth/forgot-password"),
    (POST, "/auth/reset-password"),
    (GET, "/csrf"),
    (GET, "/auth/email/verify/{id}/{hash}"),
    // `jwt.optional`: a guest gets the tree, a token narrows it to its viewer.
    (GET, "/navigation/menus"),
    (GET, "/navigation/menus/layouts"),
    // The two provider callbacks are registered on the browser group but exempt from the SPA
    // marker; their signature is the real gate.
    (&[Method::GET, Method::POST], "/payments/providers/midtrans/webhook"),
    (&[Method::GET, Method::POST], "/payments/providers/ipaymu/webhook"),
];

/// The oracle's `auth:api` surface, in registration order.
const AUTHENTICATED: &[(&[Method], &str)] = &[
    (POST, "/auth/logout"),
    (POST, "/auth/refresh"),
    (GET, "/auth/me"),
    (POST, "/auth/locale"),
    (POST, "/auth/email/verification-notification"),
    (PUT, "/auth/password"),
    (POST, "/auth/two-factor/setup"),
    (POST, "/auth/two-factor/confirm"),
    (POST, "/auth/two-factor/disable"),
    (GET, "/auth/discord/authorize-url"),
    (GET, "/profile/connections"),
    (POST, "/profile/connections/{oauth_provider}/sync"),
    (DELETE, "/profile/connections/{oauth_provider}"),
    (GET, "/users/assignable-roles"),
    (GET, "/users"),
    (POST, "/users"),
    (GET, "/users/{user}"),
    (PUT_PATCH, "/users/{user}"),
    (DELETE, "/users/{user}"),
    (GET, "/lookups/users"),
    (GET, "/lookups/roles"),
    (GET, "/admin/ping"),
    (GET, "/navigation/lookups/menus"),
    (GET, "/navigation/menus/list"),
    (GET, "/navigation/menus/trashed"),
    (GET, "/navigation/menus/{menu}"),
    (POST, "/navigation/menus"),
    (PUT_PATCH, "/navigation/menus/{menu}"),
    (DELETE, "/navigation/menus/{menu}"),
    (POST, "/navigation/menus/{menu}/restore"),
    (GET, "/admin/notification-audiences"),
    (GET, "/admin/notification-audiences/{type}"),
    (PUT, "/admin/notification-audiences/{type}"),
    (GET, "/notifications"),
    (GET, "/notifications/unread-count"),
    (POST, "/notifications/read-all"),
    (POST, "/notifications/{notification}/read"),
    (GET, "/activity-logs"),
    (GET, "/activity-logs/{activity}"),
    (GET, "/users/{user}/activity-logs"),
    (GET, "/error-logs"),
    (GET, "/error-logs/{errorLog}"),
    (PATCH, "/error-logs/{errorLog}/status"),
    (GET, "/payment-gateways"),
    (POST, "/payment-gateways"),
    (GET, "/payment-gateways/{payment_gateway}"),
    (PUT_PATCH, "/payment-gateways/{payment_gateway}"),
    (DELETE, "/payment-gateways/{payment_gateway}"),
    (GET, "/invoices/export"),
    (GET, "/invoices"),
    (GET, "/payments/income"),
    (GET, "/payments/income/invoices"),
    (GET, "/invoices/{invoice}"),
    (POST, "/invoices/{invoice}/channel-checkout"),
    (GET, "/invoices/{invoice}/checkout-channels"),
    (GET, "/payment-channels"),
    (GET, "/payment-channels/{code}"),
    (PUT, "/payment-channels/{code}"),
    (PUT, "/payment-channel-routes/{route}"),
    (POST, "/payment-channels/sync-policy"),
    (GET, "/subscriptions"),
    (GET, "/subscriptions/{subscription}"),
    (POST, "/subscriptions"),
    (PUT_PATCH, "/subscriptions/{subscription}"),
    (DELETE, "/subscriptions/{subscription}"),
    (POST, "/payments/providers/midtrans/snap/token"),
    (POST, "/payments/providers/midtrans/transactions/charge"),
    (GET, "/payments/providers/midtrans/transactions/{orderId}"),
    (POST, "/payments/providers/midtrans/transactions/{orderId}/cancel"),
    (POST, "/payments/providers/midtrans/transactions/{orderId}/expire"),
    (POST, "/payments/providers/midtrans/transactions/{orderId}/refund"),
    (POST, "/payments/providers/midtrans/transactions/{orderId}/approve"),
    (POST, "/payments/providers/midtrans/transactions/{orderId}/deny"),
    (POST, "/payments/providers/midtrans/invoices/{invoice}/sync-status"),
    (POST, "/payments/providers/ipaymu/snap/token"),
    (POST, "/payments/providers/ipaymu/transactions/charge"),
    (GET, "/payments/providers/ipaymu/transactions/{orderId}"),
    (POST, "/payments/providers/ipaymu/invoices/{invoice}/sync-status"),
    (GET, "/currencies"),
    (PUT, "/currencies/{code}"),
    (GET, "/services"),
    (GET, "/services/options"),
    (POST, "/services"),
    (GET, "/services/{service}"),
    (PUT, "/services/{service}"),
    (DELETE, "/services/{service}"),
    (POST, "/services/{service}/checkout"),
    (GET, "/service-purchases/{purchase}"),
    (PATCH, "/service-purchases/{purchase}/quantity"),
    (GET, "/inference/model-cards"),
    (POST, "/inference/model-cards"),
    (GET, "/inference/model-cards/{model_card}"),
    (PUT_PATCH, "/inference/model-cards/{model_card}"),
    (DELETE, "/inference/model-cards/{model_card}"),
    (GET, "/inference/providers"),
    (POST, "/inference/providers"),
    (GET, "/inference/providers/{provider}"),
    (PUT_PATCH, "/inference/providers/{provider}"),
    (DELETE, "/inference/providers/{provider}"),
    (PUT, "/inference/providers/{provider}/rates"),
    (GET, "/inference/usage/overview"),
    (GET, "/inference/usage-events"),
    (GET, "/ai/connections"),
    (GET, "/ai/connections/{connection}"),
    (POST, "/ai/connections"),
    (PATCH, "/ai/connections/{connection}"),
    (DELETE, "/ai/connections/{connection}"),
    (POST, "/ai/connections/{connection}/default"),
    (POST, "/ai/connections/{connection}/test"),
    (POST, "/batch"),
    (POST, "/broadcasting/auth"),
    (GET, "/admin/domain-access"),
    (PUT, "/admin/domain-access/{productKey}"),
    (GET, "/product-activations"),
    (GET, "/product-activations/{productKey}"),
    (GET, "/admin/product-activations/products"),
    (GET, "/admin/product-activations/products/{productKey}"),
    (GET, "/admin/product-activations/products/{productKey}/users/{userId}"),
    (GET, "/admin/product-activations"),
    (GET, "/admin/product-activations/stats"),
    (GET, "/admin/product-activations/{productActivation}"),
    (POST, "/admin/product-activations/{productActivation}/approve"),
    (POST, "/admin/product-activations/{productActivation}/reject"),
    (POST, "/admin/product-activations/{productActivation}/suspend"),
    (POST, "/admin/product-activations/{productActivation}/reactivate"),
    (GET, "/admin/settings/groups"),
    (GET, "/admin/settings/{group}"),
    (PUT, "/admin/settings/{group}"),
    (GET, "/core-hub/entitlement"),
];

/// A row a domain has since claimed: its handler is registered above instead of the
/// placeholder, so the row stays as the record of the oracle's surface and only the body
/// moves. A path that claims a row without a handler is a registered route answering the
/// framework's `405`, which the parity run reports.
///
/// F1c claims the settings routes. Their bodies still refuse a reader, because PHP answers
/// them behind `view settings` / `manage settings` and Identity's RBAC cache is F1g — the
/// module documents the swap beside each handler. The lock marks them ported because the
/// shape is the oracle's; their licence is one line here and three in `admin_settings`.
fn is_ported(uri: &str) -> bool {
    matches!(
        uri,
        "/admin/settings/groups"            | "/admin/settings/{group}"
            | "/admin/domain-access"
            | "/admin/domain-access/{productKey}"
            | "/broadcasting/auth"
            | "/navigation/lookups/menus"
            | "/navigation/menus"
            | "/navigation/menus/layouts"
            | "/navigation/menus/list"
            | "/navigation/menus/trashed"
            | "/navigation/menus/{menu}"
            | "/navigation/menus/{menu}/restore"
    )
}
/// The `auth:` rows whose whole answer today is the guard: a caller without a token gets
/// PHP's `Bearer token is required.`, and one with an unverifiable token gets
/// `Token is invalid.` — the split the SPA's cold boot branches on. Their bodies are F1h's
/// services, which `crates/core-platform/tests/auth.rs` proves; F7 owns the wiring.
fn is_auth_guarded(uri: &str) -> bool {
    matches!(
        uri,
        "/auth/me"
            | "/auth/logout"
            | "/auth/refresh"
            | "/auth/two-factor/setup"
            | "/auth/discord/authorize-url"
            | "/auth/locale"
            | "/auth/password"
            | "/auth/email/verification-notification"
            | "/auth/two-factor/confirm"
            | "/auth/two-factor/disable"
            | "/profile/connections"
            | "/profile/connections/{oauth_provider}"
            | "/profile/connections/{oauth_provider}/sync"
    )
}

/// The `auth:api` rows F3 registers itself, outside the placeholder group for the same reason
/// as F2's: `{notification}` binds before the guard, and the admin surface asks `view settings`
/// and `manage settings` after the credential.
fn is_handled(uri: &str) -> bool {
    matches!(
        uri,
        "/notifications"
            | "/notifications/unread-count"
            | "/notifications/read-all"
            | "/notifications/{notification}/read"
            | "/admin/notification-audiences"
            | "/admin/notification-audiences/{type}"
            // F4's readers: registered on their own `jwt.optional` group above.
            | "/activity-logs"
            | "/activity-logs/{activity}"
            | "/users/{user}/activity-logs"
            | "/error-logs"
            | "/error-logs/{errorLog}"
            | "/error-logs/{errorLog}/status"
            // F5a's currency rows: registered on their own `jwt.optional` group above.
            | "/currencies"
            | "/currencies/{code}"
            // F5b's service rows: same group, `{service}`/`{purchase}` bound in the handler.
            | "/services"
            | "/services/options"
            | "/services/{service}"
            | "/services/{service}/checkout"
            | "/service-purchases/{purchase}"
            | "/service-purchases/{purchase}/quantity"
            // F5c's invoice rows: same group, `{invoice}` bound in the handler.
            | "/invoices"
            | "/invoices/export"
            | "/invoices/{invoice}"
            | "/invoices/{invoice}/checkout-channels"
            | "/invoices/{invoice}/channel-checkout"
            | "/payments/income"
            | "/payments/income/invoices"
            // F5c-4's channel rows: `{code}` never binds, `{route}` binds after the guard.
            | "/payment-channels"
            | "/payment-channels/{code}"
            | "/payment-channel-routes/{route}"
            | "/payment-channels/sync-policy"
            // F5c-5's subscription rows: same group, `{subscription}` bound in the handler.
            | "/subscriptions"
            | "/subscriptions/{subscription}"
            // F5c-6's gateway rows: same group, `{payment_gateway}` bound in the handler.
            | "/payment-gateways"
            | "/payment-gateways/{payment_gateway}"
    )
}

/// The `jwt.optional` rows F2 claims: registered on their own group above, with a real guard
/// where the rest of the guest surface still answers the framework's `404`.
fn is_guest_ported(uri: &str) -> bool {
    matches!(
        uri,
        "/navigation/menus"
            | "/navigation/menus/layouts"
            | "/auth/login"
            | "/auth/register"
            | "/auth/forgot-password"
            | "/auth/reset-password"
            | "/auth/two-factor/login"
    )
}

/// The handler behind the placeholder guard: it never runs, because the guard answers
/// every request first. It stays `404` so a later mis-wire is loud, not silent.
async fn placeholder() -> laravel::Result<Json<()>> {
    Err(laravel::abort(404))
}

/// A guest route that is not ported yet answers the oracle's `404` envelope.
async fn unported() -> laravel::Result<Json<()>> {
    Err(laravel::abort(404))
}

async fn not_found() -> laravel::Result<Json<()>> {
    Err(laravel::abort(404))
}
