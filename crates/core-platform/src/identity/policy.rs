//! `App\Domain\Identity\Policies\UserPolicy`: the five abilities user management answers.
//!
//! Every ability asks a permission first and a hierarchy question second, in PHP's own order:
//! a reader without `view user` is refused by the permission, not by the ladder, and the
//! sentence names which of the two refused. Returning [`Access`] instead of `bool` is what
//! carries that sentence to the wire.

use laravel::auth::Access;

use super::RoleService;
use super::UserRow;
use super::kinds::DomainKind;

/// `App\Domain\Identity\Policies\UserPolicy`.
pub struct UserPolicy;

impl UserPolicy {
    /// `viewAny($actor)`.
    pub async fn view_any<S>(service: &RoleService<S>, actor_id: &str, locale: &str) -> laravel::Result<Access>
    where
        S: super::RbacStore,
    {
        permission(service, actor_id, "view user", locale, "view").await
    }

    /// `view($actor, $target)`: an actor always sees itself; a reader sees peers and
    /// subordinates, never a higher authority.
    pub async fn view<S>(
        service: &RoleService<S>,
        actor_id: &str,
        target: &UserRow,
        locale: &str,
    ) -> laravel::Result<Access>
    where
        S: super::RbacStore,
    {
        if actor_id == target.id {
            return Ok(Access::allow());
        }

        let permission = permission(service, actor_id, "view user", locale, "view").await?;
        if !permission.allowed() {
            return Ok(permission);
        }

        if service.can_actor_view_target(actor_id, &target.id).await? {
            return Ok(Access::allow());
        }

        Ok(Access::deny(localize(locale, "api/users.policy.hierarchy_view")))
    }

    /// `create($actor)`.
    pub async fn create<S>(service: &RoleService<S>, actor_id: &str, locale: &str) -> laravel::Result<Access>
    where
        S: super::RbacStore,
    {
        permission(service, actor_id, "create user", locale, "create").await
    }

    /// `update($actor, $target)`: `edit user` plus every target role strictly below.
    pub async fn update<S>(
        service: &RoleService<S>,
        actor_id: &str,
        target: &UserRow,
        locale: &str,
    ) -> laravel::Result<Access>
    where
        S: super::RbacStore,
    {
        let permission = permission(service, actor_id, "edit user", locale, "edit").await?;
        if !permission.allowed() {
            return Ok(permission);
        }

        if service.all_target_roles_above_actor(actor_id, &target.id).await? {
            return Ok(Access::allow());
        }

        Ok(Access::deny(localize(locale, "api/users.policy.hierarchy_modify")))
    }

    /// `delete($actor, $target)`: the same gate as `update`.
    pub async fn delete<S>(
        service: &RoleService<S>,
        actor_id: &str,
        target: &UserRow,
        locale: &str,
    ) -> laravel::Result<Access>
    where
        S: super::RbacStore,
    {
        let permission = permission(service, actor_id, "delete user", locale, "delete").await?;
        if !permission.allowed() {
            return Ok(permission);
        }

        if service.all_target_roles_above_actor(actor_id, &target.id).await? {
            return Ok(Access::allow());
        }

        Ok(Access::deny(localize(locale, "api/users.policy.hierarchy_modify")))
    }

    /// `assignableRoles($actor)`: a creator or editor may read the list they hand out.
    pub async fn assignable_roles<S>(service: &RoleService<S>, actor_id: &str, locale: &str) -> laravel::Result<Access>
    where
        S: super::RbacStore,
    {
        if service.can(actor_id, "create user").await? || service.can(actor_id, "edit user").await? {
            return Ok(Access::allow());
        }

        Ok(Access::deny(localize(locale, "api/users.policy.assignable_roles")))
    }

    /// The stub `admin/ping` gate: `permission:view user`.
    pub async fn view_user<S>(service: &RoleService<S>, actor_id: &str, locale: &str) -> laravel::Result<Access>
    where
        S: super::RbacStore,
    {
        permission(service, actor_id, "view user", locale, "view").await
    }

    /// The settings gate: `view settings` / `manage settings`.
    pub async fn settings<S>(service: &RoleService<S>, actor_id: &str, ability: &str) -> laravel::Result<Access>
    where
        S: super::RbacStore,
    {
        if service.can(actor_id, ability).await? {
            return Ok(Access::allow());
        }

        Ok(Access::deny(localize("en", "api/common.unauthorized")))
    }

    /// The domain-access gate: `view domain access` / `manage domain access`.
    pub async fn domain_access<S>(service: &RoleService<S>, actor_id: &str, ability: &str) -> laravel::Result<Access>
    where
        S: super::RbacStore,
    {
        if service.can(actor_id, ability).await? {
            return Ok(Access::allow());
        }

        Ok(Access::deny(localize("en", "api/common.unauthorized")))
    }
}

/// `checkPermission($actor, $permission)`: the ability, then the sentence naming it.
async fn permission<S>(
    service: &RoleService<S>,
    actor_id: &str,
    ability: &str,
    locale: &str,
    key: &str,
) -> laravel::Result<Access>
where
    S: super::RbacStore,
{
    if service.can(actor_id, ability).await? {
        return Ok(Access::allow());
    }

    Ok(Access::deny(localize(locale, &format!("api/users.policy.{key}"))))
}

fn localize(locale: &str, key: &str) -> String {
    crate::localization::get(locale, key)
}

#[allow(dead_code)]
const _: DomainKind = DomainKind::Core;
