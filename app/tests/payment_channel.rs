use laravel::testing::prelude::*;

/// F5c-4's channel surface, pinned from the oracle
/// (`vendor/silverspoonmedia/billing/routes/payment-gateway.php`).
///
/// `{code}` is a plain string the controller looks up itself, so nothing binds before the
/// guard: a guest on any channel read or write is `auth:api`'s `401`, never a binding's `404`.
/// `{route}` is declared `whereUuid`, so a segment that is not a uuid never matches the route
/// (`404 Resource not found.`) even without a credential, while a uuid that is not a row answers
/// the guard first (`401`) and only then the controller's `findOrFail()` (`404 Data not found.`).
///
/// The differential run (`tools/parity/cases/16-channel.yml`) compares each of these against PHP.
#[laravel::test]
async fn the_channel_routes_answer_the_guard_before_any_row_is_read(app: Application) {
    for method in ["get", "put"] {
        let response = match method {
            "get" => app.get("/api/v1/payment-channels/va_bca"),
            _ => app.put("/api/v1/payment-channels/va_bca"),
        };

        response
            .header("x-spa-origin", "1")
            .await
            .assert_status(401)
            .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));
    }

    app.get("/api/v1/payment-channels")
        .header("x-spa-origin", "1")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));

    app.post("/api/v1/payment-channels/sync-policy")
        .header("x-spa-origin", "1")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));
}

/// `whereUuid('route')` refuses the segment before the guard ever runs.
#[laravel::test]
async fn a_non_uuid_route_segment_is_the_routers_own_miss(app: Application) {
    app.put("/api/v1/payment-channel-routes/abc")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Resource not found." }));

    app.put("/api/v1/payment-channel-routes/01a26ef2-1413-76d4-9a1d-73795d16cc00")
        .header("x-spa-origin", "1")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));
}

/// The admin scope of the list is a second permission, not a second route: a credential the
/// guard accepts but the policy refuses answers the permission middleware's `403`.
#[laravel::test]
async fn the_list_rejects_an_unverifiable_credential_before_the_scope_check(app: Application) {
    app.get("/api/v1/payment-channels?scope=admin")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Token is invalid." }));
}
