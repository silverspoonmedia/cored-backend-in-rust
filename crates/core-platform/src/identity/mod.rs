//! `App\Domain\Identity`: users, the RBAC ladder, its policies and the SPA's lookups.
//!
//! The pieces are the ones PHP's domain directory holds, in the same roles: `kinds` and `role`
//! are the enums and the ladder service, `rbac_database` and `repository` are the two tables
//! behind them, `policy` is `UserPolicy`, `resources` is what the wire carries, `service` is
//! `UserManagementService`, `lookup` is the two Select2 endpoints, and `events`/`realtime`
//! are the mutation pings.
//!
//! Nothing here reads configuration or binds a collaborator: a host composes
//! [`RoleService`] over [`RbacStore`] and [`UserStore`], which is what lets the ladder rules be
//! proved without a database.

pub mod auth;
pub mod events;
pub mod kinds;
pub mod lookup;
pub mod models;
pub mod policy;
pub mod rbac_database;
pub mod realtime;
pub mod repository;
pub mod requests;
pub mod resources;
pub mod role;
pub mod seed;
pub mod service;

pub use events::{RoleListChanged, RolePermissionChanged, UserListChanged};
pub use kinds::DomainKind;
pub use lookup::{LookupInput, LookupPage, LookupResult, LookupService};
pub use models::{OAuthAccountRow, OAuthProvider};
pub use policy::UserPolicy;
pub use realtime::RbacRealtime;
pub use repository::{DatabaseUserStore, UserPage, UserPatch, UserStore};
pub use requests::{FieldErrors, IndexUser, LookupRequest, StoreUser, UpdateUser, assignable_names, is_uuid};
pub use resources::{UserRow, present_role, user_row_actions};
pub use role::{GUARD, PermissionRow, RbacStore, RoleRow, RoleSelection, RoleService, USER_MORPH};
pub use service::{NoHooks, UserInput, UserManagementService, UserMutationHooks};

pub use rbac_database::DatabaseRbac;
pub use seed as role_seeder;
