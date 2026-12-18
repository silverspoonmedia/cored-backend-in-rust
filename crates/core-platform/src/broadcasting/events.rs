//! The kernel's three realtime events, quoted from PHP's `ShouldBroadcastNow` classes.
//!
//! Each one is `immediately`: PHP uses `ShouldBroadcastNow`, so dispatching publishes without a
//! queue worker, and the admin view's soft refetch arrives while the request that changed the
//! row is still in flight. The payload is the keys `broadcastWith()` returns, in its order — the
//! event's `pub` fields — and the event name is `broadcastAs()`'s dotted name. Echo needs a
//! leading dot when listening for a dotted name, which is the client's rule, not the wire's.

use laravel::broadcast::{Broadcast, Channel};
use laravel::event::Event;

/// `App\Support\DomainAccess\Events\DomainVisibilityChanged`: the admin domain-access view
/// soft-refetches when a visibility flipped.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(private = "domain-access", name = "domain.visibility.changed", immediately))]
pub struct DomainVisibilityChanged {
    pub product_key: String,
    pub visibility: String,
}

/// `App\Support\Product\Events\ProductActivationChanged`: the admin list soft-refetches.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(private = "product-activations", name = "product.activation.changed", immediately))]
pub struct ProductActivationChanged {
    pub product_key: String,
    pub action: String,
    /// PHP carries `null` when the transition named no user, so the key is present and empty.
    pub user_id: Option<String>,
}

/// `App\Support\Settings\Events\SettingsGroupChanged`: the admin settings form soft-refetches
/// from the group's own channel (`settings.platform`, `settings.identity`).
///
/// The channel name depends on a value, so the derive cannot build it (`{group}` in a
/// placeholder would also accept any group string the same way, but PHP composes the name in
/// `broadcastOn()` with a join and the port keeps that). `broadcast_as` carries the dotted
/// event name the manual implementation must supply itself.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct SettingsGroupChanged {
    pub group: String,
    pub action: String,
}

impl Broadcast for SettingsGroupChanged {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private(format!("settings.{}", self.group))?])
    }

    fn broadcast_as(&self) -> &str {
        "settings.group.changed"
    }
}

#[cfg(test)]
mod tests {
    use laravel::broadcast::{Channel, ChannelKind};

    use super::*;

    fn wire(channel: &Channel) -> String {
        let prefix = match channel.kind() {
            ChannelKind::Public => "",
            ChannelKind::Private => "private-",
            ChannelKind::Presence => "presence-",
        };

        format!("{prefix}{}", channel.name())
    }

    #[test]
    fn the_visibility_event_names_its_channel_payload_and_name() {
        let event = DomainVisibilityChanged {
            product_key: "Archivd".into(),
            visibility: "private".into(),
        };

        assert_eq!(wire(&event.broadcast_on().unwrap()[0]), "private-domain-access");
        assert_eq!(event.broadcast_as(), "domain.visibility.changed");
        assert_eq!(
            event.broadcast_with().unwrap(),
            serde_json::json!({ "product_key": "Archivd", "visibility": "private" })
        );
    }

    #[test]
    fn an_activation_event_carries_a_null_user_and_keeps_the_key() {
        let event = ProductActivationChanged {
            product_key: "Media".into(),
            action: "suspend".into(),
            user_id: None,
        };

        assert_eq!(
            event.broadcast_with().unwrap(),
            serde_json::json!({ "product_key": "Media", "action": "suspend", "user_id": null }),
            "a `null` user is a present key, as PHP's nullable string serializes"
        );
        assert_eq!(wire(&event.broadcast_on().unwrap()[0]), "private-product-activations");
    }

    #[test]
    fn a_settings_event_is_scoped_to_its_group() {
        let event = SettingsGroupChanged {
            group: "identity".into(),
            action: "updated".into(),
        };

        let channel = &event.broadcast_on().unwrap()[0];
        assert_eq!(channel.kind(), ChannelKind::Private);
        assert_eq!(wire(channel), "private-settings.identity");
        assert_eq!(event.broadcast_as(), "settings.group.changed");
        assert_eq!(
            event.broadcast_with().unwrap(),
            serde_json::json!({ "group": "identity", "action": "updated" })
        );
    }
}
