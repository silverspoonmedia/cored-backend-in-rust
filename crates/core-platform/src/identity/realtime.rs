//! `App\Domain\Identity\Support\RbacRealtime`: fire an event after a mutation, but only when a
//! broadcast driver is configured.
//!
//! One `enabled()` check guards three calls, exactly as PHP does. A host with no websocket
//! server must not fail a user edit because a soft-refetch ping could not be delivered, so the
//! helper decides and the caller never branches.

use laravel::config::broadcasting::Broadcasting;

use crate::broadcasting::connection::is_configured;
use crate::identity::events::{RoleListChanged, RolePermissionChanged, UserListChanged};

/// `RbacRealtime`.
pub struct RbacRealtime<'a> {
    pub broadcasting: &'a Broadcasting,
}

impl<'a> RbacRealtime<'a> {
    pub fn new(broadcasting: &'a Broadcasting) -> Self {
        Self { broadcasting }
    }

    /// `enabled()`.
    pub fn enabled(&self) -> bool {
        is_configured(self.broadcasting)
    }

    /// `changed($action, $roleId, $userId)`.
    pub async fn changed(&self, action: &str, role_id: Option<&str>, user_id: Option<&str>) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }

        RolePermissionChanged {
            action: action.to_owned(),
            role_id: role_id.map(str::to_owned),
            user_id: user_id.map(str::to_owned),
        }
        .dispatch()
        .await
    }

    /// `userListChanged($action, $userId)`.
    pub async fn user_list_changed(&self, action: &str, user_id: Option<&str>) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }

        UserListChanged {
            action: action.to_owned(),
            user_id: user_id.map(str::to_owned),
        }
        .dispatch()
        .await
    }

    /// `roleListChanged($action, $roleId)`.
    pub async fn role_list_changed(&self, action: &str, role_id: Option<&str>) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }

        RoleListChanged {
            action: action.to_owned(),
            role_id: role_id.map(str::to_owned),
        }
        .dispatch()
        .await
    }
}
