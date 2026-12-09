use laravel::testing::prelude::*;

#[laravel::test]
async fn the_root_route_reports_the_application(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_json(json!({ "name": "cored-backend-in-rust", "laravel": laravel::VERSION }));
}

#[laravel::test]
async fn the_api_reports_laravels_version(app: Application) {
    app.get("/api/version")
        .await
        .assert_ok()
        .assert_json(json!({ "laravel": laravel::VERSION }));
}
