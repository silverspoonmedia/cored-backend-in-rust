use laravel::prelude::*;
use serde_json::json;

pub fn routes(route: &mut Router) {
    route.get("/", async || {
        Json(json!({ "name": "cored-backend-in-rust", "laravel": laravel::VERSION }))
    });

    route.fallback(async || laravel::abort(404));
}
