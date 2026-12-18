//! `t1-seeders`: the boilerplate seed converges and carries PHP's rows.
//!
//! `tools/seed/seed-parity.ps1` proves the deterministic plan matches the oracle; these tests
//! prove the seeders that actually write rows (roles, settings, menus) answer what PHP's seed
//! leaves behind, and that a second run neither duplicates a row nor reverts an operator's edit.

use app::seeders;
use core_platform::settings::definitions;
use laravel::db::{self, col, values};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

#[laravel::test]
async fn the_seed_writes_the_core_rbac_ladder_and_its_grants(app: Application) {
    app.seed(seeders::database).await;

    assert_eq!(db::table("roles").count().await.unwrap(), 5);
    assert_eq!(db::table("permissions").count().await.unwrap(), 29);

    // Root holds every ability, User holds three: `syncPermissions` is delete-then-insert, so
    // the counts are exact rather than "at least".
    let root_grants = db::table("role_has_permissions")
        .join("roles", col("roles.id").eq(col("role_has_permissions.role_id")))
        .filter(col("roles.name").eq("Root"))
        .count()
        .await
        .unwrap();
    assert_eq!(root_grants, 29);

    let root = db::table("roles")
        .filter(col("name").eq("Root") & col("guard_name").eq("api"))
        .select(["domain_kind", "level"])
        .first::<(String, i64)>()
        .await
        .unwrap()
        .expect("Root role");
    assert_eq!(root, ("core".to_owned(), 1));
}

/// The roles, settings and menus seeders converge; the demo users do not, which is PHP's own
/// contract — `DatabaseSeeder` inserts them with `User::factory()` and a second run trips the
/// `users_email_unique` index, so a re-run of the whole seed is `migrate:fresh --seed` only.
#[laravel::test]
async fn re_running_each_catalog_seeder_neither_duplicates_rows_nor_reverts_an_edit(app: Application) {
    app.seed(seeders::database).await;

    let roles = db::table("roles").count().await.unwrap();
    let settings = db::table("system_settings").count().await.unwrap();
    let menus = db::table("menus").count().await.unwrap();

    let key = "platform.notifications.delivery";
    db::table("system_settings")
        .filter(col("key").eq(key))
        .update(values! { value: laravel::db::Json("log") })
        .await
        .unwrap();

    core_platform::identity::role_seeder::seed().await.unwrap();
    core_platform::settings::seed::seed().await.unwrap();
    core_navigation::seed::seed().await.unwrap();

    assert_eq!(db::table("roles").count().await.unwrap(), roles);
    assert_eq!(db::table("system_settings").count().await.unwrap(), settings);
    assert_eq!(
        db::table("menus").count().await.unwrap(),
        menus,
        "menus are rebuilt, not duplicated"
    );

    let stored: Value = db::table("system_settings")
        .filter(col("key").eq(key))
        .value("value")
        .await
        .unwrap()
        .expect("row");
    assert_eq!(stored, json!("log"), "firstOrCreate leaves the operator's value alone");
}

#[laravel::test]
async fn the_settings_seed_writes_every_catalog_key(app: Application) {
    app.seed(seeders::database).await;

    let expected = definitions().len() as u64;
    assert!(expected > 0, "the catalog names the settings the form serves");
    assert_eq!(db::table("system_settings").count().await.unwrap(), expected);
}

#[laravel::test]
async fn the_menu_seed_rebuilds_both_layouts_with_localized_names(app: Application) {
    app.seed(seeders::database).await;

    let sidebar = db::table("menus")
        .filter(col("layout").eq("sidebar"))
        .count()
        .await
        .unwrap();
    let navbar = db::table("menus")
        .filter(col("layout").eq("navbar"))
        .count()
        .await
        .unwrap();
    assert!(sidebar > 0, "the sidebar tree is seeded");
    assert_eq!(navbar, 1, "the navbar is the single Home node");

    let (name, audience): (Value, String) = db::table("menus")
        .filter(col("layout").eq("navbar"))
        .select(["name", "audience"])
        .first::<(Value, String)>()
        .await
        .unwrap()
        .expect("Home node");
    assert_eq!(name, json!({ "en": "Home", "id": "Beranda" }));
    assert_eq!(audience, "auth");
}

/// `PaymentGatewaySeeder` then `PaymentChannelSeeder`: the two providers, then the 19 channels
/// and 29 routes the routing policy materializes — the same rows PHP's seed leaves behind.
#[laravel::test]
async fn the_payment_seed_materializes_the_routing_policy(app: Application) {
    app.seed(seeders::database).await;

    let gateways: Vec<(String, i64)> = db::table("payment_gateways")
        .select(["name", "priority"])
        .order_by("priority")
        .get()
        .await
        .unwrap();
    assert_eq!(
        gateways,
        vec![("midtrans".to_owned(), 10), ("ipaymu".to_owned(), 20)]
    );

    assert_eq!(db::table("payment_channels").count().await.unwrap(), 19);
    assert_eq!(db::table("payment_channel_routes").count().await.unwrap(), 29);

    let code: String = db::table("payment_channels")
        .filter(col("sort_order").eq(10))
        .value("code")
        .await
        .unwrap()
        .expect("first channel");
    assert_eq!(code, "va_bca");
}

/// A second run updates the same rows in place: no duplicated channel, no duplicated card.
#[laravel::test]
async fn re_running_the_payment_seed_keeps_the_catalog_singular(app: Application) {
    app.seed(seeders::database).await;

    app.seed(seeders::database).await;

    assert_eq!(db::table("payment_gateways").count().await.unwrap(), 2);
    assert_eq!(db::table("payment_channels").count().await.unwrap(), 19);
    assert_eq!(db::table("payment_channel_routes").count().await.unwrap(), 29);
}
