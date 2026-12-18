use laravel::testing::prelude::*;

/// F5c-5's subscription surface, pinned from the oracle
/// (`vendor/silverspoonmedia/billing/routes/payment-gateway.php`).
///
/// `GET /subscriptions` and `POST /subscriptions` bind nothing, so `auth:api` answers first:
/// a guest is `401 Bearer token is required.` and an unverifiable credential is
/// `401 Token is invalid.`. `{subscription}` is `whereUuid` and an implicit route-model
/// binding, so a non-uuid segment is the router's `404 Resource not found.` and an unknown
/// uuid is the binding's `404 Data not found.` — both **before** the guard.
///
/// The differential run (`tools/parity/cases/17-subscription.yml`) compares each of these
/// against PHP.
#[laravel::test]
async fn the_subscription_collection_routes_answer_the_guard_first(app: Application) {
    for path in ["/api/v1/subscriptions", "/api/v1/subscriptions?page=1&per_page=2"] {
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

    app.post("/api/v1/subscriptions")
        .header("x-spa-origin", "1")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));

    app.post("/api/v1/subscriptions")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Token is invalid." }));
}

/// `whereUuid('subscription')`: the non-uuid segment is the router's miss, and an unknown uuid
/// binds and answers `findOrFail()`'s `404 Data not found.` before the guard.
#[laravel::test]
async fn the_subscription_binding_runs_before_the_guard(app: Application) {
    for method in ["get", "put", "patch", "delete"] {
        let response = match method {
            "get" => app.get("/api/v1/subscriptions/abc"),
            "put" => app.put("/api/v1/subscriptions/abc"),
            "patch" => app.patch("/api/v1/subscriptions/abc"),
            _ => app.delete("/api/v1/subscriptions/abc"),
        };

        response
            .header("x-spa-origin", "1")
            .await
            .assert_status(404)
            .assert_json(json!({ "status": "error", "message": "Resource not found." }));
    }

    let missing = "/api/v1/subscriptions/019b76da-3b39-77b1-aaa2-40e51ab1f388";

    app.get(missing)
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));

    app.get(missing)
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));

    app.put(missing)
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .json(&json!({ "plan_name": "x" }))
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));

    app.delete(missing)
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));
}
