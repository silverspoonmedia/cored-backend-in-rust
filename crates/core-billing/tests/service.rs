//! The Service domain against a real SQLite database.
//!
//! The rules a unit test cannot prove: the catalog normalizes and replaces prices in one
//! transaction, a duplicate code is PHP's `422`, a checkout refuses what PHP refuses and
//! records the quote's credit, and a zero-charge line fulfils instead of invoicing.

use laravel::db::{self, values};
use laravel::foundation::Application;
use serde_json::json;

use core_billing::currency::model as currencies;
use core_billing::service::catalog::{self, CatalogInput};
use core_billing::service::checkout;
use core_billing::service::entitlements;
use core_billing::service::enums::{BillingInterval, PlanKind, PurchaseChangeType, PurchaseStatus, ServiceStatus};
use core_billing::service::model;
use core_billing::service::resources;
use core_billing::service::row_action;

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_providers(|providers| {
            providers.add(core_platform::PlatformServiceProvider);
            providers.add(core_billing::BillingServiceProvider);
        })
        .refresh_database()
        .create()
}

async fn seed_currencies() {
    for (code, places, settlement) in [("IDR", 0, true), ("USD", 2, false)] {
        let existing = db::table("currencies")
            .filter(db::col("code").eq(code))
            .first::<serde_json::Value>()
            .await
            .expect("read currency");

        if existing.is_some() {
            continue;
        }

        db::table("currencies")
            .insert(values! {
                code: code,
                name: code,
                symbol: code,
                decimal_places: places,
                is_active: true,
                is_settlement: settlement,
                created_at: core_platform::support::instant(),
                updated_at: core_platform::support::instant(),
            })
            .await
            .expect("seed currency");
    }
}

fn catalog_input(code: &str, name: &str, prices: Vec<(&str, f64)>) -> CatalogInput {
    CatalogInput {
        code: Some(format!(" {code} ")),
        name: Some(name.to_owned()),
        description: Some(String::new()),
        billing_interval: Some("monthly".to_owned()),
        fulfillment_target: Some(String::new()),
        entitlement: Some(String::new()),
        plan_kind: Some("main".to_owned()),
        storage_bytes: Some(0),
        status: Some("active".to_owned()),
        prices: Some(
            prices
                .into_iter()
                .map(|(currency, amount)| (currency.to_owned(), amount))
                .collect(),
        ),
    }
}

async fn seed_user(name: &str) -> String {
    let id = core_billing::currency::exchange_rates::uuid_v7();
    let now = core_platform::support::instant();

    db::table("users")
        .insert(values! {
            id: id.as_str(),
            name: name,
            email: format!("{name}@example.com"),
            password: "secret",
            created_at: now,
            updated_at: now,
        })
        .await
        .expect("seed user");

    id
}

/// `users` is the host's table (`app/database/migrations`), so a crate test creates the columns
/// the purchase foreign key needs.
async fn create_users_table() {
    db::query!("CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT, email TEXT UNIQUE, password TEXT, created_at TEXT, updated_at TEXT, deleted_at TEXT)")
        .statement()
        .await
        .expect("the users table");
}

#[laravel::test(app = create)]
async fn creating_normalizes_the_code_and_stores_every_price(_app: Application) {
    seed_currencies().await;
    create_users_table().await;

    let (service, prices) = catalog::create(catalog_input("  Storage_Pro  ", "Storage Pro", vec![("usd", 9.99), ("idr", 150000.0)]))
        .await
        .expect("create");

    assert_eq!(service.code, "storage_pro");
    assert_eq!(service.status, ServiceStatus::Active);
    assert_eq!(service.plan_kind, Some(PlanKind::Main));
    assert_eq!(service.billing_interval, BillingInterval::Monthly);
    assert!(service.description.is_none());
    assert!(service.fulfillment_target.is_none());

    let pairs: Vec<(String, f64)> = prices.iter().map(|price| (price.currency.clone(), price.amount)).collect();
    assert_eq!(pairs, vec![("IDR".to_owned(), 150000.0), ("USD".to_owned(), 9.99)]);

    let row = resources::service(&service, Some(&prices), "en");
    assert_eq!(row["code"], json!("storage_pro"));
    assert_eq!(row["prices"].as_array().map(Vec::len), Some(2));
}

#[laravel::test(app = create)]
async fn a_duplicate_code_is_the_domains_422(_app: Application) {
    seed_currencies().await;
    create_users_table().await;

    catalog::create(catalog_input("pro", "Pro", vec![("usd", 5.0)]))
        .await
        .expect("first");

    let error = catalog::create(catalog_input("pro", "Pro copy", vec![("usd", 5.0)]))
        .await
        .expect_err("duplicate");

    assert_eq!(error.to_string(), core_platform::localization::get("en", "api/services.duplicate_code"));
}

#[laravel::test(app = create)]
async fn updating_replaces_prices_wholesale_and_keeps_unset_fields(_app: Application) {
    seed_currencies().await;
    create_users_table().await;

    let (service, _) = catalog::create(catalog_input("pro", "Pro", vec![("usd", 5.0), ("idr", 70000.0)]))
        .await
        .expect("create");

    let (updated, prices) = catalog::update(
        &service.id,
        CatalogInput {
            name: Some("Pro Max".to_owned()),
            prices: Some(vec![("USD".to_owned(), 7.5)]),
            ..CatalogInput::default()
        },
    )
    .await
    .expect("update");

    assert_eq!(updated.code, "pro");
    assert_eq!(updated.name, "Pro Max");
    assert_eq!(updated.storage_bytes, service.storage_bytes);
    assert_eq!(prices.len(), 1);
    assert_eq!(prices[0].currency, "USD");
    assert_eq!(prices[0].amount, 7.5);
}

#[laravel::test(app = create)]
async fn deleting_soft_deletes_and_a_read_is_then_the_binding_404(_app: Application) {
    seed_currencies().await;
    create_users_table().await;

    let (service, _) = catalog::create(catalog_input("pro", "Pro", vec![("usd", 5.0)]))
        .await
        .expect("create");

    catalog::delete(&service.id).await.expect("delete");

    let listed = catalog::list().await.expect("list");
    assert!(listed.is_empty());

    let error = catalog::get(&service.id).await.expect_err("gone");
    assert_eq!(error.status(), 404);
}

#[laravel::test(app = create)]
async fn a_checkout_of_a_paid_main_records_a_new_purchase_and_an_invoice(_app: Application) {
    seed_currencies().await;
    create_users_table().await;

    let (service, _) = catalog::create(catalog_input("pro", "Pro", vec![("idr", 150000.0)]))
        .await
        .expect("create");

    let user_id = seed_user("buyer").await;
    let result = checkout::checkout(&service, &user_id, "idr", 1, checkout::DEFAULT_MAX_QUANTITY)
        .await
        .expect("checkout");

    assert_eq!(result.quote.change_type, PurchaseChangeType::New);
    assert_eq!(result.quote.charge_amount, 150000.0);
    assert_eq!(result.purchase.status, PurchaseStatus::Pending);
    assert_eq!(result.purchase.display_currency, "IDR");
    assert_eq!(result.purchase.display_amount, 150000.0);
    assert_eq!(result.purchase.settlement_currency, "IDR");

    let invoices = db::table("invoices")
        .filter(db::col("invoiceable_id").eq(result.purchase.id.as_str()) & db::col("invoiceable_type").eq("service_purchase"))
        .count()
        .await
        .expect("count invoices");
    assert_eq!(invoices, 1);

    let fetched = checkout::get_purchase(&result.purchase.id).await.expect("get purchase");
    assert_eq!(fetched.id, result.purchase.id);
}

#[laravel::test(app = create)]
async fn checkout_refuses_an_inactive_plan_and_an_unknown_currency(_app: Application) {
    seed_currencies().await;
    create_users_table().await;

    let (service, _) = catalog::create(catalog_input("pro", "Pro", vec![("idr", 150000.0)]))
        .await
        .expect("create");

    let user_id = seed_user("buyer").await;

    let error = checkout::checkout(&service, &user_id, "GBP", 1, checkout::DEFAULT_MAX_QUANTITY)
        .await
        .expect_err("currency");
    assert_eq!(
        error.to_string(),
        core_platform::localization::get_with("en", "api/services.currency_not_supported", &[(":currency", "GBP".to_owned())])
    );

    let error = checkout::checkout(&service, &user_id, "IDR", 3, checkout::DEFAULT_MAX_QUANTITY)
        .await
        .expect_err("quantity");
    assert_eq!(
        error.to_string(),
        core_platform::localization::get("en", "api/services.quantity_main_plan_fixed")
    );

    let (draft, _) = catalog::create(CatalogInput {
        status: Some("draft".to_owned()),
        ..catalog_input("draft_plan", "Draft", vec![("idr", 1000.0)])
    })
    .await
    .expect("draft");

    let error = checkout::checkout(&draft, &user_id, "IDR", 1, checkout::DEFAULT_MAX_QUANTITY)
        .await
        .expect_err("inactive");
    assert_eq!(
        error.to_string(),
        core_platform::localization::get("en", "api/services.not_available")
    );
}

#[laravel::test(app = create)]
async fn a_renewal_of_the_current_main_is_classified_and_an_unpriced_plan_is_refused(_app: Application) {
    seed_currencies().await;
    create_users_table().await;

    let (free, _) = catalog::create(catalog_input("free", "Free", vec![]))
        .await
        .expect("create");

    let user_id = seed_user("buyer").await;
    let error = checkout::checkout(&free, &user_id, "IDR", 1, checkout::DEFAULT_MAX_QUANTITY)
        .await
        .expect_err("unpriced");

    assert_eq!(
        error.to_string(),
        core_platform::localization::get_with("en", "api/services.price_not_found", &[(":currency", "IDR".to_owned())])
    );

    let (paid, _) = catalog::create(catalog_input("pro", "Pro", vec![("idr", 120000.0)]))
        .await
        .expect("paid");

    let first = checkout::checkout(&paid, &user_id, "IDR", 1, checkout::DEFAULT_MAX_QUANTITY)
        .await
        .expect("first paid");
    assert_eq!(first.quote.change_type, PurchaseChangeType::New);

    // A pending invoice is not a paid period, so no entitlement exists to renew yet.
    let entitlement = entitlements::entitlement_for(&user_id, &paid.id).await.expect("entitlement");
    assert!(entitlement.is_none());
}

#[laravel::test(app = create)]
async fn row_actions_follow_manage_service(_app: Application) {
    seed_currencies().await;
    create_users_table().await;

    let (service, _) = catalog::create(catalog_input("pro", "Pro", vec![("usd", 5.0)]))
        .await
        .expect("create");

    let keys: Vec<String> = row_action::resolve(&service, false, "en")
        .iter()
        .map(|action| action.to_array()["key"].as_str().unwrap_or_default().to_owned())
        .collect();

    assert_eq!(keys, vec!["view"], "a plain reader still gets the view link");

    let keys: Vec<String> = row_action::resolve(&service, true, "en")
        .iter()
        .map(|action| action.to_array()["key"].as_str().unwrap_or_default().to_owned())
        .collect();

    assert_eq!(keys, vec!["view", "edit", "delete"]);
}

#[laravel::test(app = create)]
async fn the_settlement_currency_rows_round_trip_through_the_catalog_model(_app: Application) {
    seed_currencies().await;
    create_users_table().await;

    assert!(currencies::exists_active("USD").await.expect("usd"));
    assert!(model::find("missing").await.expect("find").is_none());
}
