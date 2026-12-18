//! `App\Domain\Identity\Services\User\UserManagementService`: every user mutation, in PHP's
//! order, with the two gates the request layer runs first.
//!
//! The service is the place where "who may do this" and "what happens on the wire" meet:
//! `assert_role_assignable` refuses a role above the actor before a row is written, the
//! realtime pings fire after the row exists, the navigation tree cache is dropped for the
//! affected user, and both notifications and the activity log are emitted through the ports
//! the host binds. A host without those ports simply has no bell and no audit row — PHP's
//! `app()->bound(...)` checks, kept as optional collaborators.
//!
//! `delete` captures the row's name and e-mail *before* the soft delete, because the
//! notification names the row that is gone.

use serde_json::Value;

use super::RoleService;
use super::repository::{UserPatch, UserStore};
use super::resources::UserRow;
use super::role::RbacStore;
use crate::localization;

/// The collaborators a mutation reaches, all optional so a host can bind only some.
pub trait UserMutationHooks: Send + Sync {
    /// `NavigationTreeFlusher::forgetPresentedTreeForUserId` when the package is bound.
    fn forget_navigation_tree(&self, _user_id: &str) {}

    /// `activity()->useLog('user')…->event('role_assigned')->log(...)`.
    fn log_role_assigned(&self, _actor_id: &str, _user_id: &str, _role: &str, _previous: Option<&str>) {}

    /// `NotificationDispatcher::emit($type, $data, $users, $roles, $route, $params)`.
    fn notify(&self, _kind: &str, _payload: Value) {}

    /// `RbacRealtime::changed` / `userListChanged`.
    fn role_assigned(&self, _user_id: &str) {}

    /// `RbacRealtime::userListChanged`.
    fn user_list_changed(&self, _action: &str, _user_id: &str) {}
}

/// A host with no collaborators bound: PHP's `app()->bound()` answering `false` everywhere.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHooks;

impl UserMutationHooks for NoHooks {}

/// `isset($data['role'])` → the role name, and the actor's ladder gate.
#[derive(Debug, Clone, Default)]
pub struct UserInput<'a> {
    pub name: Option<&'a str>,
    pub email: Option<&'a str>,
    /// The plaintext password; the service hashes it, as the model's `hashed` cast does.
    pub password: Option<&'a str>,
    pub role: Option<&'a str>,
}

/// `UserManagementService`.
pub struct UserManagementService<'a, S, R, H = NoHooks> {
    pub users: &'a S,
    pub roles: &'a RoleService<R>,
    pub hooks: H,
}

impl<'a, S, R> UserManagementService<'a, S, R, NoHooks>
where
    S: UserStore,
    R: RbacStore,
{
    pub fn new(users: &'a S, roles: &'a RoleService<R>) -> Self {
        Self {
            users,
            roles,
            hooks: NoHooks,
        }
    }
}

impl<'a, S, R, H> UserManagementService<'a, S, R, H>
where
    S: UserStore,
    R: RbacStore,
    H: UserMutationHooks,
{
    /// The hooks a mutation reaches.
    pub fn with_hooks<H2: UserMutationHooks>(self, hooks: H2) -> UserManagementService<'a, S, R, H2> {
        UserManagementService {
            users: self.users,
            roles: self.roles,
            hooks,
        }
    }

    /// `list($actor)`: the actor's own level decides the whole catalog.
    pub async fn list(&self, actor_id: &str) -> laravel::Result<Vec<UserRow>> {
        let Some(level) = self.roles.lowest_role_level(actor_id).await? else {
            return Ok(Vec::new());
        };

        self.users.list_visible_to_actor_level(level).await
    }

    /// `paginate($actor, $perPage, $page)`: an actor with no level gets an empty page.
    pub async fn paginate(
        &self,
        actor_id: &str,
        per_page: u64,
        page: u64,
    ) -> laravel::Result<super::repository::UserPage> {
        let Some(level) = self.roles.lowest_role_level(actor_id).await? else {
            return Ok(super::repository::UserPage {
                users: Vec::new(),
                total: 0,
                per_page,
                page,
            });
        };

        self.users.paginate_visible_to_actor_level(level, per_page, page).await
    }

    /// `get($id)`.
    pub async fn get(&self, id: &str) -> laravel::Result<UserRow> {
        self.users.find_by_id_or_fail_with_roles(id).await
    }

    /// `create($actor, $data)`.
    pub async fn create(&self, actor_id: &str, input: &UserInput<'_>, locale: &str) -> laravel::Result<UserRow> {
        let role = input.role.unwrap_or_default();
        self.assert_role_assignable(actor_id, role, locale).await?;

        let name = input.name.unwrap_or_default();
        let email = input.email.unwrap_or_default();
        let password = laravel::hash::make(input.password.unwrap_or_default())
            .await?
            .into_string();

        let user = self.users.create(name, email, &password).await?;
        self.roles.sync_roles(&user.id, &[role.to_owned()]).await?;

        self.hooks.forget_navigation_tree(&user.id);
        self.hooks.role_assigned(&user.id);
        self.hooks.user_list_changed("created", &user.id);
        self.hooks.log_role_assigned(actor_id, &user.id, role, None);
        self.hooks.notify(
            "user_created",
            serde_json::json!({
                "name": user.name,
                "email": user.email,
                "actor": actor_name(self.users, actor_id).await?,
                "role": role,
                "action_route": "users.edit",
                "action_params": { "user": user.id },
            }),
        );

        self.users.find_by_id_or_fail_with_roles(&user.id).await
    }

    /// `update($actor, $id, $data)`.
    pub async fn update(
        &self,
        actor_id: &str,
        id: &str,
        input: &UserInput<'_>,
        locale: &str,
    ) -> laravel::Result<UserRow> {
        if let Some(role) = input.role {
            self.assert_role_assignable(actor_id, role, locale).await?;
        }

        let password_hash = match input.password {
            Some(password) if !password.is_empty() => Some(laravel::hash::make(password).await?.into_string()),
            _ => None,
        };

        let patch = UserPatch {
            name: input.name,
            email: input.email,
            password_hash: password_hash.as_deref(),
        };
        let user = self.users.update(id, patch).await?;

        self.hooks.user_list_changed("updated", &user.id);

        if let Some(role) = input.role {
            let previous = first_role_name(self.users, &user.id).await?;
            self.roles.sync_roles(&user.id, &[role.to_owned()]).await?;
            self.hooks.forget_navigation_tree(&user.id);
            self.hooks.role_assigned(&user.id);

            if previous.as_deref() != Some(role) {
                self.hooks
                    .log_role_assigned(actor_id, &user.id, role, previous.as_deref());
            }
        }

        self.hooks.user_list_changed("updated", &user.id);

        if actor_id != user.id {
            let actor = actor_name(self.users, actor_id).await?;
            self.hooks.notify(
                "account_updated",
                serde_json::json!({
                    "name": user.name,
                    "actor": actor,
                    "subject_user_id": user.id,
                }),
            );
            self.hooks.notify(
                "user_updated",
                serde_json::json!({
                    "name": user.name,
                    "email": user.email,
                    "actor": actor,
                    "action_route": "users.edit",
                    "action_params": { "user": user.id },
                }),
            );
        }

        self.users.find_by_id_or_fail_with_roles(&user.id).await
    }

    /// `delete($actor, $id)`: the name and e-mail are captured before the soft delete.
    pub async fn delete(&self, actor_id: &str, id: &str) -> laravel::Result<()> {
        let user = self.users.find_by_id_or_fail(id).await?;
        let name = user.name;
        let email = user.email;

        self.users.soft_delete(id).await?;
        self.hooks.user_list_changed("deleted", id);

        let actor = actor_name(self.users, actor_id).await?;
        self.hooks.notify(
            "user_deleted",
            serde_json::json!({ "name": name, "email": email, "actor": actor }),
        );

        Ok(())
    }

    /// `assertRoleAssignable($actor, $roleName)`: `forms/users.role_not_assignable` at `403`.
    async fn assert_role_assignable(&self, actor_id: &str, role: &str, locale: &str) -> laravel::Result<()> {
        if self.roles.is_role_assignable_by(actor_id, role).await? {
            return Ok(());
        }

        Err(crate::support::envelope::error_of(
            localization::get(locale, "forms/users.role_not_assignable"),
            403,
            None,
        ))
    }
}

/// `$actor->name`, for a notification's payload.
async fn actor_name<S: UserStore>(users: &S, actor_id: &str) -> laravel::Result<String> {
    Ok(users
        .find_by_id(actor_id)
        .await?
        .map(|actor| actor.name)
        .unwrap_or_default())
}

/// `firstRoleName($user)`: `$user->roles()->value('name')`.
async fn first_role_name<S: UserStore>(users: &S, user_id: &str) -> laravel::Result<Option<String>> {
    Ok(users
        .find_by_id_or_fail_with_roles(user_id)
        .await?
        .roles
        .first()
        .map(|role| role.name.clone()))
}
