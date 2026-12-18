//! The Identity hub, proven over an in-memory pair of stores and then over the real tables.
//!
//! One `MemoryIdentity` stands in for both the `users` table and the Spatie triple, exactly
//! as the database stores them: the service syncs a pivot and the same store answers the
//! roles the resource presents. The ladder tests (policy, service, lookups) therefore run
//! without a database, and `DatabaseRbac` gets its own test that proves the SQL the ladder
//! actually emits.

use std::collections::BTreeMap;
use std::sync::Mutex;

use async_trait::async_trait;
use core_platform::identity::{
    DatabaseRbac, DomainKind, LookupInput, LookupService, NoHooks, RbacStore, RoleRow, RoleSelection, RoleService,
    UserInput, UserManagementService, UserMutationHooks, UserPatch, UserPolicy, UserRow, UserStore,
};
use core_platform::settings::Incoming;
use laravel::db::{self, values};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::json;

/// A `users` row without the columns nothing presents, plus the soft-delete instant.
#[derive(Debug, Clone)]
struct MemoryUser {
    id: String,
    name: String,
    email: String,
    password_hash: String,
    created_at: Timestamp,
    deleted_at: Option<Timestamp>,
}

/// The `users` table and the Spatie triple behind one lock, so a service mutation is visible
/// to every later read the way it is in SQL.
#[derive(Default)]
struct MemoryIdentity {
    users: Mutex<Vec<MemoryUser>>,
    roles: Mutex<Vec<RoleRow>>,
    grants: Mutex<BTreeMap<String, Vec<String>>>,
    role_permissions: Mutex<BTreeMap<String, Vec<String>>>,
    pivots: Mutex<BTreeMap<String, Vec<String>>>,
}

impl MemoryIdentity {
    fn with_role(&self, name: &str, level: Option<i64>) -> &Self {
        self.roles.lock().expect("roles").push(RoleRow {
            id: format!("id-{name}"),
            name: name.to_owned(),
            guard_name: "api".to_owned(),
            domain_kind: DomainKind::Core,
            level,
        });

        self
    }

    fn with_product_role(&self, name: &str) -> &Self {
        self.roles.lock().expect("roles").push(RoleRow {
            id: format!("id-{name}"),
            name: name.to_owned(),
            guard_name: "web".to_owned(),
            domain_kind: DomainKind::Product,
            level: Some(1),
        });

        self
    }

    fn grant(&self, user_id: &str, role: &str) -> &Self {
        self.pivots
            .lock()
            .expect("pivots")
            .entry(user_id.to_owned())
            .or_default()
            .push(role.to_owned());

        self
    }

    fn allow(&self, user_id: &str, permission: &str) -> &Self {
        self.grants
            .lock()
            .expect("grants")
            .entry(user_id.to_owned())
            .or_default()
            .push(permission.to_owned());

        self
    }

    fn allow_role(&self, role: &str, permission: &str) -> &Self {
        self.role_permissions
            .lock()
            .expect("role permissions")
            .entry(role.to_owned())
            .or_default()
            .push(permission.to_owned());

        self
    }

    fn add_user(&self, id: &str, name: &str, email: &str) -> &Self {
        let instant: Timestamp = "2026-01-01T00:00:00Z".parse().expect("instant");
        self.users.lock().expect("users").push(MemoryUser {
            id: id.to_owned(),
            name: name.to_owned(),
            email: email.to_owned(),
            password_hash: "hash".to_owned(),
            created_at: instant,
            deleted_at: None,
        });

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

    fn roles_of_sync(&self, user_id: &str) -> Vec<RoleRow> {
        let names = self
            .pivots
            .lock()
            .expect("pivots")
            .get(user_id)
            .cloned()
            .unwrap_or_default();

        names.iter().filter_map(|name| self.role_named(name)).collect()
    }

    /// `MIN(level)` over the user's core roles, which is the visibility key.
    fn lowest_core_level(&self, user_id: &str) -> Option<i64> {
        self.roles_of_sync(user_id)
            .into_iter()
            .filter(|role| role.domain_kind == DomainKind::Core)
            .filter_map(|role| role.level)
            .min()
    }

    fn visible(&self, user_id: &str, actor_level: i64) -> bool {
        self.lowest_core_level(user_id)
            .is_some_and(|level| level >= actor_level)
    }

    fn row(&self, user: &MemoryUser) -> UserRow {
        UserRow {
            id: user.id.clone(),
            name: user.name.clone(),
            email: user.email.clone(),
            email_verified_at: None,
            created_at: Some(user.created_at),
            updated_at: Some(user.created_at),
            roles: self.roles_of_sync(&user.id),
        }
    }

    fn live(&self) -> Vec<MemoryUser> {
        self.users
            .lock()
            .expect("users")
            .iter()
            .filter(|user| user.deleted_at.is_none())
            .cloned()
            .collect()
    }

    fn by_name(&self, users: &mut [MemoryUser]) {
        users.sort_by(|left, right| left.name.cmp(&right.name));
    }

    fn missing() -> laravel::Error {
        core_platform::support::envelope::error_of(
            core_platform::localization::get("en", "api/users.not_found"),
            404,
            None,
        )
    }
}

#[async_trait]
impl RbacStore for MemoryIdentity {
    async fn roles_of(&self, user_id: &str) -> laravel::Result<Vec<RoleRow>> {
        Ok(self.roles_of_sync(user_id))
    }

    async fn permissions_of(&self, user_id: &str) -> laravel::Result<Vec<String>> {
        let mut names = self
            .grants
            .lock()
            .expect("grants")
            .get(user_id)
            .cloned()
            .unwrap_or_default();

        let roles = self.roles_of_sync(user_id);
        for role in roles {
            let granted = self
                .role_permissions
                .lock()
                .expect("role permissions")
                .get(&role.name)
                .cloned()
                .unwrap_or_default();
            for permission in granted {
                if !names.contains(&permission) {
                    names.push(permission);
                }
            }
        }

        Ok(names)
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
                    && role.level.is_some_and(|own| own > level)
            })
            .cloned()
            .collect();
        rows.sort_by_key(|role| role.level);

        Ok(rows)
    }

    async fn core_roles(&self, selection: RoleSelection<'_>) -> laravel::Result<Vec<RoleRow>> {
        let needle = selection.search.map(str::to_lowercase);
        let mut rows: Vec<RoleRow> = self
            .roles
            .lock()
            .expect("roles")
            .iter()
            .filter(|role| role.domain_kind == DomainKind::Core && role.guard_name == "api")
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
        rows.sort_by_key(|role| (role.level.is_none(), role.level.unwrap_or_default()));

        let offset = selection.offset as usize;
        let limit = selection.limit.map(|limit| limit as usize).unwrap_or(rows.len());

        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

    async fn sync_roles(&self, user_id: &str, role_names: &[String]) -> laravel::Result<()> {
        let mut pivots = self.pivots.lock().expect("pivots");
        if role_names.is_empty() {
            pivots.insert(user_id.to_owned(), Vec::new());
        } else {
            pivots.insert(user_id.to_owned(), role_names.to_vec());
        }

        Ok(())
    }
}

#[async_trait]
impl UserStore for MemoryIdentity {
    async fn find_by_id(&self, id: &str) -> laravel::Result<Option<UserRow>> {
        Ok(self.live().iter().find(|user| user.id == id).map(|user| self.row(user)))
    }

    async fn find_by_email(&self, email: &str) -> laravel::Result<Option<UserRow>> {
        Ok(self
            .live()
            .iter()
            .find(|user| user.email == email)
            .map(|user| self.row(user)))
    }

    async fn create(&self, name: &str, email: &str, password_hash: &str) -> laravel::Result<UserRow> {
        let id = laravel::str::uuid7().to_string();
        let instant: Timestamp = "2026-01-01T00:00:00Z".parse().expect("instant");

        self.users.lock().expect("users").push(MemoryUser {
            id: id.clone(),
            name: name.to_owned(),
            email: email.to_owned(),
            password_hash: password_hash.to_owned(),
            created_at: instant,
            deleted_at: None,
        });

        self.find_by_id_or_fail(&id).await
    }

    async fn update(&self, id: &str, patch: UserPatch<'_>) -> laravel::Result<UserRow> {
        {
            let mut users = self.users.lock().expect("users");
            let user = users.iter_mut().find(|user| user.id == id).ok_or_else(Self::missing)?;
            if let Some(name) = patch.name {
                user.name = name.to_owned();
            }
            if let Some(email) = patch.email {
                user.email = email.to_owned();
            }
            if let Some(password) = patch.password_hash {
                user.password_hash = password.to_owned();
            }
        }

        self.find_by_id_or_fail(id).await
    }

    async fn mark_email_verified(&self, id: &str) -> laravel::Result<UserRow> {
        self.find_by_id_or_fail(id).await
    }

    async fn list_visible_to_actor_level(&self, actor_level: i64) -> laravel::Result<Vec<UserRow>> {
        let mut users = self.live();
        users.retain(|user| self.visible(&user.id, actor_level));
        self.by_name(&mut users);

        Ok(users.iter().map(|user| self.row(user)).collect())
    }

    async fn paginate_visible_to_actor_level(
        &self,
        actor_level: i64,
        per_page: u64,
        page: u64,
    ) -> laravel::Result<core_platform::identity::UserPage> {
        let mut users = self.live();
        users.retain(|user| self.visible(&user.id, actor_level));
        let total = users.len() as u64;
        self.by_name(&mut users);

        let skip = ((page.max(1) - 1) * per_page) as usize;
        let users: Vec<UserRow> = users
            .iter()
            .skip(skip)
            .take(per_page as usize)
            .map(|user| self.row(user))
            .collect();

        Ok(core_platform::identity::UserPage {
            users,
            total,
            per_page,
            page,
        })
    }

    async fn find_by_id_or_fail_with_roles(&self, id: &str) -> laravel::Result<UserRow> {
        self.find_by_id_or_fail(id).await
    }

    async fn search_visible_to_actor_level(
        &self,
        actor_level: i64,
        needle: Option<&str>,
        limit: u64,
        offset: u64,
    ) -> laravel::Result<Vec<UserRow>> {
        let mut users = self.live();
        users.retain(|user| self.visible(&user.id, actor_level));
        if let Some(needle) = needle {
            let needle = needle.to_lowercase();
            users.retain(|user| {
                user.name.to_lowercase().contains(&needle) || user.email.to_lowercase().contains(&needle)
            });
        }
        self.by_name(&mut users);

        Ok(users
            .iter()
            .skip(offset as usize)
            .take(limit as usize)
            .map(|user| self.row(user))
            .collect())
    }

    async fn visible_by_ids(&self, actor_level: i64, ids: &[&str]) -> laravel::Result<Vec<UserRow>> {
        let mut users = self.live();
        users.retain(|user| id_matches(&user.id, ids) && self.visible(&user.id, actor_level));
        self.by_name(&mut users);

        Ok(users.iter().map(|user| self.row(user)).collect())
    }

    async fn soft_delete(&self, id: &str) -> laravel::Result<()> {
        let instant: Timestamp = "2026-01-01T00:00:00Z".parse().expect("instant");
        let mut users = self.users.lock().expect("users");
        let user = users.iter_mut().find(|user| user.id == id).ok_or_else(Self::missing)?;
        user.deleted_at = Some(instant);

        Ok(())
    }
}

fn id_matches(id: &str, ids: &[&str]) -> bool {
    ids.contains(&id)
}

fn seeded() -> MemoryIdentity {
    let identity = MemoryIdentity::default();
    identity
        .with_role("Root", Some(1))
        .with_role("Admin", Some(100))
        .with_role("Management", Some(300))
        .with_role("User", Some(400))
        .with_product_role("BetaTester");

    identity
        .add_user("u-root", "Root", "root@example.com")
        .add_user("u-admin", "Admin", "admin@example.com")
        .add_user("u-admin-2", "Admin Two", "admin2@example.com")
        .add_user("u-manager", "Manager", "manager@example.com")
        .add_user("u-user", "Ayu", "ayu@example.com")
        .add_user("u-nobody", "Nobody", "nobody@example.com")
        .grant("u-root", "Root")
        .grant("u-admin", "Admin")
        .grant("u-admin-2", "Admin")
        .grant("u-manager", "Management")
        .grant("u-user", "User")
        .allow_role("Admin", "view user")
        .allow_role("Admin", "create user")
        .allow_role("Admin", "edit user")
        .allow_role("Admin", "delete user")
        .allow("u-user", "view menu");

    identity
}

/// What the hooks recorded, in the order the service fired them.
#[derive(Default)]
struct RecordingHooks {
    calls: Mutex<Vec<String>>,
}

impl RecordingHooks {
    fn names(&self) -> Vec<String> {
        self.calls.lock().expect("calls").clone()
    }

    fn push(&self, call: String) {
        self.calls.lock().expect("calls").push(call);
    }
}

impl UserMutationHooks for &RecordingHooks {
    fn forget_navigation_tree(&self, user_id: &str) {
        self.push(format!("forget:{user_id}"));
    }

    fn log_role_assigned(&self, actor_id: &str, user_id: &str, role: &str, previous: Option<&str>) {
        self.push(format!("log:{actor_id}:{user_id}:{role}:{}", previous.unwrap_or("-")));
    }

    fn notify(&self, kind: &str, _payload: serde_json::Value) {
        self.push(format!("notify:{kind}"));
    }

    fn role_assigned(&self, user_id: &str) {
        self.push(format!("role:{user_id}"));
    }

    fn user_list_changed(&self, action: &str, user_id: &str) {
        self.push(format!("list:{action}:{user_id}"));
    }
}

// ---------------------------------------------------------------------------------------
// `UserPolicy`
// ---------------------------------------------------------------------------------------

#[laravel::test(app = create)]
async fn an_actor_always_sees_itself_and_peers_but_never_a_higher_authority(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);

    let self_row = identity.find_by_id_or_fail("u-admin").await?;
    let peer = identity.find_by_id_or_fail("u-admin-2").await?;
    let root = identity.find_by_id_or_fail("u-root").await?;

    assert!(UserPolicy::view(&roles, "u-admin", &self_row, "en").await?.allowed());
    assert!(UserPolicy::view(&roles, "u-admin", &peer, "en").await?.allowed());
    assert_eq!(
        UserPolicy::view(&roles, "u-admin", &root, "en")
            .await?
            .authorize()
            .unwrap_err()
            .to_string(),
        "You cannot access a user with a higher role level than yours."
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_reader_without_the_permission_is_refused_by_the_permission_first(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);

    let target = identity.find_by_id_or_fail("u-user").await?;

    assert_eq!(
        UserPolicy::view_any(&roles, "u-user", "en")
            .await?
            .authorize()
            .unwrap_err()
            .to_string(),
        "You are not authorized to view users."
    );
    assert!(UserPolicy::create(&roles, "u-user", "en").await?.authorize().is_err());
    assert_eq!(
        UserPolicy::update(&roles, "u-user", &target, "en")
            .await?
            .authorize()
            .unwrap_err()
            .to_string(),
        "You are not authorized to edit users."
    );
    assert_eq!(
        UserPolicy::delete(&roles, "u-user", &target, "en")
            .await?
            .authorize()
            .unwrap_err()
            .to_string(),
        "You are not authorized to delete users."
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn the_edit_and_delete_gate_needs_every_target_role_below_the_actor(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);

    let peer = identity.find_by_id_or_fail("u-admin-2").await?;
    let subordinate = identity.find_by_id_or_fail("u-user").await?;

    assert_eq!(
        UserPolicy::update(&roles, "u-admin", &peer, "en")
            .await?
            .authorize()
            .unwrap_err()
            .to_string(),
        "You cannot modify a user with the same or higher role level than yours."
    );
    assert!(
        UserPolicy::delete(&roles, "u-admin", &peer, "en")
            .await?
            .authorize()
            .is_err()
    );
    assert!(
        UserPolicy::update(&roles, "u-admin", &subordinate, "en")
            .await?
            .authorize()
            .is_ok()
    );
    assert!(
        UserPolicy::delete(&roles, "u-admin", &subordinate, "en")
            .await?
            .authorize()
            .is_ok()
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn assignable_roles_is_open_to_a_creator_or_editor_only(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);

    assert!(UserPolicy::assignable_roles(&roles, "u-admin", "en").await?.allowed());
    assert_eq!(
        UserPolicy::assignable_roles(&roles, "u-user", "en")
            .await?
            .authorize()
            .unwrap_err()
            .to_string(),
        "You are not authorized to view assignable roles."
    );

    let empty = MemoryIdentity::default();
    let denied = RoleService::new(&empty);
    assert_eq!(
        UserPolicy::create(&denied, "u-admin", "id")
            .await?
            .authorize()
            .unwrap_err()
            .to_string(),
        "Anda tidak berwenang membuat pengguna."
    );

    Ok(())
}

// ---------------------------------------------------------------------------------------
// `UserManagementService`
// ---------------------------------------------------------------------------------------

#[laravel::test(app = create)]
async fn a_create_assigns_the_role_and_pings_every_collaborator(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);
    let hooks = RecordingHooks::default();
    let service = UserManagementService::new(&identity, &roles).with_hooks(&hooks);

    let input = UserInput {
        name: Some("Sari"),
        email: Some("sari@example.com"),
        password: Some("secret-pass"),
        role: Some("User"),
    };
    let created = service.create("u-admin", &input, "en").await?;

    assert_eq!(created.name, "Sari");
    assert_eq!(
        created.roles.iter().map(|role| role.name.as_str()).collect::<Vec<_>>(),
        ["User"],
        "the presented row carries the role the pivot now names"
    );
    assert_eq!(
        hooks.names(),
        vec![
            format!("forget:{}", created.id),
            format!("role:{}", created.id),
            format!("list:created:{}", created.id),
            format!("log:u-admin:{}:User:-", created.id),
            "notify:user_created".to_owned(),
        ]
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_create_above_the_actor_is_the_403_the_request_would_have_sent(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);
    let service = UserManagementService::new(&identity, &roles);

    let input = UserInput {
        name: Some("Sari"),
        email: Some("sari@example.com"),
        password: Some("secret-pass"),
        role: Some("Root"),
    };
    let error = service.create("u-admin", &input, "en").await.unwrap_err();

    assert_eq!(
        error.to_string(),
        "The selected role cannot be assigned based on your hierarchy."
    );
    assert!(
        identity.find_by_email("sari@example.com").await?.is_none(),
        "nothing is written"
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn an_update_without_a_role_leaves_the_pivot_alone(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);
    let hooks = RecordingHooks::default();
    let service = UserManagementService::new(&identity, &roles).with_hooks(&hooks);

    let input = UserInput {
        name: Some("Ayu Lestari"),
        email: None,
        password: None,
        role: None,
    };
    let updated = service.update("u-admin", "u-user", &input, "en").await?;

    assert_eq!(updated.name, "Ayu Lestari");
    assert_eq!(
        updated.roles.iter().map(|role| role.name.as_str()).collect::<Vec<_>>(),
        ["User"],
        "a roleless update keeps the role the row already had"
    );
    assert_eq!(
        hooks.names(),
        vec![
            "list:updated:u-user",
            "list:updated:u-user",
            "notify:account_updated",
            "notify:user_updated"
        ]
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn an_update_that_changes_the_role_logs_the_previous_one(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);
    let hooks = RecordingHooks::default();
    let service = UserManagementService::new(&identity, &roles).with_hooks(&hooks);

    let input = UserInput {
        name: None,
        email: None,
        password: Some("another-pass"),
        role: Some("Management"),
    };
    service.update("u-admin", "u-user", &input, "en").await?;

    assert!(
        hooks.names().contains(&"log:u-admin:u-user:Management:User".to_owned()),
        "the audit row names what was replaced: {:?}",
        hooks.names()
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_delete_soft_deletes_and_names_the_row_that_left(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);
    let hooks = RecordingHooks::default();
    let service = UserManagementService::new(&identity, &roles).with_hooks(&hooks);

    service.delete("u-admin", "u-user").await?;

    assert!(
        identity.find_by_id("u-user").await?.is_none(),
        "the soft-deleted row is out of every read"
    );
    assert_eq!(hooks.names(), vec!["list:deleted:u-user", "notify:user_deleted"]);

    let missing = service.delete("u-admin", "u-gone").await.unwrap_err();
    assert_eq!(missing.to_string(), "User not found.");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_list_and_page_both_follow_the_actors_ladder(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);
    let service = UserManagementService::new(&identity, &roles);

    let names: Vec<String> = service
        .list("u-admin")
        .await?
        .into_iter()
        .map(|user| user.name)
        .collect();
    assert_eq!(
        names,
        ["Admin", "Admin Two", "Ayu", "Manager"],
        "Root stays out of Admin's list"
    );

    let page = service.paginate("u-admin", 2, 1).await?;
    assert_eq!(page.total, 4);
    assert_eq!(page.users.len(), 2);
    assert_eq!(page.per_page, 2);

    assert!(
        service.list("u-nobody").await?.is_empty(),
        "a roleless actor sees nobody"
    );
    assert_eq!(service.paginate("u-nobody", 10, 1).await?.total, 0);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_service_without_hooks_is_the_host_that_binds_none(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);
    let service = UserManagementService::new(&identity, &roles);

    let input = UserInput {
        name: Some("Sari"),
        email: Some("sari@example.com"),
        password: Some("secret-pass"),
        role: Some("User"),
    };
    service.create("u-admin", &input, "en").await?;

    let no_hooks = NoHooks;
    let _: &dyn UserMutationHooks = &no_hooks;

    Ok(())
}

// ---------------------------------------------------------------------------------------
// `LookupService`
// ---------------------------------------------------------------------------------------

#[laravel::test(app = create)]
async fn a_user_lookup_spells_the_select2_shape_over_the_same_ladder(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);
    let lookups = LookupService::new(&identity, &roles);

    let page = lookups
        .users(
            "u-admin",
            &LookupInput {
                search: Some("ayu"),
                page: 1,
                per_page: 10,
                ids: Vec::new(),
            },
        )
        .await?;

    assert_eq!(page.results.len(), 1);
    assert_eq!(page.results[0].text, "Ayu (ayu@example.com)");
    assert!(!page.more);

    let hidden = lookups
        .users(
            "u-admin",
            &LookupInput {
                search: None,
                page: 1,
                per_page: 10,
                ids: vec!["u-root".to_owned()],
            },
        )
        .await?;
    assert!(
        hidden.results.is_empty(),
        "an id rehydration never offers a row the list hides"
    );

    let rehydrated = lookups
        .users(
            "u-admin",
            &LookupInput {
                search: None,
                page: 1,
                per_page: 10,
                ids: vec!["u-user".to_owned()],
            },
        )
        .await?;
    assert_eq!(rehydrated.results.len(), 1);
    assert!(!rehydrated.more);

    assert!(
        lookups
            .users("u-nobody", &LookupInput::default())
            .await?
            .results
            .is_empty()
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_role_lookup_pages_by_level_and_rehydrates_by_id(_app: Application) -> laravel::Result<()> {
    let identity = seeded();
    let roles = RoleService::new(&identity);
    let lookups = LookupService::new(&identity, &roles);

    let page = lookups
        .roles(&LookupInput {
            search: None,
            page: 1,
            per_page: 2,
            ids: Vec::new(),
        })
        .await?;
    assert_eq!(
        page.results
            .iter()
            .map(|result| result.text.as_str())
            .collect::<Vec<_>>(),
        ["Root", "Admin"],
        "the ladder order is the page order"
    );
    assert!(page.more, "the third role is the `more` probe");

    let second = lookups
        .roles(&LookupInput {
            search: None,
            page: 2,
            per_page: 2,
            ids: Vec::new(),
        })
        .await?;
    assert_eq!(
        second
            .results
            .iter()
            .map(|result| result.text.as_str())
            .collect::<Vec<_>>(),
        ["Management", "User"]
    );
    assert!(!second.more);

    let by_id = lookups
        .roles(&LookupInput {
            search: None,
            page: 1,
            per_page: 10,
            ids: vec!["id-Admin".to_owned()],
        })
        .await?;
    assert_eq!(by_id.results.len(), 1);
    assert_eq!(by_id.results[0].text, "Admin");

    Ok(())
}

// ---------------------------------------------------------------------------------------
// `DatabaseRbac`
// ---------------------------------------------------------------------------------------

/// `#[laravel::test]` boots this crate's provider over an in-memory SQLite database, so the
/// ladder reads the real `roles`/`model_has_roles` SQL.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_providers(|providers| {
            providers.add(core_platform::PlatformServiceProvider);
        })
        .refresh_database()
        .create()
}

async fn seed_roles() -> laravel::Result<()> {
    for (id, name, level, kind) in [
        ("r-root", "Root", Some(1), "core"),
        ("r-admin", "Admin", Some(100), "core"),
        ("r-user", "User", Some(400), "core"),
        ("r-beta", "BetaTester", Some(2), "product"),
    ] {
        db::table("roles")
            .insert(values! {
                id: id,
                name: name,
                guard_name: "api",
                domain_kind: kind,
                level: level,
                created_at: laravel::now().timestamp(),
                updated_at: laravel::now().timestamp(),
            })
            .await?;
    }

    for (id, name) in [("p-view", "view user"), ("p-edit", "edit user")] {
        db::table("permissions")
            .insert(values! {
                id: id,
                name: name,
                guard_name: "api",
                domain_kind: "core",
                created_at: laravel::now().timestamp(),
                updated_at: laravel::now().timestamp(),
            })
            .await?;
    }

    db::table("role_has_permissions")
        .insert(values! { permission_id: "p-view", role_id: "r-admin" })
        .await?;

    Ok(())
}

#[laravel::test(app = create)]
async fn the_ladder_reads_the_real_tables(_app: Application) -> laravel::Result<()> {
    seed_roles().await?;

    let rbac = DatabaseRbac;
    let roles = RoleService::new(rbac);
    roles.sync_roles("u-admin", &["Admin".to_owned()]).await?;

    let levels = roles.role_levels("u-admin").await?;
    assert_eq!(levels, [100]);

    let assignable: Vec<String> = roles
        .assignable_roles("u-admin")
        .await?
        .into_iter()
        .map(|role| role.name)
        .collect();
    assert_eq!(
        assignable,
        ["User"],
        "the product role has a level but is no core ladder rung"
    );

    let core = rbac
        .core_roles(RoleSelection {
            search: None,
            ids: None,
            limit: Some(10),
            offset: 0,
        })
        .await?;
    assert_eq!(
        core.iter().map(|role| role.name.as_str()).collect::<Vec<_>>(),
        ["Root", "Admin", "User"]
    );

    let permissions = rbac.permissions_of("u-admin").await?;
    assert_eq!(permissions, ["view user"], "a role grant reaches the member");

    roles.sync_roles("u-admin", &["User".to_owned()]).await?;
    let after = roles.role_levels("u-admin").await?;
    assert_eq!(after, [400], "a re-assignment is `these roles and no others`");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_roleless_actor_assigns_nothing_in_sql_either(_app: Application) -> laravel::Result<()> {
    seed_roles().await?;

    let rbac = DatabaseRbac;
    let roles = RoleService::new(rbac);

    assert!(roles.assignable_roles("u-ghost").await?.is_empty());
    assert!(rbac.permissions_of("u-ghost").await?.is_empty());
    assert_eq!(roles.lowest_role_level("u-ghost").await?, None);

    Ok(())
}

#[allow(dead_code)]
fn the_lookup_text_is_php_shaped() {
    assert_eq!(
        json!({ "id": "u1", "text": "Ayu (ayu@example.com)" })["text"],
        "Ayu (ayu@example.com)"
    );
}

#[allow(dead_code)]
fn the_requests_are_importable(_input: &Incoming) {}
