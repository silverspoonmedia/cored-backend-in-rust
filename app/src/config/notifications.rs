//! `config/notifications.php`: the bell's delivery mode.

use laravel::config::Section;

/// Which transport the bell uses: `polling` (the default) or `realtime`, which needs a
/// broadcast connection and otherwise falls back to polling.
#[derive(Debug, Clone, Section)]
pub struct Notifications {
    #[env("NOTIFICATIONS_DELIVERY", default = "polling")]
    pub delivery: String,

    #[env("NOTIFICATIONS_POLLING_INTERVAL", default = 60)]
    pub polling_interval: i64,
}
