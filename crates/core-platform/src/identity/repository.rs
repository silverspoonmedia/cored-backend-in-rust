//! `UserRepositoryInterface` and `UserRepository`: the `users` table, read the way the
//! visible-to-actor ladder needs it.
//!
//! Every list query is one statement, because PHP's own is: `whereIn('id', <subquery>)` joins
//! the pivot to `roles`, groups by the model id and keeps the groups whose `MIN(level)` is at
//! least the actor's — so a reader below Root never sees Root, and a roleless user is in no
//! group at all. A soft-deleted user is out of every query, which is what `SoftDeletes` means
//! on the model.

use async_trait::async_trait;
use laravel::db::{self, FromRow, col, values};
use laravel::time::Timestamp;

use super::kinds::DomainKind;
use super::resources::UserRow;
use super::role::{GUARD, RoleRow, USER_MORPH};

/// One page of visible users plus the total the paginator reports.
#[derive(Debug, Clone, PartialEq)]
pub struct UserPage {
    pub users: Vec<UserRow>,
    pub total: u64,
    pub per_page: u64,
    pub page: u64,
}

/// `UserRepositoryInterface`.
#[async_trait]
pub trait UserStore: Send + Sync {
    /// `findById`.
    async fn find_by_id(&self, id: &str) -> laravel::Result<Option<UserRow>>;

    /// `findByIdOrFail`: a missing row is the 404 the envelope renders.
    async fn find_by_id_or_fail(&self, id: &str) -> laravel::Result<UserRow> {
        self.find_by_id(id).await?.ok_or_else(not_found)
    }

    /// `findByEmail`.
    async fn find_by_email(&self, email: &str) -> laravel::Result<Option<UserRow>>;

    /// `create($data)`: the caller passes an already-hashed password.
    async fn create(&self, name: &str, email: &str, password_hash: &str) -> laravel::Result<UserRow>;

    /// `update($id, $data)`: only the attributes present in PHP's `Arr::only` plus a password.
    async fn update(&self, id: &str, patch: UserPatch<'_>) -> laravel::Result<UserRow>;

    /// `markEmailAsVerified($id)`.
    async fn mark_email_verified(&self, id: &str) -> laravel::Result<UserRow>;

    /// `listVisibleToActorLevel($actorLevel)`, ordered by name.
    async fn list_visible_to_actor_level(&self, actor_level: i64) -> laravel::Result<Vec<UserRow>>;

    /// `paginateVisibleToActorLevel($actorLevel, $perPage, $page)`, ordered by name.
    async fn paginate_visible_to_actor_level(
        &self,
        actor_level: i64,
        per_page: u64,
        page: u64,
    ) -> laravel::Result<UserPage>;

    /// `findByIdOrFailWithRoles($id)`.
    async fn find_by_id_or_fail_with_roles(&self, id: &str) -> laravel::Result<UserRow>;

    /// The select2 user lookup: visible rows whose name or e-mail contains `needle`, by name.
    async fn search_visible_to_actor_level(
        &self,
        actor_level: i64,
        needle: Option<&str>,
        limit: u64,
        offset: u64,
    ) -> laravel::Result<Vec<UserRow>>;

    /// The select2 `ids[]` rehydration: visible rows among the given ids, by name.
    async fn visible_by_ids(&self, actor_level: i64, ids: &[&str]) -> laravel::Result<Vec<UserRow>>;

    /// `softDelete($id)`.
    async fn soft_delete(&self, id: &str) -> laravel::Result<()>;
}

/// The mutable half of a user, as `UpdateUserRequest` validated it.
#[derive(Debug, Clone, Default)]
pub struct UserPatch<'a> {
    pub name: Option<&'a str>,
    pub email: Option<&'a str>,
    pub password_hash: Option<&'a str>,
}

/// `ModelNotFoundException` for `User`: `api/users.not_found`, answered `404` by the envelope.
fn not_found() -> laravel::Error {
    crate::support::envelope::error_of(
        crate::localization::get(crate::localization::FALLBACK, "api/users.not_found"),
        404,
        None,
    )
}

const USER_COLUMNS: [&str; 6] = ["id", "name", "email", "email_verified_at", "created_at", "updated_at"];

#[derive(FromRow)]
struct UserRecord {
    id: String,
    name: String,
    email: String,
    email_verified_at: Option<Timestamp>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl UserRecord {
    fn into_row(self) -> UserRow {
        UserRow {
            id: self.id,
            name: self.name,
            email: self.email,
            email_verified_at: self.email_verified_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
            roles: Vec::new(),
        }
    }
}

#[derive(FromRow)]
struct RoleRecord {
    name: String,
    guard_name: String,
    domain_kind: String,
    level: Option<i64>,
}

fn role_from(record: RoleRecord) -> RoleRow {
    RoleRow {
        id: String::new(),
        name: record.name,
        guard_name: record.guard_name,
        domain_kind: DomainKind::parse(&record.domain_kind),
        level: record.level,
    }
}

/// The `users` table.
#[derive(Debug, Clone, Copy, Default)]
pub struct DatabaseUserStore;

impl DatabaseUserStore {
    /// `visibleUserIdsSubquery($actorLevel)`.
    fn visible_ids(actor_level: i64) -> db::Builder {
        db::table("model_has_roles")
            .join("roles", col("roles.id").eq(col("model_has_roles.role_id")))
            .filter(
                col("model_has_roles.model_type").eq(USER_MORPH)
                    & col("roles.domain_kind").eq(DomainKind::Core.as_str())
                    & col("roles.level").is_not_null(),
            )
            .select(["model_has_roles.model_id"])
            .group_by(["model_has_roles.model_id"])
            .having(col("roles.level").min().ge(actor_level))
    }

    async fn roles_for(&self, user_id: &str) -> laravel::Result<Vec<RoleRow>> {
        let rows: Vec<RoleRecord> = db::table("model_has_roles")
            .join("roles", col("roles.id").eq(col("model_has_roles.role_id")))
            .filter(col("model_has_roles.model_type").eq(USER_MORPH) & col("model_has_roles.model_id").eq(user_id))
            .select(["roles.name", "roles.guard_name", "roles.domain_kind", "roles.level"])
            .order_by(col("roles.level").asc())
            .get()
            .await?;

        Ok(rows.into_iter().map(role_from).collect())
    }

    async fn users_in(&self, query: db::Builder) -> laravel::Result<Vec<UserRow>> {
        let rows: Vec<UserRecord> = query
            .filter(col("deleted_at").is_null())
            .select(USER_COLUMNS)
            .order_by(col("name").asc())
            .get()
            .await?;

        let mut users = Vec::with_capacity(rows.len());
        for row in rows {
            let mut user = row.into_row();
            user.roles = self.roles_for(&user.id).await?;
            users.push(user);
        }

        Ok(users)
    }
}

#[async_trait]
impl UserStore for DatabaseUserStore {
    async fn find_by_id(&self, id: &str) -> laravel::Result<Option<UserRow>> {
        let row: Option<UserRecord> = db::table("users")
            .filter(col("id").eq(id) & col("deleted_at").is_null())
            .select(USER_COLUMNS)
            .first()
            .await?;

        Ok(row.map(UserRecord::into_row))
    }

    async fn find_by_email(&self, email: &str) -> laravel::Result<Option<UserRow>> {
        let row: Option<UserRecord> = db::table("users")
            .filter(col("email").eq(email) & col("deleted_at").is_null())
            .select(USER_COLUMNS)
            .first()
            .await?;

        Ok(row.map(UserRecord::into_row))
    }

    async fn create(&self, name: &str, email: &str, password_hash: &str) -> laravel::Result<UserRow> {
        let now = laravel::now().timestamp();

        db::table("users")
            .insert(values! {
                id: laravel::str::uuid7().to_string(),
                name: name,
                email: email,
                password: password_hash,
                created_at: now,
                updated_at: now,
            })
            .await?;

        let row = self.find_by_email(email).await?;
        row.ok_or_else(not_found)
    }

    async fn update(&self, id: &str, patch: UserPatch<'_>) -> laravel::Result<UserRow> {
        let mut update = db::Values::new();
        if let Some(name) = patch.name {
            update = update.set("name", name);
        }
        if let Some(email) = patch.email {
            update = update.set("email", email);
        }
        if let Some(password) = patch.password_hash {
            update = update.set("password", password);
        }
        update = update.set("updated_at", laravel::now().timestamp());

        db::table("users")
            .filter(col("id").eq(id) & col("deleted_at").is_null())
            .update(update)
            .await?;

        self.find_by_id_or_fail(id).await
    }

    async fn mark_email_verified(&self, id: &str) -> laravel::Result<UserRow> {
        db::table("users")
            .filter(col("id").eq(id))
            .update(values! { email_verified_at: laravel::now().timestamp() })
            .await?;

        self.find_by_id_or_fail(id).await
    }

    async fn list_visible_to_actor_level(&self, actor_level: i64) -> laravel::Result<Vec<UserRow>> {
        let query = db::table("users").filter(col("id").is_in(Self::visible_ids(actor_level)));

        self.users_in(query).await
    }

    async fn paginate_visible_to_actor_level(
        &self,
        actor_level: i64,
        per_page: u64,
        page: u64,
    ) -> laravel::Result<UserPage> {
        let visible = Self::visible_ids(actor_level);
        let total = db::table("users")
            .filter(col("deleted_at").is_null() & col("id").is_in(Self::visible_ids(actor_level)))
            .count()
            .await?;

        let rows: Vec<UserRecord> = db::table("users")
            .filter(col("deleted_at").is_null() & col("id").is_in(visible))
            .select(USER_COLUMNS)
            .order_by(col("name").asc())
            .for_page(page, per_page)
            .get()
            .await?;

        let mut users = Vec::with_capacity(rows.len());
        for row in rows {
            let mut user = row.into_row();
            user.roles = self.roles_for(&user.id).await?;
            users.push(user);
        }

        Ok(UserPage {
            users,
            total,
            per_page,
            page,
        })
    }

    async fn find_by_id_or_fail_with_roles(&self, id: &str) -> laravel::Result<UserRow> {
        let user = self.find_by_id_or_fail(id).await?;
        let roles = self.roles_for(&user.id).await?;

        Ok(UserRow { roles, ..user })
    }

    async fn search_visible_to_actor_level(
        &self,
        actor_level: i64,
        needle: Option<&str>,
        limit: u64,
        offset: u64,
    ) -> laravel::Result<Vec<UserRow>> {
        let mut query =
            db::table("users").filter(col("deleted_at").is_null() & col("id").is_in(Self::visible_ids(actor_level)));

        if let Some(needle) = needle {
            let like = format!("%{}%", escape_like(needle));
            query = query.filter(col("name").like(like.clone()) | col("email").like(like));
        }

        let rows: Vec<UserRecord> = query
            .select(USER_COLUMNS)
            .order_by(col("name").asc())
            .offset(offset)
            .limit(limit)
            .get()
            .await?;

        let mut users = Vec::with_capacity(rows.len());
        for row in rows {
            let mut user = row.into_row();
            user.roles = self.roles_for(&user.id).await?;
            users.push(user);
        }

        Ok(users)
    }

    async fn visible_by_ids(&self, actor_level: i64, ids: &[&str]) -> laravel::Result<Vec<UserRow>> {
        let query = db::table("users").filter(
            col("deleted_at").is_null() & col("id").is_in(ids) & col("id").is_in(Self::visible_ids(actor_level)),
        );

        self.users_in(query).await
    }

    async fn soft_delete(&self, id: &str) -> laravel::Result<()> {
        db::table("users")
            .filter(col("id").eq(id) & col("deleted_at").is_null())
            .update(values! {
                deleted_at: laravel::now().timestamp(),
                updated_at: laravel::now().timestamp(),
            })
            .await?;

        Ok(())
    }
}

const _: &str = GUARD;

/// `addcslashes($search, '%_\\')`: a search for `50%` must not become a wildcard.
pub(super) fn escape_like(needle: &str) -> String {
    needle.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}
