use laravel::testing::prelude::*;

#[laravel::test]
async fn the_root_route_reports_the_application(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_json(json!({ "name": "cored-backend-in-rust", "laravel": laravel::VERSION }));
}

#[laravel::test]
async fn the_versioned_api_is_reachable_at_api_v1(app: Application) {
    app.get("/api/v1/currencies")
        .header("x-spa-origin", "1")
        .await
        .assert_status(401);
}

#[laravel::test]
async fn the_api_rejects_a_request_without_the_spa_marker(app: Application) {
    app.get("/api/v1/currencies")
        .await
        .assert_status(403)
        .assert_json(json!({
            "status": "error",
            "message": "This API is only reachable through the application."
        }));
}

#[laravel::test]
async fn the_settings_routes_answer_a_guest_the_guards_401(app: Application) {
    // F1c registers the oracle's settings surface; its bodies need the RBAC reader F1g
    // brings, so until then the placeholder guard answers exactly as PHP's `auth:api` does.
    app.get("/api/v1/admin/settings/groups")
        .header("x-spa-origin", "1")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));

    app.put("/api/v1/admin/settings/platform")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .json(json!({ "platform_jwt_ttl": 600 }))
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Token is invalid." }));
}

#[laravel::test]
async fn the_encryption_service_is_bound_and_round_trips_through_it(app: Application) {
    use core_platform::encryption::DecryptionContext;

    let service = app
        .resolve::<core_platform::encryption::EnvelopeEncryptionService<core_platform::encryption::LocalDekClient>>()
        .await;

    let context = DecryptionContext::new("invoices", Some("42".to_owned()), "gateway_request_payload");
    let stored = service.encrypt(r#"{"order_id":"A-1"}"#, Some(&context)).expect("seal");

    assert!(stored.starts_with(r#"{"v":1,"alg":"AES-256-GCM""#), "{stored}");
    assert_eq!(
        service.decrypt(&stored, &context, "read").expect("open"),
        r#"{"order_id":"A-1"}"#
    );
}

#[laravel::test]
async fn the_domain_access_routes_take_the_authenticated_guard(app: Application) {
    // F1e registers the oracle's visibility registry. The gate is `auth:api` +
    // `permission:view domain access`, and the placeholder guard answers a guest before the
    // handler runs, so the wire answer is PHP's byte for byte until F1g brings the reader.
    app.get("/api/v1/admin/domain-access")
        .header("x-spa-origin", "1")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));

    app.put("/api/v1/admin/domain-access/Archivd")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .json(json!({ "visibility": "private" }))
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Token is invalid." }));
}

#[laravel::test]
async fn the_broadcasting_auth_route_takes_the_authenticated_guard(app: Application) {
    // F1f registers the channel table behind the versioned route. PHP's `Broadcast::auth()`
    // runs under `auth:api` + `throttle:broadcast`, so a guest is the guard's answer before any
    // channel callback runs — the same wire bytes as the framework's CSRF-guarded web twin,
    // minus the CSRF guard and with the API's CORS coverage.
    app.post("/api/v1/broadcasting/auth")
        .header("x-spa-origin", "1")
        .json(json!({ "socket_id": "3.97", "channel_name": "private-App.Models.User.1" }))
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));

    app.post("/api/v1/broadcasting/auth")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .json(json!({ "socket_id": "3.97", "channel_name": "private-App.Models.User.1" }))
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Token is invalid." }));
}

#[laravel::test]
async fn the_product_activation_routes_take_the_authenticated_guard(app: Application) {
    app.get("/api/v1/product-activations")
        .header("x-spa-origin", "1")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Bearer token is required." }));

    app.get("/api/v1/admin/product-activations/stats")
        .header("x-spa-origin", "1")
        .header("authorization", "Bearer expired-token")
        .await
        .assert_status(401)
        .assert_json(json!({ "status": "error", "message": "Token is invalid." }));
}

#[laravel::test]
async fn the_domain_registry_binds_the_kernel_taxonomy(app: Application) {
    let domains = app.resolve::<core_platform::domain::DomainManager>().await;

    assert!(domains.is_platform_core("Identity"));
    assert!(domains.is_core("Navigation"));
    assert!(
        domains.product_names().is_empty(),
        "the boilerplate fork ships no product domain"
    );
}

#[laravel::test]
async fn unknown_api_paths_owe_php_the_not_found_envelope(app: Application) {
    let response = app
        .get("/api/v1/route-that-does-not-exist")
        .header("x-spa-origin", "1")
        .await;

    response
        .assert_not_found()
        .assert_json(json!({ "status": "error", "message": "Resource not found." }));
}
