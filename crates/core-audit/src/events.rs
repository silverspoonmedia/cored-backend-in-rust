//! `ActivityLogAppended` and `ErrorLogRecorded`: the admin lists' soft-refetch pings.
//!
//! Both ride a fixed private channel (`logs.activity`, `logs.errors`) under a dotted name, with
//! an ids-only payload — a log name plus an event, or a level plus a type. Properties never
//! travel: they may hold request data the admin list is the only place allowed to render.
//!
//! Neither event is dispatched when no broadcast driver is configured, which mirrors
//! `BroadcastConnection::isConfigured()` in the PHP writers.

use laravel::config::broadcasting::Broadcasting;
use laravel::broadcast::{Broadcast, Channel};
use laravel::event::Event;

/// `App\Domain\ActivityLog\Events\ActivityLogAppended`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct ActivityLogAppended {
    pub log_name: String,
    pub event: String,
}

impl Broadcast for ActivityLogAppended {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private("logs.activity")?])
    }

    fn broadcast_as(&self) -> &str {
        "log.activity.appended"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(serde_json::json!({ "log_name": self.log_name, "event": self.event }))
    }
}

/// `App\Domain\ErrorLog\Events\ErrorLogRecorded`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct ErrorLogRecorded {
    pub level: String,
    pub r#type: String,
}

impl Broadcast for ErrorLogRecorded {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private("logs.errors")?])
    }

    fn broadcast_as(&self) -> &str {
        "log.error.recorded"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(serde_json::json!({ "level": self.level, "type": self.r#type }))
    }
}

/// `ActivityLogRealtime::appended()`: fire only when a driver is configured.
pub async fn activity_appended(log_name: &str, event: &str) {
    if !configured() {
        return;
    }

    let _ = ActivityLogAppended {
        log_name: log_name.to_owned(),
        event: event.to_owned(),
    }
    .dispatch()
    .await;
}

/// `ErrorLogRealtime::recorded()`.
pub async fn error_recorded(level: &str, r#type: &str) {
    if !configured() {
        return;
    }

    let _ = ErrorLogRecorded { level: level.to_owned(), r#type: r#type.to_owned() }
        .dispatch()
        .await;
}

/// `BroadcastConnection::isConfigured()` — the same reading Notification's bell uses.
fn configured() -> bool {
    core_platform::broadcasting::connection::is_configured(&Broadcasting::default())
}
