//! `App\Domain\Identity\Models\Role` and `RoleService`: the RBAC ladder.
//!
//! Spatie's tables are squashed into this crate's migrations; the service above them is the
//! part PHP actually reasons with. A **level** is the ladder position — the smallest number is
//! the highest authority — and only `core` roles carry one, so a product audience never
//! competes with Root for rank.
//!
//! `RoleService` answers four questions: what level the actor holds, which roles the actor may
//! hand out, whether the actor may *see* a target, and whether every role of a target sits
//! below the actor (the edit/delete rule). They are the same four the PHP policy asks, so the
//! denial sentences match.

use async_trait::async_trait;

use super::kinds::DomainKind;

/// The morph name PHP stores in `model_has_roles.model_type` / `model_has_permissions`.
pub const USER_MORPH: &str = "App\\Domain\\Identity\\Models\\User";

/// The guard every Identity row carries.
pub const GUARD: &str = "api";

/// One `roles` row, as the ladder reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleRow {
    pub id: String,
    pub name: String,
    pub guard_name: String,
    pub domain_kind: DomainKind,
    /// `None` is a role outside the ladder — a beta-tester audience, which no hierarchy
    /// question can rank.
    pub level: Option<i64>,
}

/// One `permissions` row, named by the ability string the policy checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRow {
    pub id: String,
    pub name: String,
    pub guard_name: String,
    pub domain_kind: DomainKind,
}

/// `LookupService::roles()` / `hydrateRoles()`: core roles, by level, optionally filtered.
#[derive(Debug, Clone, Default)]
pub struct RoleSelection<'a> {
    /// `$search`: `%like%` on `name`.
    pub search: Option<&'a str>,
    /// `$ids`: `whereIn('id', …)`.
    pub ids: Option<&'a [&'a str]>,
    /// `take($perPage + 1)->skip($offset)`.
    pub limit: Option<u64>,
    pub offset: u64,
}

/// The RBAC tables behind the service, so the policy can be tested without a database.
#[async_trait]
pub trait RbacStore: Send + Sync {
    /// `$user->roles()` through `model_has_roles`, every core and product row.
    async fn roles_of(&self, user_id: &str) -> laravel::Result<Vec<RoleRow>>;

    /// `$user->getAllPermissions()`: `model_has_permissions` plus `role_has_permissions` of
    /// every role the user holds, as ability names.
    async fn permissions_of(&self, user_id: &str) -> laravel::Result<Vec<String>>;

    /// `Role::query()->core()->where('guard_name', …)->where('level', '>', …)->orderBy('level')`.
    async fn roles_above_level(&self, guard_name: &str, level: i64) -> laravel::Result<Vec<RoleRow>>;

    /// `Role::query()->core()->where('guard_name', …)->orderBy('level')`, optionally narrowed to
    /// a name search or a set of ids — the select2 role lookup.
    async fn core_roles(&self, menu: RoleSelection<'_>) -> laravel::Result<Vec<RoleRow>>;

    /// `syncRoles([...])`: replace every pivot row of the user with the named roles.
    async fn sync_roles(&self, user_id: &str, role_names: &[String]) -> laravel::Result<()>;
}

/// `RoleService`: the hierarchy rules, over the store the host binds.
#[async_trait]
impl<T> RbacStore for &T
where
    T: RbacStore + ?Sized,
{
    async fn roles_of(&self, user_id: &str) -> laravel::Result<Vec<RoleRow>> {
        (**self).roles_of(user_id).await
    }

    async fn permissions_of(&self, user_id: &str) -> laravel::Result<Vec<String>> {
        (**self).permissions_of(user_id).await
    }

    async fn roles_above_level(&self, guard_name: &str, level: i64) -> laravel::Result<Vec<RoleRow>> {
        (**self).roles_above_level(guard_name, level).await
    }

    async fn core_roles(&self, menu: RoleSelection<'_>) -> laravel::Result<Vec<RoleRow>> {
        (**self).core_roles(menu).await
    }

    async fn sync_roles(&self, user_id: &str, role_names: &[String]) -> laravel::Result<()> {
        (**self).sync_roles(user_id, role_names).await
    }
}

/// `RoleService`: the hierarchy rules, over the store the host binds.
#[derive(Debug, Clone)]
pub struct RoleService<S> {
    store: S,
}

impl<S> RoleService<S>
where
    S: RbacStore,
{
    pub fn new(store: S) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    /// `getRoleLevels($user)`: core levels only.
    pub async fn role_levels(&self, user_id: &str) -> laravel::Result<Vec<i64>> {
        self.role_levels_for(user_id, DomainKind::Core).await
    }

    /// `getRoleLevelsFor($user, $kind)`.
    pub async fn role_levels_for(&self, user_id: &str, kind: DomainKind) -> laravel::Result<Vec<i64>> {
        Ok(self
            .store
            .roles_of(user_id)
            .await?
            .into_iter()
            .filter(|role| role.domain_kind == kind)
            .filter_map(|role| role.level)
            .collect())
    }

    /// `getLowestRoleLevel($user)`: the smallest core level, or `None` when the user holds
    /// no core role.
    pub async fn lowest_role_level(&self, user_id: &str) -> laravel::Result<Option<i64>> {
        Ok(self.role_levels(user_id).await?.into_iter().min())
    }

    /// `getLowestRoleLevelFor($user, $kind)`.
    pub async fn lowest_role_level_for(&self, user_id: &str, kind: DomainKind) -> laravel::Result<Option<i64>> {
        Ok(self.role_levels_for(user_id, kind).await?.into_iter().min())
    }

    /// `getAssignableRoles($actor)`: core roles strictly below the actor, in ladder order.
    ///
    /// An actor with no core role may assign nothing — PHP returns an empty query builder
    /// rather than the whole ladder, so a roleless admin cannot promote itself.
    pub async fn assignable_roles(&self, actor_id: &str) -> laravel::Result<Vec<RoleRow>> {
        let Some(level) = self.lowest_role_level(actor_id).await? else {
            return Ok(Vec::new());
        };

        self.store.roles_above_level(GUARD, level).await
    }

    /// `isRoleAssignableBy($actor, $name)`.
    pub async fn is_role_assignable_by(&self, actor_id: &str, role_name: &str) -> laravel::Result<bool> {
        Ok(self
            .assignable_roles(actor_id)
            .await?
            .iter()
            .any(|role| role.name == role_name))
    }

    /// `canActorViewTarget($actor, $target)`: a peer level is visible, a higher authority is
    /// not, and an unranked actor sees nobody.
    pub async fn can_actor_view_target(&self, actor_id: &str, target_id: &str) -> laravel::Result<bool> {
        let (Some(actor), Some(target)) = (
            self.lowest_role_level(actor_id).await?,
            self.lowest_role_level(target_id).await?,
        ) else {
            return Ok(false);
        };

        Ok(target >= actor)
    }

    /// `allTargetRolesAboveActor($actor, $target)`: every core level of the target strictly
    /// below the actor, which is the edit/delete gate.
    pub async fn all_target_roles_above_actor(&self, actor_id: &str, target_id: &str) -> laravel::Result<bool> {
        let Some(actor) = self.lowest_role_level(actor_id).await? else {
            return Ok(false);
        };

        let levels = self.role_levels(target_id).await?;

        Ok(!levels.is_empty() && levels.iter().all(|level| *level > actor))
    }

    /// `$user->can($permission)` — the ability the `UserPolicy` methods check first.
    pub async fn can(&self, user_id: &str, permission: &str) -> laravel::Result<bool> {
        Ok(self
            .store
            .permissions_of(user_id)
            .await?
            .iter()
            .any(|held| held == permission))
    }

    /// `$user->syncRoles([...])`.
    pub async fn sync_roles(&self, user_id: &str, role_names: &[String]) -> laravel::Result<()> {
        self.store.sync_roles(user_id, role_names).await
    }
}

#[cfg(test)]
pub(crate) mod memory {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use super::*;

    /// A `roles`/`permissions`/pivot triple held in memory, so the ladder is provable without
    /// a database.
    #[derive(Default)]
    pub struct MemoryRbac {
        pub roles: Mutex<Vec<RoleRow>>,
        pub permissions: Mutex<BTreeMap<String, Vec<String>>>,
        pub pivots: Mutex<BTreeMap<String, Vec<String>>>,
    }

    impl MemoryRbac {
        pub fn with_role(&self, role: RoleRow) -> &Self {
            self.roles.lock().expect("roles").push(role);
            self
        }

        pub fn grant(&self, user_id: &str, role_name: &str) -> &Self {
            self.pivots
                .lock()
                .expect("pivots")
                .entry(user_id.to_owned())
                .or_default()
                .push(role_name.to_owned());
            self
        }

        pub fn allow(&self, user_id: &str, permission: &str) -> &Self {
            self.permissions
                .lock()
                .expect("permissions")
                .entry(user_id.to_owned())
                .or_default()
                .push(permission.to_owned());
            self
        }

        fn role_named(&self, name: &str) -> Option<RoleRow> {
            self.roles
                .lock()
                .expect("roles")
                .iter()
                .find(|role| role.name == name)
                .cloned()
        }
    }

    #[async_trait]
    impl RbacStore for MemoryRbac {
        async fn roles_of(&self, user_id: &str) -> laravel::Result<Vec<RoleRow>> {
            let names = self
                .pivots
                .lock()
                .expect("pivots")
                .get(user_id)
                .cloned()
                .unwrap_or_default();

            Ok(names.iter().filter_map(|name| self.role_named(name)).collect())
        }

        async fn permissions_of(&self, user_id: &str) -> laravel::Result<Vec<String>> {
            Ok(self
                .permissions
                .lock()
                .expect("permissions")
                .get(user_id)
                .cloned()
                .unwrap_or_default())
        }

        async fn roles_above_level(&self, guard_name: &str, level: i64) -> laravel::Result<Vec<RoleRow>> {
            let mut rows: Vec<RoleRow> = self
                .roles
                .lock()
                .expect("roles")
                .iter()
                .filter(|role| {
                    role.domain_kind == DomainKind::Core
                        && role.guard_name == guard_name
                        && role.level.is_some_and(|level_of| level_of > level)
                })
                .cloned()
                .collect();
            rows.sort_by_key(|role| role.level);

            Ok(rows)
        }

        async fn sync_roles(&self, user_id: &str, role_names: &[String]) -> laravel::Result<()> {
            self.pivots
                .lock()
                .expect("pivots")
                .insert(user_id.to_owned(), role_names.to_vec());

            Ok(())
        }

        async fn core_roles(&self, selection: RoleSelection<'_>) -> laravel::Result<Vec<RoleRow>> {
            let needle = selection.search.map(|search| search.to_lowercase());
            let mut rows: Vec<RoleRow> = self
                .roles
                .lock()
                .expect("roles")
                .iter()
                .filter(|role| role.domain_kind == DomainKind::Core && role.guard_name == GUARD)
                .filter(|role| {
                    needle
                        .as_deref()
                        .is_none_or(|needle| role.name.to_lowercase().contains(needle))
                })
                .filter(|role| {
                    selection
                        .ids
                        .is_none_or(|ids| ids.iter().any(|id| *id == role.id || *id == role.name))
                })
                .cloned()
                .collect();

            // `orderBy('level')` puts a role outside the ladder last in SQL only when the
            // driver sorts NULLs first; the ladder's own order is the contract, so sort on
            // a key that sends `None` to the end.
            rows.sort_by_key(|role| (role.level.is_none(), role.level.unwrap_or_default()));

            let offset = selection.offset as usize;
            let limit = selection.limit.map(|limit| limit as usize).unwrap_or(rows.len());

            Ok(rows.into_iter().skip(offset).take(limit).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::memory::MemoryRbac;
    use super::*;

    fn role(name: &str, level: Option<i64>) -> RoleRow {
        RoleRow {
            id: format!("id-{name}"),
            name: name.to_owned(),
            guard_name: GUARD.to_owned(),
            domain_kind: DomainKind::Core,
            level,
        }
    }

    fn seeded() -> MemoryRbac {
        let rbac = MemoryRbac::default();
        for (name, level) in [("Root", 1), ("Admin", 100), ("Management", 300), ("User", 400)] {
            rbac.with_role(role(name, Some(level)));
        }
        rbac.with_role(RoleRow {
            domain_kind: DomainKind::Product,
            level: Some(2),
            ..role("BetaTester", Some(2))
        });

        rbac
    }

    #[tokio::test]
    async fn the_lowest_core_level_is_the_actor_authority() {
        let rbac = seeded();
        rbac.grant("u-admin", "Admin");

        let service = RoleService::new(&rbac);
        assert_eq!(service.lowest_role_level("u-admin").await.expect("level"), Some(100));
        assert_eq!(service.lowest_role_level("u-nobody").await.expect("level"), None);
    }

    #[tokio::test]
    async fn assignable_roles_are_core_roles_below_the_actor() {
        let rbac = seeded();
        rbac.grant("u-admin", "Admin");

        let service = RoleService::new(&rbac);
        let names: Vec<String> = service
            .assignable_roles("u-admin")
            .await
            .expect("roles")
            .into_iter()
            .map(|role| role.name)
            .collect();

        assert_eq!(names, ["Management", "User"]);
        assert!(service.is_role_assignable_by("u-admin", "User").await.expect("check"));
        assert!(!service.is_role_assignable_by("u-admin", "Root").await.expect("check"));
        assert!(
            service.assignable_roles("u-nobody").await.expect("roles").is_empty(),
            "a roleless actor assigns nothing"
        );
    }

    #[tokio::test]
    async fn peering_is_visible_but_a_higher_authority_is_not() {
        let rbac = seeded();
        rbac.grant("u-admin", "Admin")
            .grant("u-admin-2", "Admin")
            .grant("u-root", "Root");

        let service = RoleService::new(&rbac);
        assert!(
            service
                .can_actor_view_target("u-admin", "u-admin-2")
                .await
                .expect("view")
        );
        assert!(!service.can_actor_view_target("u-admin", "u-root").await.expect("view"));
    }

    #[tokio::test]
    async fn editing_needs_every_target_role_below_the_actor() {
        let rbac = seeded();
        rbac.grant("u-admin", "Admin")
            .grant("u-admin-2", "Admin")
            .grant("u-user", "User");

        let service = RoleService::new(&rbac);
        assert!(
            !service
                .all_target_roles_above_actor("u-admin", "u-admin-2")
                .await
                .expect("check")
        );
        assert!(
            service
                .all_target_roles_above_actor("u-admin", "u-user")
                .await
                .expect("check")
        );
        assert!(
            !service
                .all_target_roles_above_actor("u-admin", "u-roleless")
                .await
                .expect("check"),
            "a target without roles is never editable"
        );
    }

    #[tokio::test]
    async fn a_permission_is_the_ability_string() {
        let rbac = seeded();
        rbac.allow("u-admin", "view user");

        let service = RoleService::new(&rbac);
        assert!(service.can("u-admin", "view user").await.expect("can"));
        assert!(!service.can("u-admin", "delete user").await.expect("can"));
    }
}
