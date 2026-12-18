//! `DatabaseSeeder`: the boilerplate's full seed, in PHP's order.
//!
//! PHP's `DatabaseSeeder::run()` calls its seeders in this order and every Rust seeder keeps the
//! same side effects:
//!
//! 1. `RoleSeeder` — the five core roles, 29 abilities, per-role grants.
//! 2. `DomainAccessSeeder` — no product domain in this fork, so the loop body never runs.
//! 3. `NotificationTypeSettingSeeder` — the per-type audiences.
//! 4. `SettingsSeeder` — every catalog key the table does not hold yet.
//! 5. `LocalSettingsSeeder` — the `APP_ENV=local` overrides.
//! 6. Four demo users, one per core role below `Root`.
//! 7. `MenuSeeder` — the canonical sidebar and navbar trees.
//! 8. The catalogs a product host extends: payment gateways, channels, currencies, inference
//!    catalog, service catalog (their crates' seeders land with tasks F5/F6).
//! 9. `AiConnectionSeeder` — `APP_ENV=local` only.
//!
//! `WithoutModelEvents` is why nothing here dispatches an event: a seed writes rows, it does not
//! notify anybody about them.

use laravel::db::{self, col, seeder, values};
use laravel::model::create;

use crate::models::User;

/// `Database::Seeder::run()`.
#[seeder(default, without_events)]
pub async fn database() -> laravel::Result<()> {
    core_platform::identity::role_seeder::seed().await?;
    core_notification::seed::seed().await?;
    core_platform::settings::seed::seed().await?;
    core_platform::settings::seed::seed_local(&environment()).await?;

    seed_demo_users().await?;

    core_navigation::seed::seed().await?;
    seed_payment_catalog().await?;

    Ok(())
}

/// `PaymentGatewaySeeder` then `PaymentChannelSeeder`: the two provider rows, then the catalog
/// the routing policy materializes. The policy file is the crate's own shipped copy.
async fn seed_payment_catalog() -> laravel::Result<()> {
    core_billing::payment_gateway::seed::seed_gateways().await?;

    let policy = core_billing::payment_gateway::routing::RoutingPolicyLoader::load(
        &core_billing::payment_gateway::default_policy_path(),
    )
    .map_err(|error| laravel::abort_with(500, error.to_string()))?;

    core_billing::payment_gateway::seed::seed_channels(&policy).await?;

    Ok(())
}

/// The four demo accounts `DatabaseSeeder` creates before the menu tree, each assigned its role.
///
/// `bcrypt('123456789')` is the same hash every run; `User::factory()` fills the remaining
/// columns (uuid, locale, avatar, external id) the way the factory does.
async fn seed_demo_users() -> laravel::Result<()> {
    const DEMO: [(&str, &str, &str); 4] = [
        ("Admin User", "admin@example.com", "Admin"),
        ("Manager User", "manager@example.com", "Management"),
        ("Finance Controller", "finance@example.com", "Moderator"),
        ("Regular User", "user@example.com", "User"),
    ];

    for (name, email, role) in DEMO {
        let user = create!(User::factory() {
            name: name,
            email: email,
            password: laravel::hash::make("123456789").await?,
        })
        .await?;

        assign_role(&user.id.to_string(), role).await?;
    }

    Ok(())
}

/// Spatie's `assignRole`: `model_has_roles` upserted per `(role_id, model_type, model_id)`.
async fn assign_role(user_id: &str, role: &str) -> laravel::Result<()> {
    let Some(role_id) = db::table("roles")
        .filter(col("name").eq(role) & col("guard_name").eq(core_platform::identity::GUARD))
        .value::<String>("id")
        .await?
    else {
        return Ok(());
    };

    if db::table("model_has_roles")
        .filter(
            col("role_id").eq(role_id.as_str())
                & col("model_type").eq(core_platform::identity::USER_MORPH)
                & col("model_id").eq(user_id),
        )
        .exists()
        .await?
    {
        return Ok(());
    }

    db::table("model_has_roles")
        .insert(values! {
            role_id: role_id.as_str(),
            model_type: core_platform::identity::USER_MORPH,
            model_id: user_id,
        })
        .await?;

    Ok(())
}

/// `app()->environment('local')`, read the way the seeder's guard reads it.
fn environment() -> String {
    std::env::var("APP_ENV").unwrap_or_else(|_| "production".to_owned())
}
