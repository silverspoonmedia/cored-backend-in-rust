//! `Database\Seeders\{PaymentGatewaySeeder,PaymentChannelSeeder}`: the two provider rows the
//! routing policy needs, then the materialized channel catalog.
//!
//! `PaymentChannelSeeder` refuses to run before the gateways exist — a policy sync cannot pin a
//! route to a gateway that is not there, and silently writing nothing would look like success.

use laravel::db;

use core_platform::support::instant;

/// `PaymentGatewaySeeder::run()`.
pub async fn seed_gateways() -> laravel::Result<()> {
    for (name, display_name, priority) in [("midtrans", "Midtrans", 10), ("ipaymu", "iPaymu", 20)] {
        let existing: Option<String> = db::table("payment_gateways")
            .filter(db::col("name").eq(name))
            .value("id")
            .await?;

        let now = instant();
        match existing {
            Some(id) => {
                db::table("payment_gateways")
                    .filter(db::col("id").eq(id.as_str()))
                    .update(db::values! {
                        display_name: display_name,
                        is_active: true,
                        priority: priority,
                        updated_at: now,
                    })
                    .await?;
            }
            None => {
                db::table("payment_gateways")
                    .insert(db::values! {
                        id: crate::currency::exchange_rates::uuid_v7(),
                        name: name,
                        display_name: display_name,
                        is_active: true,
                        priority: priority,
                        created_at: now,
                        updated_at: now,
                    })
                    .await?;
            }
        }
    }

    Ok(())
}

/// `PaymentChannelSeeder::run()`: skip when either provider row is missing, else materialize.
pub async fn seed_channels(policy: &crate::payment_gateway::routing::RoutingPolicy) -> laravel::Result<Option<crate::payment_gateway::materializer::SyncStats>> {
    let gateways: u64 = db::table("payment_gateways")
        .filter(db::col("name").is_in(["midtrans", "ipaymu"]))
        .count()
        .await?;

    if gateways < 2 {
        return Ok(None);
    }

    crate::payment_gateway::materializer::sync(policy, false).await.map(Some)
}
