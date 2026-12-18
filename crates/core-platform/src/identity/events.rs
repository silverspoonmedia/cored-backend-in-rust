//! The three Identity realtime events, quoted from PHP's `ShouldBroadcastNow` classes.
//!
//! `RbacRealtime` fires them after a role/permission or user mutation, so an open RBAC view or
//! user table soft-refetches without polling. Each payload is ids and an action word only — a
//! user list ping carries no PII — and each lives on its own `rbac.*` channel so a view
//! subscribes to the one it renders.

use laravel::event::Event;

/// `App\Domain\Identity\Events\RolePermissionChanged`: on `private-rbac`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(private = "rbac", name = "rbac.role.permission.changed", immediately))]
pub struct RolePermissionChanged {
    pub action: String,
    pub role_id: Option<String>,
    pub user_id: Option<String>,
}

/// `App\Domain\Identity\Events\UserListChanged`: on `private-rbac.users`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(private = "rbac.users", name = "rbac.user.list.changed", immediately))]
pub struct UserListChanged {
    pub action: String,
    pub user_id: Option<String>,
}

/// `App\Domain\Identity\Events\RoleListChanged`: on `private-rbac.roles`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(private = "rbac.roles", name = "rbac.role.list.changed", immediately))]
pub struct RoleListChanged {
    pub action: String,
    pub role_id: Option<String>,
}
