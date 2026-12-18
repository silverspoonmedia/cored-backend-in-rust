//! `App\Support\{DomainAccess\Support\DomainAccessRealtime, Product\Support\ProductActivationRealtime,
//! Settings\Support\SettingsRealtime}`: fire an event after a mutation, but only when a
//! broadcast driver is configured.
//!
//! The gate is the whole point: PHP's three classes are one `enabled()` check and one `event(...)`
//! call, and a host with `BROADCAST_CONNECTION=null` (or no websocket server at all) must not fail
//! a request because a notification could not be delivered. So each helper is a function, not
//! an object: the caller passes the connection settings it already has, the helper decides, and
//! a `guest`-or-polling host gets silence with no branch of its own.
//!
//! Delivery is `immediately` on the event itself (`ShouldBroadcastNow` in PHP), so a failed
//! publish is the request's failure exactly as in the oracle.

use laravel::config::broadcasting::Broadcasting;

use crate::broadcasting::connection::is_configured;
use crate::broadcasting::events::{DomainVisibilityChanged, ProductActivationChanged, SettingsGroupChanged};

/// `DomainAccessRealtime`: a visibility changed, so the admin view soft-refetches.
pub struct DomainAccessRealtime<'a> {
    pub broadcasting: &'a Broadcasting,
}

impl<'a> DomainAccessRealtime<'a> {
    pub fn new(broadcasting: &'a Broadcasting) -> Self {
        Self { broadcasting }
    }

    /// `enabled()`.
    pub fn enabled(&self) -> bool {
        is_configured(self.broadcasting)
    }

    /// `visibilityChanged($productKey, $visibility)`.
    pub async fn visibility_changed(&self, product_key: &str, visibility: &str) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }

        DomainVisibilityChanged {
            product_key: product_key.to_owned(),
            visibility: visibility.to_owned(),
        }
        .dispatch()
        .await
    }
}

/// `ProductActivationRealtime`: a transition landed, so the admin list soft-refetches.
pub struct ProductActivationRealtime<'a> {
    pub broadcasting: &'a Broadcasting,
}

impl<'a> ProductActivationRealtime<'a> {
    pub fn new(broadcasting: &'a Broadcasting) -> Self {
        Self { broadcasting }
    }

    /// `enabled()`.
    pub fn enabled(&self) -> bool {
        is_configured(self.broadcasting)
    }

    /// `activationChanged($productKey, $action, $userId)`.
    pub async fn activation_changed(
        &self,
        product_key: &str,
        action: &str,
        user_id: Option<&str>,
    ) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }

        ProductActivationChanged {
            product_key: product_key.to_owned(),
            action: action.to_owned(),
            user_id: user_id.map(str::to_owned),
        }
        .dispatch()
        .await
    }
}

/// `SettingsRealtime`: group values were written, so the admin form soft-refetches.
pub struct SettingsRealtime<'a> {
    pub broadcasting: &'a Broadcasting,
}

impl<'a> SettingsRealtime<'a> {
    pub fn new(broadcasting: &'a Broadcasting) -> Self {
        Self { broadcasting }
    }

    /// `enabled()`.
    pub fn enabled(&self) -> bool {
        is_configured(self.broadcasting)
    }

    /// `groupChanged($group, $action)`.
    pub async fn group_changed(&self, group: &str, action: &str) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }

        SettingsGroupChanged {
            group: group.to_owned(),
            action: action.to_owned(),
        }
        .dispatch()
        .await
    }
}
