//! `Services\PaymentChannelService`: the admin list, the buyer list, the single-channel read, and
//! the two switches the admin screen flips.
//!
//! `listAll()` orders by `sort_order` then `display_name` and sorts each channel's routes by role
//! then priority; `listAvailable()` asks the resolver, which drops a channel whose every route is
//! inactive, unconfigured, or policy-avoided. `getByCode()` is the buyer read, so it answers the
//! same viability question — an inactive channel or a channel with no viable route is `null`, and
//! the controller turns that into `404 Payment channel not found.`

use crate::payment_gateway::channels::resolver::{self, Resolver};
use crate::payment_gateway::channels::{ChannelRow, GatewayCredentials, RouteRow};
use crate::payment_gateway::model::{self, PaymentChannel};
use crate::payment_gateway::realtime;
use crate::payment_gateway::routing::RoutingPolicy;

/// `listAll()`: every channel with its routes and their gateways, in screen order.
pub async fn list_all() -> laravel::Result<Vec<ChannelRow>> {
    let channels = model::channels().await?;
    let mut rows: Vec<ChannelRow> = Vec::with_capacity(channels.len());

    for channel in channels {
        let routes = model::routes_for_channel(&channel.id).await?;
        let mut hydrated = resolver::hydrate(routes).await?;
        // `PaymentRouteSort::sortRoutes()`: role weight first, then priority, stable.
        hydrated.sort_by_key(|row| (row.route.route_role.weight(), row.route.priority));

        rows.push(ChannelRow {
            channel,
            routes: hydrated,
        });
    }

    rows.sort_by(|left, right| {
        left.channel
            .sort_order
            .cmp(&right.channel.sort_order)
            .then_with(|| left.channel.display_name.cmp(&right.channel.display_name))
    });

    Ok(rows)
}

/// `listAvailable()`: the resolver's viable channels, in screen order.
pub async fn list_available(policy: &RoutingPolicy, credentials: &GatewayCredentials) -> laravel::Result<Vec<ChannelRow>> {
    Resolver { policy, credentials }.list_available().await
}

/// `listAvailable($subtotal)`: each buyer channel with its fee quote for the subtotal, in
/// screen order.
pub async fn list_available_with_quotes(
    subtotal: f64,
    policy: &RoutingPolicy,
    credentials: &GatewayCredentials,
    locale: &str,
) -> laravel::Result<Vec<(ChannelRow, Option<serde_json::Value>)>> {
    let resolver = Resolver { policy, credentials };
    let rows = resolver.list_available().await?;

    let mut quoted = Vec::with_capacity(rows.len());
    for row in rows {
        let quote = resolver
            .winner(&row.channel, &row.routes)
            .and_then(|winner| {
                crate::payment_gateway::channels::resources::quote(&winner, subtotal, "IDR", locale)
            });
        quoted.push((row, quote));
    }

    Ok(quoted)
}

/// `getByCode($code)`: active **and** resolvable, else `null` — the controller's `404`.
pub async fn get_by_code(
    code: &str,
    policy: &RoutingPolicy,
    credentials: &GatewayCredentials,
) -> laravel::Result<Option<ChannelRow>> {
    let Some(channel) = model::channel_by_code(code).await? else {
        return Ok(None);
    };

    if !channel.is_active {
        return Ok(None);
    }

    let rows = resolver::hydrate(model::routes_for_channel(&channel.id).await?).await?;

    let winner = (Resolver { policy, credentials }).winner(&channel, &rows);

    if winner.is_none() {
        return Ok(None);
    }

    Ok(Some(ChannelRow {
        channel,
        routes: rows,
    }))
}

/// `update($code, ['is_active' => …])`: `firstOrFail()`, then the two realtime pings.
pub async fn update(code: &str, is_active: bool) -> laravel::Result<PaymentChannel> {
    let channel = match model::channel_by_code(code).await? {
        Some(channel) => channel,
        None => return Err(binding_miss()),
    };

    model::set_channel_active(&channel.id, is_active).await?;

    let updated = model::channel_by_code(code).await?.unwrap_or(channel);

    realtime::routing_catalog_changed("channel_updated", Some(&updated.code)).await;
    realtime::channel_changed("updated", Some(&updated.code)).await;

    Ok(updated)
}

/// `updateRoute($routeId, ['is_active' => …, 'priority' => …])`: `findOrFail('paymentGateway')`,
/// then only an unmanaged row takes the new priority.
pub async fn update_route(route_id: &str, is_active: Option<bool>, priority: Option<i64>) -> laravel::Result<RouteRow> {
    let route = match model::route(route_id).await? {
        Some(route) => route,
        None => return Err(binding_miss()),
    };

    let is_active = is_active.unwrap_or(route.is_active);
    let priority = if route.is_policy_managed {
        route.priority
    } else {
        priority.unwrap_or(route.priority)
    };

    model::update_route_switches(route_id, is_active, priority).await?;

    let saved = model::route(route_id).await?.unwrap_or(route);
    let channel_code = model::channel_code(&saved.payment_channel_id).await?;
    let rows = resolver::hydrate(vec![saved.clone()]).await?;

    realtime::routing_catalog_changed("route_updated", channel_code.as_deref()).await;
    realtime::channel_changed("route_updated", channel_code.as_deref()).await;

    rows.into_iter().next().map_or_else(|| Err(binding_miss()), Ok)
}

/// `findOrFail()`: the envelope the route-model binding answers.
pub fn binding_miss() -> laravel::Error {
    core_platform::support::envelope::error_of(
        core_platform::localization::get(core_platform::localization::FALLBACK, "api/common.data_not_found"),
        404,
        None,
    )
}
