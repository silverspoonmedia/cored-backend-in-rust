//! `PaymentRouteMaterializer`: the YAML policy walked into `payment_channels` and
//! `payment_channel_routes`.
//!
//! The VA section is a per-bank expansion (`va_bca`, `va_bni`, …): each bank takes the `va`
//! channel's routes only for the providers it actually supports, and a bank named in
//! `single_overrides` collapses to one `only` route on the overridden gateway. Everything
//! below it is the flat channel map (`qris`, `gopay`, …), with `linkaja` walking QRIS's routes
//! under its own shared fee.
//!
//! A dry run walks the identical plan and writes nothing; the returned stats are the same, so
//! `--dry-run` can be trusted before a real sync.

use crate::payment_gateway::enums::{ChannelRoutingType, PaymentChannelKind, PaymentRouteRole};
use crate::payment_gateway::model;
use crate::payment_gateway::routing::{ChannelPolicy, RoutePolicy, RoutingPolicy, VaBankCatalog, VaBankDefinition};

/// How the sync went: PHP's `array{channels, routes, skipped}`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncStats {
    pub channels: i64,
    pub routes: i64,
    pub skipped: i64,
}

/// `sync($dryRun)`.
pub async fn sync(policy: &RoutingPolicy, dry_run: bool) -> laravel::Result<SyncStats> {
    let gateways = model::gateway_ids_by_name().await?;
    let stats = plan(policy, &gateways, !dry_run).await?;

    if !dry_run {
        crate::payment_gateway::realtime::routing_catalog_changed("policy_synced", None).await;
    }

    Ok(stats)
}

/// The one walk; `write = false` is the dry run.
async fn plan(
    policy: &RoutingPolicy,
    gateways: &std::collections::BTreeMap<String, String>,
    write: bool,
) -> laravel::Result<SyncStats> {
    let mut stats = SyncStats::default();
    let mut sort_order: i64 = 10;

    if let Some(va_policy) = policy.va_policy() {
        for bank in VaBankCatalog::all() {
            let channel = if write {
                Some(
                    model::upsert_channel(
                        &bank.channel_code(),
                        &bank.display_name,
                        PaymentChannelKind::Va,
                        ChannelRoutingType::Dual,
                        Some("va"),
                        Some(&bank.slug),
                        None,
                        sort_order,
                    )
                    .await?,
                )
            } else {
                None
            };
            sort_order += 10;
            stats.channels += 1;

            for (index, route) in build_va_routes(va_policy, &bank).iter().enumerate() {
                let Some(gateway_id) = gateways.get(&route.gateway) else {
                    stats.skipped += 1;
                    continue;
                };

                let Some((provider_type, provider_channel)) = provider_codes_for_va(&route.gateway, &bank) else {
                    stats.skipped += 1;
                    continue;
                };

                if write {
                    model::upsert_route(
                        &channel.as_ref().expect("a writing sync upserted the channel").id,
                        gateway_id,
                        provider_type,
                        provider_channel.as_deref(),
                        ((index + 1) as i64) * 10,
                        route.role,
                        route.settlement_days as i64,
                        route.fee.flat_idr,
                        route.fee.percent,
                        route.fee.vat_inclusive,
                        route.policy_tag.as_deref(),
                    )
                    .await?;
                }
                stats.routes += 1;
            }
        }
    }

    let non_va: [(&str, &str, PaymentChannelKind); 6] = [
        ("qris", "QRIS", PaymentChannelKind::Qris),
        ("gopay", "GoPay", PaymentChannelKind::Ewallet),
        ("ovo", "OVO", PaymentChannelKind::Ewallet),
        ("dana", "DANA", PaymentChannelKind::Ewallet),
        ("shopeepay", "ShopeePay", PaymentChannelKind::Ewallet),
        ("linkaja", "LinkAja", PaymentChannelKind::Ewallet),
    ];

    for (offset, (key, display, kind)) in non_va.iter().enumerate() {
        let Some(channel_policy) = policy.channel(key) else {
            continue;
        };

        let channel = if write {
            Some(
                model::upsert_channel(
                    key,
                    display,
                    *kind,
                    channel_policy.routing_type,
                    Some(key),
                    None,
                    channel_policy.cheap_alt_code.as_deref(),
                    sort_order + (offset as i64) * 10,
                )
                .await?,
            )
        } else {
            None
        };
        stats.channels += 1;

        let shared_fee = channel_policy.shared_fee.as_ref();
        let routes = if channel_policy.routing_type == ChannelRoutingType::QrisProxy {
            match policy.qris_policy() {
                Some(qris_policy) => qris_policy.routes.clone(),
                None => continue,
            }
        } else {
            channel_policy.routes.clone()
        };

        for (index, route) in routes.iter().enumerate() {
            let Some(gateway_id) = gateways.get(&route.gateway) else {
                stats.skipped += 1;
                continue;
            };

            let (provider_type, provider_channel) = if channel_policy.routing_type == ChannelRoutingType::QrisProxy {
                provider_codes_for_qris(&route.gateway)
            } else {
                provider_codes_for_channel(key, &route.gateway)
            };
            let fee = shared_fee.unwrap_or(&route.fee);

            if write {
                model::upsert_route(
                    &channel.as_ref().expect("a writing sync upserted the channel").id,
                    gateway_id,
                    provider_type,
                    provider_channel.as_deref(),
                    ((index + 1) as i64) * 10,
                    route.role,
                    route.settlement_days as i64,
                    fee.flat_idr,
                    fee.percent,
                    fee.vat_inclusive,
                    route.policy_tag.as_deref(),
                )
                .await?;
            }
            stats.routes += 1;
        }
    }

    Ok(stats)
}

/// `buildVaRoutes()`: the override collapse, else the provider-supported subset.
fn build_va_routes(va_policy: &ChannelPolicy, bank: &VaBankDefinition) -> Vec<RoutePolicy> {
    if let Some(overridden) = va_policy.override_gateway_for_bank(Some(&bank.slug)) {
        let template = va_policy
            .routes
            .iter()
            .find(|route| route.gateway == overridden)
            .or_else(|| va_policy.routes.first());

        return match template {
            Some(template) => vec![RoutePolicy {
                gateway: overridden.to_owned(),
                settlement_days: template.settlement_days,
                fee: template.fee.clone(),
                role: PaymentRouteRole::Only,
                provider_payment_type: None,
                provider_payment_channel: None,
                policy_tag: template.policy_tag.clone(),
            }],
            None => Vec::new(),
        };
    }

    va_policy
        .routes
        .iter()
        .filter(|route| match route.gateway.as_str() {
            "ipaymu" => bank.supports_ipaymu(),
            "midtrans" => bank.supports_midtrans(),
            _ => true,
        })
        .cloned()
        .collect()
}

/// `providerCodesForVa()`: `(type, bank code)` or `None` when the bank lacks that provider's
/// code, which is the row the materializer counts as skipped.
fn provider_codes_for_va(gateway: &str, bank: &VaBankDefinition) -> Option<(&'static str, Option<String>)> {
    match gateway {
        "midtrans" => bank.midtrans_code.clone().map(|code| ("bank_transfer", Some(code))),
        "ipaymu" => bank.ipaymu_code.clone().map(|code| ("va", Some(code))),
        _ => None,
    }
}

/// `providerCodesForQris()`.
fn provider_codes_for_qris(gateway: &str) -> (&'static str, Option<String>) {
    match gateway {
        "midtrans" => ("qris", None),
        "ipaymu" => ("qris", Some("qris".to_owned())),
        _ => ("qris", None),
    }
}

/// `providerCodesForChannel()`: a non-Midtrans route is always a QRIS path whose channel is the
/// key it came from.
fn provider_codes_for_channel(channel_key: &str, gateway: &str) -> (&'static str, Option<String>) {
    if channel_key == "qris" {
        return provider_codes_for_qris(gateway);
    }

    if gateway != "midtrans" {
        return ("qris", Some(channel_key.to_owned()));
    }

    let provider_type = match channel_key {
        "gopay" => "gopay",
        "ovo" => "ovo",
        "dana" => "dana",
        "shopeepay" => "shopeepay",
        _ => "qris",
    };

    (provider_type, None)
}
