//! `CurrencyChanged`: the admin list's soft-refetch ping, on `settings.currencies`.
//!
//! The wire name stays `service.currency.changed` because the SPA subscribes to it — a rename
//! is a client contract change, not part of the internal namespace move. Nothing is dispatched
//! when no broadcast driver is configured.

use laravel::broadcast::{Broadcast, Channel};
use laravel::config::broadcasting::Broadcasting;
use laravel::event::Event;

/// `App\Domain\Currency\Events\CurrencyChanged`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct CurrencyChanged {
    pub action: String,
    pub currency_code: Option<String>,
}

impl Broadcast for CurrencyChanged {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private("settings.currencies")?])
    }

    fn broadcast_as(&self) -> &str {
        "service.currency.changed"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(serde_json::json!({
            "action": self.action,
            "currency_code": self.currency_code,
        }))
    }
}

/// `CurrencyAdminService::currencyChanged()`: dispatched only on a configured broadcaster.
pub async fn changed(action: &str, currency_code: Option<&str>) {
    if !configured() {
        return;
    }

    CurrencyChanged {
        action: action.to_owned(),
        currency_code: currency_code.map(str::to_owned),
    }
    .dispatch()
    .await
    .ok();
}

/// `BroadcastConnection::isConfigured()`.
fn configured() -> bool {
    core_platform::broadcasting::connection::is_configured(&Broadcasting::default())
}
