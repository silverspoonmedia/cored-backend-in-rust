use laravel::testing::prelude::*;

/// F4's route shapes, pinned from the oracle (`vendor/silverspoonmedia/audit/routes/*.php`).
///
/// PHP matches `{activity}` with `whereNumber` and `{errorLog}`/`{user}` with `whereUuid` *before*
/// `auth:api`, so a path that does not match is the router's `404 Resource not found.` — with no
/// credential at all. A matching id that is not a row binds and 404s next, and only a caller the
/// guard admitted asks the `view activity log` / `view error log` permission. The differential run
/// (`tools/parity/cases/12-audit.yml`) compares every one of these against the PHP oracle; this
/// test keeps the precedence honest when only the Rust side is run.
#[laravel::test]
async fn the_audit_readers_match_php_route_binding_order(app: Application) {
    // A guest gets the guard's message; a credential the guard cannot verify says so.
    app.get("/api/v1/activity-logs")
        .header("x-spa-origin", "1")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));

    app.get("/api/v1/error-logs")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Token is invalid." }));

    // `whereNumber` refuses a non-numeric `{activity}` and `whereUuid` refuses a non-uuid
    // `{errorLog}`/`{user}`: the router answers before the guard.
    app.get("/api/v1/activity-logs/abc")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Resource not found." }));

    app.get("/api/v1/activity-logs/12")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));

    app.get("/api/v1/users/abc/activity-logs")
        .header("x-spa-origin", "1")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Resource not found." }));

    app.get("/api/v1/error-logs/abc")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Resource not found." }));

    // A matching `{errorLog}` binds before the guard: an unknown uuid is the model's `Data not found.`
    app.patch("/api/v1/error-logs/019b76da-3b39-77b1-aaa2-40e51ab1f388/status")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .json(json!({ "status": "resolved" }))
        .await
        .assert_status(404)
        .assert_json(json!({ "status": "error", "message": "Data not found." }));
}
