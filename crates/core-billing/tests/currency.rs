//! The Currency domain against a real SQLite database.
//!
//! The rules a unit test cannot prove: the settlement pointer is unique after an update, the
//! catalog list is ordered, the row actions follow the actor's `manage settings`, and the
//! settlement rounding reads the row's own `decimal_places`.

use laravel::db::{self, values};
use laravel::foundation::Application;
use serde_json::json;

use core_billing::currency::exchange_rates::{round_settlement, SETTLEMENT_CURRENCY};
use core_billing::currency::model;
use core_billing::currency::requests::UpdateCurrency;
use core_billing::currency::resources;
use core_billing::currency::row_action;
use core_billing::currency::service;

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

async fn seed() {
    for (code, name, places, active, settlement) in [
        ("IDR", "Indonesian Rupiah", 0, true, true),
        ("USD", "US Dollar", 2, true, false),
        ("EUR", "Euro", 2, false, false),
        ("JPY", "Japanese Yen", 0, true, false),
    ] {
        db::table("currencies")
            .insert(values! {
                code: code,
                name: name,
                symbol: code,
                decimal_places: places,
                is_active: active,
                is_settlement: settlement,
                created_at: core_platform::support::instant(),
                updated_at: core_platform::support::instant(),
            })
            .await
            .expect("seed currency");
    }
}

#[laravel::test(app = create)]
async fn the_list_is_code_ordered_and_the_resource_keeps_the_six_fields(_app: Application) {

    seed().await;

    let rows = service::list().await.expect("list");
    let codes: Vec<&str> = rows.iter().map(|row| row.code.as_str()).collect();

    assert_eq!(codes, vec!["EUR", "IDR", "JPY", "USD"]);
    assert_eq!(
        resources::present(&rows[1]),
        json!({
            "code": "IDR",
            "name": "Indonesian Rupiah",
            "symbol": "IDR",
            "decimal_places": 0,
            "is_active": true,
            "is_settlement": true,
        })
    );
}

#[laravel::test(app = create)]
async fn marking_a_settlement_clears_every_other_row(_app: Application) {

    seed().await;

    let currency = service::update(
        "USD",
        &UpdateCurrency {
            is_active: None,
            is_settlement: Some(true),
        },
    )
    .await
    .expect("update");

    assert!(currency.is_settlement);
    assert_eq!(currency.code, "USD");

    let settlement: Vec<String> = model::all()
        .await
        .expect("all")
        .into_iter()
        .filter(|row| row.is_settlement)
        .map(|row| row.code)
        .collect();

    assert_eq!(settlement, vec!["USD"]);
    assert_eq!(SETTLEMENT_CURRENCY, "IDR");
}

#[laravel::test(app = create)]
async fn an_absent_flag_is_not_written_and_an_active_switch_sticks(_app: Application) {

    seed().await;

    let currency = service::update(
        "EUR",
        &UpdateCurrency {
            is_active: Some(true),
            is_settlement: None,
        },
    )
    .await
    .expect("update");

    assert!(currency.is_active);
    assert!(!currency.is_settlement);
    assert_eq!(model::find("IDR").await.expect("find").map(|row| row.is_settlement), Some(true));
}

#[laravel::test(app = create)]
async fn the_settlement_rounding_reads_the_rows_precision(_app: Application) {

    seed().await;

    assert_eq!(round_settlement(1234.5, "IDR").await.expect("idr"), 1235.0);
    assert_eq!(round_settlement(1234.567, "USD").await.expect("usd"), 1234.57);
    // A code with no row falls back to the settlement rule, never a provider call.
    assert_eq!(round_settlement(9.99, "GBP").await.expect("gbp"), 9.99);
    assert_eq!(round_settlement(1234.5, "JPY").await.expect("jpy"), 1235.0);
}

#[laravel::test(app = create)]
async fn row_actions_follow_the_actor_and_the_current_flags(_app: Application) {

    seed().await;

    let rows = model::all().await.expect("all");
    let idr = rows.iter().find(|row| row.code == "IDR").expect("IDR");
    let eur = rows.iter().find(|row| row.code == "EUR").expect("EUR");

    assert!(row_action::resolve(idr, false, "en").is_empty());

    let keys: Vec<String> = row_action::resolve(idr, true, "en")
        .iter()
        .map(|action| action.to_array()["key"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(keys, vec!["toggle"]);

    let eur_keys: Vec<String> = row_action::resolve(eur, true, "en")
        .iter()
        .map(|action| action.to_array()["key"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(eur_keys, vec!["toggle", "set_settlement"]);

    assert_eq!(
        row_action::resolve(eur, true, "id")[0].to_array()["label"],
        json!(core_platform::localization::get("id", "list_actions.activate"))
    );
}


