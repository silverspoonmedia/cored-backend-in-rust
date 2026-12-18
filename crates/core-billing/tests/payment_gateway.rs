//! The routing policy engine against the shipped `price.yaml`, and the materializer against a
//! real SQLite database.
//!
//! The policy file is the same one the PHP consumer install ships, so the assertions here are
//! the oracle's numbers: 13 VA banks, 19 channels, 29 routes, and the fee each route pins.

use std::path::PathBuf;

use laravel::db::{self, values};
use laravel::foundation::Application;

use core_billing::payment_gateway::enums::{ChannelRoutingType, PaymentChannelKind, PaymentRouteRole};
use core_billing::payment_gateway::materializer;
use core_billing::payment_gateway::model;
use core_billing::payment_gateway::routing::{
    self, parse_settlement_days, PaymentChannelFeeCalculator, RouteFee, RoutingPolicyLoader, VaBankCatalog,
};

fn policy_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/routing/price.yaml")
}

fn policy() -> routing::RoutingPolicy {
    RoutingPolicyLoader::load(&policy_path()).expect("the shipped policy loads")
}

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

async fn seed_gateways() {
    for (name, display, priority) in [("midtrans", "Midtrans", 10), ("ipaymu", "iPaymu", 20)] {
        db::table("payment_gateways")
            .insert(values! {
                id: core_billing::currency::exchange_rates::uuid_v7(),
                name: name,
                display_name: display,
                is_active: true,
                priority: priority,
                created_at: core_platform::support::instant(),
                updated_at: core_platform::support::instant(),
            })
            .await
            .expect("seed gateway");
    }
}

#[test]
fn the_shipped_policy_parses_into_the_oracle_channel_map() {
    let policy = policy();
    let keys: Vec<&str> = policy.channels.keys().map(String::as_str).collect();

    assert_eq!(
        keys,
        vec!["dana", "gopay", "linkaja", "ovo", "qris", "shopeepay", "va"]
    );
}

#[test]
fn the_va_channel_is_a_dual_chain_with_four_bank_overrides() {
    let policy = policy();
    let va = policy.va_policy().expect("va");

    assert_eq!(va.routing_type, ChannelRoutingType::Dual);
    assert_eq!(va.routes.len(), 2);

    let primary = &va.routes[0];
    assert_eq!(primary.gateway, "ipaymu");
    assert_eq!(primary.settlement_days, 4);
    assert_eq!(primary.role, PaymentRouteRole::Primary);
    assert_eq!(primary.fee.flat_idr, Some(3500));

    let fallback = &va.routes[1];
    assert_eq!(fallback.gateway, "midtrans");
    assert_eq!(fallback.settlement_days, 2);
    assert_eq!(fallback.role, PaymentRouteRole::Fallback);
    assert_eq!(fallback.fee.flat_idr, Some(4000));

    assert_eq!(va.override_gateway_for_bank(Some("seabank")), Some("midtrans"));
    assert_eq!(va.override_gateway_for_bank(Some("saqu")), Some("midtrans"));
    assert_eq!(va.override_gateway_for_bank(Some("artha_graha")), Some("ipaymu"));
    assert_eq!(va.override_gateway_for_bank(Some("muamalat")), Some("ipaymu"));
    assert_eq!(va.override_gateway_for_bank(Some("bca")), None);
    assert_eq!(va.override_gateway_for_bank(None), None);
}

#[test]
fn qris_keeps_the_midtrans_vat_inclusive_percent_and_the_ipaymu_fallback_tag() {
    let policy = policy();
    let qris = policy.qris_policy().expect("qris");

    assert_eq!(qris.routes.len(), 2);

    let primary = &qris.routes[0];
    assert_eq!(primary.gateway, "midtrans");
    assert_eq!(primary.fee.percent, Some(0.7));
    assert_eq!(primary.fee.flat_idr, None);
    assert!(primary.fee.vat_inclusive);
    assert_eq!(primary.policy_tag, None);

    let fallback = &qris.routes[1];
    assert_eq!(fallback.gateway, "ipaymu");
    assert_eq!(fallback.fee.percent, Some(0.7));
    assert!(!fallback.fee.vat_inclusive);
    assert_eq!(fallback.policy_tag.as_deref(), Some("ipaymu_h2"));

    assert!(qris.is_avoided_tag(Some("ipaymu_h0")));
    assert!(!qris.is_avoided_tag(Some("ipaymu_h2")));
    assert!(!qris.is_avoided_tag(None));
}

#[test]
fn the_single_channels_keep_their_percent_and_the_cheap_alternative() {
    let policy = policy();

    for (key, percent) in [("gopay", 2.0), ("ovo", 1.5), ("dana", 1.5), ("shopeepay", 2.0)] {
        let channel = policy.channel(key).expect(key);

        assert_eq!(channel.routing_type, ChannelRoutingType::Single);
        assert_eq!(channel.routes.len(), 1);
        assert_eq!(channel.routes[0].gateway, "midtrans");
        assert_eq!(channel.routes[0].role, PaymentRouteRole::Only);
        assert_eq!(channel.routes[0].settlement_days, 2);
        assert_eq!(channel.routes[0].fee.percent, Some(percent));
        assert_eq!(channel.cheap_alt_code.as_deref(), Some("qris"));
    }
}

#[test]
fn linkaja_becomes_a_qris_proxy_with_its_own_shared_fee() {
    let policy = policy();
    let linkaja = policy.channel("linkaja").expect("linkaja");

    assert_eq!(linkaja.routing_type, ChannelRoutingType::QrisProxy);
    assert!(linkaja.routes.is_empty());
    assert_eq!(linkaja.qris_proxy_primary.as_deref(), Some("qris"));
    assert_eq!(linkaja.shared_fee.as_ref().expect("fee").percent, Some(0.7));
}

#[test]
fn the_validator_refuses_a_channel_without_a_type_and_a_bad_gateway() {
    let missing_type: serde_yaml::Value = serde_yaml::from_str("channels:\n  va:\n    pg: midtrans\n").expect("yaml");
    let serde_yaml::Value::Mapping(missing_type) = missing_type else {
        unreachable!()
    };

    assert_eq!(
        routing::RoutingPolicyValidator::validate_root(&missing_type)
            .expect_err("type is required")
            .to_string(),
        "Channel va requires type single or dual."
    );

    let bad_gateway: serde_yaml::Value =
        serde_yaml::from_str("channels:\n  gopay:\n    type: single\n    pg: stripe\n    settlement: H+2\n    fee: 3500\n")
            .expect("yaml");
    let serde_yaml::Value::Mapping(bad_gateway) = bad_gateway else {
        unreachable!()
    };

    assert_eq!(
        routing::RoutingPolicyValidator::validate_root(&bad_gateway)
            .expect_err("stripe is not a gateway")
            .to_string(),
        "gopay.pg must be midtrans or ipaymu."
    );

    let no_channels: serde_yaml::Value = serde_yaml::from_str("other: 1\n").expect("yaml");
    let serde_yaml::Value::Mapping(no_channels) = no_channels else {
        unreachable!()
    };

    assert_eq!(
        routing::RoutingPolicyValidator::validate_root(&no_channels)
            .expect_err("channels is required")
            .to_string(),
        "Routing policy requires channels map."
    );
}

#[test]
fn a_missing_policy_file_is_the_loaders_own_refusal() {
    let missing = PathBuf::from("does-not-exist-price.yaml");

    assert_eq!(
        RoutingPolicyLoader::load(&missing).expect_err("missing").to_string(),
        format!("Routing policy file not found: {}", missing.display())
    );
}

#[test]
fn settlement_days_parse_only_the_h_plus_form() {
    assert_eq!(parse_settlement_days("H+2"), Ok(2));
    assert_eq!(parse_settlement_days(" h+4 "), Ok(4));
    assert_eq!(parse_settlement_days("H+0"), Ok(0));
    assert!(parse_settlement_days("H-2").is_err());
    assert!(parse_settlement_days("H+").is_err());
    assert!(parse_settlement_days("T+2").is_err());
}

#[test]
fn the_bank_catalog_is_the_oracle_list_and_its_codes_drive_support() {
    let banks = VaBankCatalog::all();

    assert_eq!(banks.len(), 13);
    assert_eq!(banks[0].slug, "bca");
    assert_eq!(banks[0].channel_code(), "va_bca");
    assert_eq!(banks.last().expect("last").slug, "bpdbali");

    let seabank = VaBankCatalog::find("seabank").expect("seabank");
    assert!(seabank.supports_midtrans());
    assert!(!seabank.supports_ipaymu());

    let artha_graha = VaBankCatalog::find("artha_graha").expect("artha_graha");
    assert!(!artha_graha.supports_midtrans());
    assert!(artha_graha.supports_ipaymu());

    assert!(VaBankCatalog::find("nope").is_none());
}

#[test]
fn the_fee_calculator_rounds_idr_to_the_unit_and_formats_the_label() {
    let flat = RouteFee {
        fee_flat: Some(4000),
        fee_percent: None,
    };
    assert_eq!(PaymentChannelFeeCalculator::estimate(flat, 125_000.0, "IDR"), 4000.0);
    assert_eq!(PaymentChannelFeeCalculator::format_fee_label(flat), "Rp 4.000");

    let percent = RouteFee {
        fee_flat: None,
        fee_percent: Some(0.7),
    };
    // 125_000 × 0.007 = 875 exactly.
    assert_eq!(PaymentChannelFeeCalculator::estimate(percent, 125_000.0, "IDR"), 875.0);
    assert_eq!(PaymentChannelFeeCalculator::format_fee_label(percent), "0.7%");

    let zero = RouteFee {
        fee_flat: None,
        fee_percent: None,
    };
    assert_eq!(PaymentChannelFeeCalculator::estimate(zero, 125_000.0, "IDR"), 0.0);
    assert_eq!(PaymentChannelFeeCalculator::format_fee_label(zero), "—");

    // A non-IDR currency keeps the cents.
    assert_eq!(PaymentChannelFeeCalculator::estimate(percent, 9.99, "USD"), 0.07);
}

#[laravel::test(app = create)]
async fn the_materializer_writes_thirteen_va_banks_and_the_flat_channels(_app: Application) {
    seed_gateways().await;

    let stats = materializer::sync(&policy(), false).await.expect("sync");

    assert_eq!(
        stats,
        materializer::SyncStats {
            channels: 19,
            routes: 29,
            skipped: 0,
        }
    );

    let channels = model::channels().await.expect("channels");
    let codes: Vec<&str> = channels.iter().map(|channel| channel.code.as_str()).collect();

    assert_eq!(
        codes,
        vec![
            "va_bca",
            "va_bni",
            "va_mandiri",
            "va_bri",
            "va_permata",
            "va_cimb",
            "va_danamon",
            "va_bsi",
            "va_seabank",
            "va_saqu",
            "va_artha_graha",
            "va_muamalat",
            "va_bpdbali",
            "qris",
            "gopay",
            "ovo",
            "dana",
            "shopeepay",
            "linkaja",
        ]
    );

    assert_eq!(channels[0].kind, PaymentChannelKind::Va);
    assert_eq!(channels[0].routing_type, ChannelRoutingType::Dual);
    assert_eq!(channels[0].provider_bank_code.as_deref(), Some("bca"));

    let linkaja = channels.iter().find(|channel| channel.code == "linkaja").expect("linkaja");
    assert!(linkaja.is_qris_proxy());
}

#[laravel::test(app = create)]
async fn the_va_routes_collapse_for_the_overridden_banks_and_skip_nothing(_app: Application) {
    seed_gateways().await;
    materializer::sync(&policy(), false).await.expect("sync");

    let channels = model::channels().await.expect("channels");
    let gateways = model::gateway_ids_by_name().await.expect("gateways");

    let bca = channels.iter().find(|channel| channel.code == "va_bca").expect("bca");
    let routes = model::routes_for_channel(&bca.id).await.expect("routes");
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[0].route_role, PaymentRouteRole::Primary);
    assert_eq!(routes[0].provider_payment_type, "va");
    assert_eq!(routes[0].provider_payment_channel.as_deref(), Some("bca"));
    assert_eq!(routes[0].fee_flat, Some(3500));
    assert_eq!(routes[0].settlement_days, 4);
    assert_eq!(routes[1].route_role, PaymentRouteRole::Fallback);
    assert_eq!(routes[1].provider_payment_type, "bank_transfer");
    assert_eq!(routes[1].provider_payment_channel.as_deref(), Some("bca"));
    assert_eq!(routes[1].fee_flat, Some(4000));
    assert_eq!(routes[1].payment_gateway_id, gateways["midtrans"]);

    let seabank = channels.iter().find(|channel| channel.code == "va_seabank").expect("seabank");
    let routes = model::routes_for_channel(&seabank.id).await.expect("routes");
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].route_role, PaymentRouteRole::Only);
    assert_eq!(routes[0].payment_gateway_id, gateways["midtrans"]);
    assert_eq!(routes[0].settlement_days, 2);
    assert_eq!(routes[0].fee_flat, Some(4000));

    let muamalat = channels.iter().find(|channel| channel.code == "va_muamalat").expect("muamalat");
    let routes = model::routes_for_channel(&muamalat.id).await.expect("routes");
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].payment_gateway_id, gateways["ipaymu"]);
    assert_eq!(routes[0].provider_payment_channel.as_deref(), Some("bmi"));

    let bpdbali = channels.iter().find(|channel| channel.code == "va_bpdbali").expect("bpdbali");
    let routes = model::routes_for_channel(&bpdbali.id).await.expect("routes");
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].provider_payment_type, "va");
    assert_eq!(routes[0].provider_payment_channel.as_deref(), Some("bpdbali"));
}

#[laravel::test(app = create)]
async fn linkaja_walks_the_qris_routes_under_its_shared_fee(_app: Application) {
    seed_gateways().await;
    materializer::sync(&policy(), false).await.expect("sync");

    let channels = model::channels().await.expect("channels");
    let linkaja = channels.iter().find(|channel| channel.code == "linkaja").expect("linkaja");
    let routes = model::routes_for_channel(&linkaja.id).await.expect("routes");

    assert_eq!(routes.len(), 2);
    for route in &routes {
        assert_eq!(route.provider_payment_type, "qris");
        assert_eq!(route.fee_flat, None);
        assert_eq!(route.fee_percent, Some(0.7));
    }

    let fallback = routes
        .iter()
        .find(|route| route.route_role == PaymentRouteRole::Fallback)
        .expect("fallback");
    assert_eq!(fallback.policy_tag.as_deref(), Some("ipaymu_h2"));
    assert_eq!(fallback.provider_payment_channel.as_deref(), Some("qris"));
}

#[laravel::test(app = create)]
async fn a_second_sync_updates_in_place_instead_of_duplicating(_app: Application) {
    seed_gateways().await;

    let first = materializer::sync(&policy(), false).await.expect("first");
    let second = materializer::sync(&policy(), false).await.expect("second");

    assert_eq!(first, second);

    let routes: u64 = db::table("payment_channel_routes").count().await.expect("count");
    assert_eq!(routes, 29);

    let channels: u64 = db::table("payment_channels").count().await.expect("count");
    assert_eq!(channels, 19);
}

#[laravel::test(app = create)]
async fn a_dry_run_reports_the_same_stats_and_writes_nothing(_app: Application) {
    seed_gateways().await;

    let stats = materializer::sync(&policy(), true).await.expect("dry run");

    assert_eq!(
        stats,
        materializer::SyncStats {
            channels: 19,
            routes: 29,
            skipped: 0,
        }
    );

    let channels: u64 = db::table("payment_channels").count().await.expect("count");
    assert_eq!(channels, 0);
}

#[laravel::test(app = create)]
async fn a_missing_gateway_row_counts_as_skipped_not_as_a_failure(_app: Application) {
    db::table("payment_gateways")
        .insert(values! {
            id: core_billing::currency::exchange_rates::uuid_v7(),
            name: "midtrans",
            display_name: "Midtrans",
            is_active: true,
            priority: 10,
            created_at: core_platform::support::instant(),
            updated_at: core_platform::support::instant(),
        })
        .await
        .expect("seed midtrans");

    let stats = materializer::sync(&policy(), false).await.expect("sync");

    // Every ipaymu route is skipped (8 dual VA banks keep only midtrans, artha_graha/muamalat/
    // bpdbali have no midtrans code at all, and qris/linkaja lose their fallback): 13 skips,
    // 16 routes, and every channel still gets a row.
    assert_eq!(stats.channels, 19);
    assert_eq!(stats.skipped, 13);
    assert_eq!(stats.routes, 16);
}
