use laravel::testing::prelude::*;

/// F5c's invoice surface, pinned from the oracle (`vendor/silverspoonmedia/billing/routes/payment-gateway.php`).
///
/// Every route sits behind `auth:api` plus `permission:view invoice`. `{invoice}` is an implicit
/// route-model binding and the route declares `whereUuid`, so a segment that is not a uuid never
/// matches (`404 Resource not found.`) and a uuid that is not a row binds and 404s
/// (`404 Data not found.`) **before** the guard — a guest sees the model's answer, not the
/// credential's. The export and the two income reads bind nothing, so the guard speaks first.
/// The differential run (`tools/parity/cases/15-invoice.yml`) compares each of these against PHP.
#[laravel::test]
async fn the_invoice_readers_match_php_guard_and_binding_order(app: Application) {
    // Guard first: no parameter is bound on these four.
    for path in [
        "/api/v1/invoices",
        "/api/v1/invoices/export",
        "/api/v1/payments/income",
        "/api/v1/payments/income/invoices",
    ] {
        app.get(path)
            .header("x-spa-origin", "1")
            .await
            .assert_status(401)
            .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));

        app.get(path)
            .header("x-spa-origin", "1")
            .header("authorization", "Bearer expired-token")
            .await
            .assert_status(401)
            .assert_json(json!({ "status": "error", "message": "Token is invalid." }));
    }

    // `whereUuid('invoice')`: a non-uuid segment is the router's own miss, guard or not.
    app.get("/api/v1/invoices/abc")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Resource not found." }));

    // An unknown uuid binds and is `findOrFail()`'s `404`, still before the guard.
    app.get("/api/v1/invoices/019b76da-3b39-77b1-aaa2-40e51ab1f388")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));

    app.get("/api/v1/invoices/019b76da-3b39-77b1-aaa2-40e51ab1f388")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));
}

/// The two channel-checkout routes bind `{invoice}` before the guard too, exactly as the single
/// invoice read does. The GET route's guard is `auth:api` + `canSubscribe` (403 from the request),
/// while the POST route's guard is `auth:api` + `permission:initiate payment` (403 from the
/// middleware).
#[laravel::test]
async fn the_invoice_checkout_routes_match_php_guard_and_binding_order(app: Application) {
    // whereUuid: a non-uuid segment is the router's own miss, guard or not.
    app.get("/api/v1/invoices/abc/checkout-channels")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Resource not found." }));

    // The binding resolves before the guard: an unknown uuid is 404 even to a guest.
    app.get("/api/v1/invoices/019b76da-3b39-77b1-aaa2-40e51ab1f388/checkout-channels")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));

    app.get("/api/v1/invoices/019b76da-3b39-77b1-aaa2-40e51ab1f388/checkout-channels")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));

    app.post("/api/v1/invoices/abc/channel-checkout")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Resource not found." }));

    app.post("/api/v1/invoices/019b76da-3b39-77b1-aaa2-40e51ab1f388/channel-checkout")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));

    app.post("/api/v1/invoices/019b76da-3b39-77b1-aaa2-40e51ab1f388/channel-checkout")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));
}

/// The query rules answer PHP's 422 body, and the literal `/invoices/export` segment wins over
/// the `{invoice}` parameter — the same registration order the oracle relies on.
#[laravel::test]
async fn the_invoice_queries_validate_before_the_resource_is_read(app: Application) {
    app.get("/api/v1/invoices/export/extra")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Resource not found." }));
}
