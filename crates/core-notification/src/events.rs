//! `Events\UserActivityNotificationReceived`: the bell's realtime ping.
//!
//! `ShouldBroadcastNow` on the viewer's private channel `App.Models.User.{id}` under the dotted
//! name `activity-notification.received`. The payload is the three keys `broadcastWith()`
//! returns, in its order — a client updates the badge and reloads one table without HTTP.

use laravel::broadcast::{Broadcast, Channel};
use laravel::event::Event;

use super::kind::NotificationType;

/// `App\Domain\Notification\Events\UserActivityNotificationReceived`.
///
/// The channel name depends on the recipient, so `broadcast_on` is composed by hand and the
/// payload is `broadcast_with`. Field order in the payload is the key order a client reads.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct UserActivityNotificationReceived {
    pub user_id: String,
    pub r#type: NotificationType,
    pub unread_count: i64,
}

impl UserActivityNotificationReceived {
    pub fn new(user_id: impl Into<String>, r#type: NotificationType, unread_count: i64) -> Self {
        Self { user_id: user_id.into(), r#type, unread_count }
    }
}

impl Broadcast for UserActivityNotificationReceived {
    /// `broadcastOn()`: the private channel named after the viewer.
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private(format!("App.Models.User.{}", self.user_id))?])
    }

    /// `broadcastAs()`.
    fn broadcast_as(&self) -> &str {
        "activity-notification.received"
    }

    /// `broadcastWith()`, in key order.
    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(serde_json::json!({
            "type": self.r#type.value(),
            "table_id": self.r#type.table_id(),
            "unread_count": self.unread_count,
        }))
    }
}

#[cfg(test)]
mod tests {
    use laravel::broadcast::{Broadcast, ChannelKind};

    use super::*;

    #[test]
    fn the_ping_rides_the_viewers_private_channel() {
        let event = UserActivityNotificationReceived::new("u-1", NotificationType::UserCreated, 3);
        let channel = &event.broadcast_on().expect("channel")[0];

        assert_eq!(channel.kind(), ChannelKind::Private);
        assert_eq!(channel.name(), "App.Models.User.u-1");
        assert_eq!(event.broadcast_as(), "activity-notification.received");
    }

    #[test]
    fn the_payload_carries_the_type_table_and_count() {
        let event = UserActivityNotificationReceived::new("u-1", NotificationType::UserDeleted, 2);

        assert_eq!(
            event.broadcast_with().expect("payload"),
            serde_json::json!({ "type": "user_deleted", "table_id": "users-table", "unread_count": 2 })
        );
    }

    #[test]
    fn a_personal_type_carries_a_null_table() {
        let event = UserActivityNotificationReceived::new("u-1", NotificationType::AccountUpdated, 0);

        assert_eq!(event.broadcast_with().expect("payload")["table_id"], serde_json::Value::Null);
    }
}
