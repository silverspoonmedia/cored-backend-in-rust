//! `Events\{ServiceCatalogChanged,ServicePurchaseChanged}`: the SPA's soft-refetch pings.
//!
//! The catalog ping rides `services.catalog`; a purchase ping rides
//! `services.purchase.{id}`. Nothing is dispatched when no broadcast driver is configured.

use laravel::broadcast::{Broadcast, Channel};
use laravel::config::broadcasting::Broadcasting;
use laravel::event::Event;

/// `App\Domain\Service\Events\ServiceCatalogChanged`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct ServiceCatalogChanged {
    pub action: String,
    pub service_id: Option<String>,
}

impl Broadcast for ServiceCatalogChanged {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private("services.catalog")?])
    }

    fn broadcast_as(&self) -> &str {
        "service.catalog.changed"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(serde_json::json!({
            "action": self.action,
            "service_id": self.service_id,
        }))
    }
}

/// `App\Domain\Service\Events\ServicePurchaseChanged`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(immediately))]
pub struct ServicePurchaseChanged {
    pub purchase_id: String,
    pub action: String,
}

impl Broadcast for ServicePurchaseChanged {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Channel::private(format!("services.purchase.{}", self.purchase_id))?])
    }

    fn broadcast_as(&self) -> &str {
        "service.purchase.changed"
    }

    fn broadcast_with(&self) -> laravel::Result<serde_json::Value> {
        Ok(serde_json::json!({
            "purchase_id": self.purchase_id,
            "action": self.action,
        }))
    }
}

/// `ServiceRealtime::catalogChanged()`: dispatched only on a configured broadcaster.
pub async fn catalog_changed(action: &str, service_id: Option<&str>) {
    if !configured() {
        return;
    }

    ServiceCatalogChanged {
        action: action.to_owned(),
        service_id: service_id.map(str::to_owned),
    }
    .dispatch()
    .await
    .ok();
}

/// `ServiceRealtime::purchaseChanged()`.
pub async fn purchase_changed(purchase_id: &str, action: &str) {
    if !configured() {
        return;
    }

    ServicePurchaseChanged {
        purchase_id: purchase_id.to_owned(),
        action: action.to_owned(),
    }
    .dispatch()
    .await
    .ok();
}

fn configured() -> bool {
    core_platform::broadcasting::connection::is_configured(&Broadcasting::default())
}
