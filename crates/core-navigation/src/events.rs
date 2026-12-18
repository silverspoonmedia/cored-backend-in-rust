//! `Events\MenuTreeChanged` and `Support\NavigationRealtime`.
//!
//! `MenuTreeChanged` is `ShouldBroadcastNow` on the shared private channel `navigation.menus`
//! under the dotted name `menu.tree.changed`: clients soft-refetch the tree, and a targeted
//! `user_id` narrows the refresh to one viewer without a channel per user. The payload is the
//! three keys `broadcastWith()` returns, in its order.
//!
//! `NavigationRealtime` is the publisher, gated on `BroadcastConnection::isConfigured()` only:
//! a host with no websocket server must not fail a menu edit because a ping could not go out,
//! so the helper decides and the service never branches.

use laravel::broadcast::Channel;
use laravel::config::broadcasting::Broadcasting;
use laravel::event::Event;

use core_platform::broadcasting::connection::is_configured;

/// `App\Domain\Navigation\Events\MenuTreeChanged`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(private = "navigation.menus", name = "menu.tree.changed", immediately))]
pub struct MenuTreeChanged {
    pub layout: String,
    pub action: String,
    /// PHP carries `null` unless a membership change targeted one viewer.
    pub target_user_id: Option<String>,
}

/// `NavigationRealtime`.
pub struct NavigationRealtime<'a> {
    pub broadcasting: &'a Broadcasting,
}

impl<'a> NavigationRealtime<'a> {
    pub fn new(broadcasting: &'a Broadcasting) -> Self {
        Self { broadcasting }
    }

    /// `enabled()`.
    pub fn enabled(&self) -> bool {
        is_configured(self.broadcasting)
    }

    /// `menuTreeChanged($layout, $action)`.
    pub async fn menu_tree_changed(&self, layout: &str, action: &str) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }

        MenuTreeChanged {
            layout: layout.to_owned(),
            action: action.to_owned(),
            target_user_id: None,
        }
        .dispatch()
        .await
    }

    /// `userTreeChanged($userId, $action = 'membership')`: a targeted refresh on the shared
    /// channel, which the SPA filters by `target_user_id`.
    pub async fn user_tree_changed(&self, user_id: &str, action: &str) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }

        MenuTreeChanged {
            layout: String::new(),
            action: action.to_owned(),
            target_user_id: Some(user_id.to_owned()),
        }
        .dispatch()
        .await
    }
}

/// The event's channel and name, for a caller that reads them without dispatching.
pub fn channel() -> laravel::Result<Channel> {
    Channel::private("navigation.menus")
}

#[cfg(test)]
mod tests {
    use super::*;

    use laravel::broadcast::Broadcast;

    #[test]
    fn the_event_rides_the_shared_private_channel() {
        assert_eq!(channel().expect("channel").name(), "navigation.menus");
        assert_eq!(MenuTreeChanged { layout: String::new(), action: String::new(), target_user_id: None }.broadcast_as(), "menu.tree.changed");
    }
}
