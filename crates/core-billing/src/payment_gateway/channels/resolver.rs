//! `Services\Payment\{PaymentChannelResolver,PaymentGatewayCredentialChecker}`: which channels a
//! buyer may pick, and which of a channel's provider routes is viable right now.
//!
//! A route is viable when its gateway is active, its fee tag is not avoided by the channel's
//! routing policy, and the gateway's credentials are configured. The winner is the first after
//! sorting by role weight (`only`/`primary` before `fallback`) then by priority.

use crate::payment_gateway::channels::{ChannelRow, GatewayCredentials, RouteRow};
use crate::payment_gateway::model::{self, PaymentChannel, PaymentChannelRoute};
use crate::payment_gateway::routing::{ChannelPolicy, RoutingPolicy};

/// `PaymentChannelResolver`: the policy and the credentials are handed in, so the resolver stays a
/// pure read over rows the caller already loaded.
pub struct Resolver<'a> {
    pub policy: &'a RoutingPolicy,
    pub credentials: &'a GatewayCredentials,
}

impl<'a> Resolver<'a> {
    /// `resolve($channelCode)`: the channel, its winning route, and that route's gateway.
    pub async fn resolve(&self, channel_code: &str) -> laravel::Result<Option<ChannelRow>> {
        let Some(channel) = model::channel_by_code(channel_code).await? else {
            return Ok(None);
        };

        if !channel.is_active {
            return Ok(None);
        }

        let rows = self.routes_for(&channel).await?;
        let Some(route) = self.winner(&channel, &rows) else {
            return Ok(None);
        };

        Ok(Some(ChannelRow {
            channel,
            routes: vec![route],
        }))
    }

    /// `listAvailable()`: every active channel with at least one viable route, in screen order.
    pub async fn list_available(&self) -> laravel::Result<Vec<ChannelRow>> {
        let channels = model::channels().await?;
        let mut available = Vec::new();

        for channel in channels.into_iter().filter(|channel| channel.is_active) {
            let rows = self.routes_for(&channel).await?;
            if self.winner(&channel, &rows).is_none() {
                continue;
            }

            available.push(ChannelRow {
                channel,
                routes: rows,
            });
        }

        available.sort_by(|left, right| {
            left.channel
                .sort_order
                .cmp(&right.channel.sort_order)
                .then_with(|| left.channel.display_name.cmp(&right.channel.display_name))
        });

        Ok(available)
    }

    /// `resolveRouteForChannel($channel)`, over rows already loaded.
    pub fn winner(&self, channel: &PaymentChannel, rows: &[RouteRow]) -> Option<RouteRow> {
        self.viable_routes(channel, rows).into_iter().next()
    }

    /// `listViableRoutes($channel)`: the sorted viable subset.
    pub fn viable_routes(&self, channel: &PaymentChannel, rows: &[RouteRow]) -> Vec<RouteRow> {
        let policy = self.channel_policy(channel);

        let mut viable: Vec<&RouteRow> = rows
            .iter()
            .filter(|row| row.route.is_active)
            .filter(|row| {
                row.gateway
                    .as_ref()
                    .is_some_and(|gateway| gateway.is_active)
            })
            .filter(|row| {
                !policy.is_some_and(|policy| policy.is_avoided_tag(row.route.policy_tag.as_deref()))
            })
            .filter(|row| {
                row.gateway
                    .as_ref()
                    .is_some_and(|gateway| self.credentials.is_configured(&gateway.name))
            })
            .collect();

        // `sortBy([roleWeight, priority])` is a stable sort, so two routes that agree on both
        // keep the order the query returned.
        viable.sort_by_key(|row| (row.route.route_role.weight(), row.route.priority));

        viable.into_iter().cloned().collect()
    }

    /// `channelPolicy($channel)`: `policy_key ?? code`, with every `va_*` bank collapsing to `va`.
    pub fn channel_policy(&self, channel: &PaymentChannel) -> Option<&ChannelPolicy> {
        let mut key = channel.policy_key.clone().unwrap_or_else(|| channel.code.clone());

        if channel.code.starts_with("va_") {
            key = "va".to_owned();
        }

        self.policy.channel(&key)
    }

    /// `$channel->routes()->with('paymentGateway')->get()`, sorted the way the admin list shows it.
    async fn routes_for(&self, channel: &PaymentChannel) -> laravel::Result<Vec<RouteRow>> {
        let routes: Vec<PaymentChannelRoute> = model::routes_for_channel(&channel.id).await?;
        hydrate(routes).await
    }
}

/// `payment_channels/{id}` rows with `routes.paymentGateway` loaded for a whole channel.
pub async fn hydrate(routes: Vec<PaymentChannelRoute>) -> laravel::Result<Vec<RouteRow>> {
    let gateway_ids: Vec<String> = {
        let mut ids: Vec<String> = routes.iter().map(|route| route.payment_gateway_id.clone()).collect();
        ids.sort();
        ids.dedup();
        ids
    };
    let gateways = gateways_by_id(&gateway_ids).await?;

    Ok(routes
        .into_iter()
        .map(|route| RouteRow {
            gateway: gateways.get(&route.payment_gateway_id).cloned(),
            route,
        })
        .collect())
}

/// `PaymentGateway::query()->whereIn('id', $ids)->get()->keyBy('id')`.
pub async fn gateways_by_id(ids: &[String]) -> laravel::Result<std::collections::HashMap<String, model::PaymentGateway>> {
    if ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }

    Ok(model::gateways_by_id(ids)
        .await?
        .into_iter()
        .map(|gateway| (gateway.id.clone(), gateway))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payment_gateway::enums::{ChannelRoutingType, PaymentChannelKind, PaymentRouteRole};
    use std::collections::BTreeMap;

    fn channel(code: &str, policy_key: Option<&str>) -> PaymentChannel {
        PaymentChannel {
            id: format!("channel-{code}"),
            code: code.to_owned(),
            display_name: code.to_owned(),
            kind: PaymentChannelKind::Va,
            is_active: true,
            sort_order: 10,
            provider_bank_code: None,
            cheap_alt_code: None,
            routing_type: ChannelRoutingType::Dual,
            policy_key: policy_key.map(str::to_owned),
            created_at: None,
            updated_at: None,
        }
    }

    fn route_row(id: &str, gateway: &str, priority: i64, role: PaymentRouteRole, tag: Option<&str>) -> RouteRow {
        RouteRow {
            route: PaymentChannelRoute {
                id: id.to_owned(),
                payment_channel_id: "channel-va_bca".to_owned(),
                payment_gateway_id: format!("gateway-{gateway}"),
                provider_payment_type: "va".to_owned(),
                provider_payment_channel: Some("bca".to_owned()),
                priority,
                route_role: role,
                settlement_days: 2,
                fee_flat: Some(3500),
                fee_percent: None,
                fee_vat_inclusive: false,
                policy_tag: tag.map(str::to_owned),
                is_policy_managed: true,
                is_active: true,
                created_at: None,
                updated_at: None,
            },
            gateway: Some(model::PaymentGateway {
                id: format!("gateway-{gateway}"),
                name: gateway.to_owned(),
                display_name: gateway.to_owned(),
                is_active: true,
                priority: 10,
                created_at: None,
                updated_at: None,
            }),
        }
    }

    #[test]
    fn a_va_bank_resolves_through_the_va_policy_and_prefers_primary_over_fallback() {
        let policy = crate::payment_gateway::routing::RoutingPolicyLoader::load(
            &crate::payment_gateway::default_policy_path(),
        )
        .expect("the shipped policy loads");
        let credentials = GatewayCredentials {
            midtrans_server_key: Some("key".to_owned()),
            ipaymu_api_key: Some("key".to_owned()),
            ipaymu_va: Some("va".to_owned()),
        };
        let resolver = Resolver {
            policy: &policy,
            credentials: &credentials,
        };

        let rows = vec![
            route_row("fallback", "midtrans", 10, PaymentRouteRole::Fallback, None),
            route_row("primary", "ipaymu", 20, PaymentRouteRole::Primary, None),
        ];
        let winner = resolver.winner(&channel("va_bca", Some("va")), &rows).expect("a viable route");

        assert_eq!(winner.route.id, "primary", "role weight outranks priority");
    }

    #[test]
    fn a_gateway_without_credentials_never_wins() {
        let policy = crate::payment_gateway::routing::RoutingPolicy {
            channels: BTreeMap::new(),
        };
        let credentials = GatewayCredentials {
            midtrans_server_key: None,
            ipaymu_api_key: Some("key".to_owned()),
            ipaymu_va: Some("va".to_owned()),
        };
        let resolver = Resolver {
            policy: &policy,
            credentials: &credentials,
        };

        let rows = vec![
            route_row("midtrans", "midtrans", 10, PaymentRouteRole::Primary, None),
            route_row("ipaymu", "ipaymu", 20, PaymentRouteRole::Fallback, None),
        ];
        let winner = resolver.winner(&channel("va_bca", None), &rows).expect("the configured gateway");

        assert_eq!(winner.route.id, "ipaymu");
    }

    #[test]
    fn an_avoided_tag_and_a_missing_gateway_both_disqualify_a_route() {
        let policy = crate::payment_gateway::routing::RoutingPolicyLoader::load(
            &crate::payment_gateway::default_policy_path(),
        )
        .expect("the shipped policy loads");
        let credentials = GatewayCredentials {
            midtrans_server_key: Some("key".to_owned()),
            ipaymu_api_key: Some("key".to_owned()),
            ipaymu_va: Some("va".to_owned()),
        };
        let resolver = Resolver {
            policy: &policy,
            credentials: &credentials,
        };

        let qris = channel("qris", Some("qris"));
        let avoided = route_row("avoided", "ipaymu", 10, PaymentRouteRole::Fallback, Some("ipaymu_h0"));
        let orphan = RouteRow {
            gateway: None,
            ..route_row("orphan", "midtrans", 20, PaymentRouteRole::Primary, None)
        };

        assert!(resolver.winner(&qris, &[avoided, orphan]).is_none());
    }
}
