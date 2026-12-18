//! `Policies\ServicePolicy` and `Policies\ServicePurchasePolicy`: one permission probe per
//! ability, answering the port's [`Access`] instead of a Laravel `Response`.

use laravel::auth::Access;

use core_platform::identity::rbac_database::DatabaseRbac;
use core_platform::identity::role::RoleService;
use core_platform::localization;

use crate::service::model::{Service, ServicePurchase};

/// `ServicePolicy`.
pub struct ServicePolicy;

impl ServicePolicy {
    /// `viewAny()` / `view()`: `view service`.
    pub async fn view(actor_id: &str) -> Access {
        check(actor_id, &["view service"]).await
    }

    /// `create()` / `update()` / `delete()`: `manage service`.
    pub async fn manage(actor_id: &str) -> Access {
        check(actor_id, &["manage service"]).await
    }

    /// `purchase()`: `purchase service` or `initiate payment`.
    pub async fn purchase(actor_id: &str, _service: &Service) -> Access {
        check(actor_id, &["purchase service", "initiate payment"]).await
    }
}

/// `ServicePurchasePolicy`.
pub struct ServicePurchasePolicy;

impl ServicePurchasePolicy {
    /// `view()` / `updateQuantity()`: staff, or the buyer themselves.
    pub async fn view(actor_id: &str, purchase: &ServicePurchase) -> Access {
        if can(actor_id, &["view service", "view invoice"]).await || purchase.user_id == actor_id {
            return Access::allow();
        }

        denied()
    }
}

/// `$actor->can()` over any of the permissions.
async fn check(actor_id: &str, permissions: &[&str]) -> Access {
    if can(actor_id, permissions).await {
        Access::allow()
    } else {
        denied()
    }
}

async fn can(actor_id: &str, permissions: &[&str]) -> bool {
    let role_service = RoleService::new(DatabaseRbac);

    for permission in permissions {
        if role_service.can(actor_id, permission).await.unwrap_or(false) {
            return true;
        }
    }

    false
}

/// `deny(__('api/services.policy.denied'))`.
fn denied() -> Access {
    Access::deny(localization::get(localization::FALLBACK, "api/services.policy.denied"))
}
