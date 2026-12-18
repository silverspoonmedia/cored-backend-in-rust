//! The `roles`/`permissions` tables behind [`RbacStore`], read the way Spatie's traits read
//! them.
//!
//! PHP resolves a permission from two places — a direct `model_has_permissions` grant and
//! `role_has_permissions` of every role the user holds — so `getAllPermissions()` is the union
//! of both. `sync_roles` is `delete` then `insert` on the pivot, because a re-assignment is
//! "these roles and no others".
//!
//! The pivot's `model_type` is PHP's morph map name (`App\Domain\Identity\Models\User`, one
//! backslash). [`morph_type`] binds it so every driver compares the stored bytes, on MySQL,
//! SQLite and PostgreSQL alike.

use async_trait::async_trait;
use laravel::db::{self, FromRow, col};

use super::kinds::DomainKind;
use super::repository::escape_like;
use super::role::{GUARD, RbacStore, RoleRow, RoleSelection, USER_MORPH};

/// The pivot's `model_type` as SQL binds it. PHP stores the morph map name with a single
/// backslash, so the bind carries exactly the constant’s bytes on every driver.
fn morph_type() -> laravel::db::Expr {
    laravel::db::IntoExpr::into_expr(USER_MORPH)
}

/// The three RBAC tables, read through the query builder.
#[derive(Debug, Clone, Copy, Default)]
pub struct DatabaseRbac;

#[derive(FromRow)]
struct RoleRecord {
    id: String,
    name: String,
    guard_name: String,
    domain_kind: String,
    level: Option<i64>,
}

impl RoleRecord {
    fn into_row(self) -> RoleRow {
        RoleRow {
            id: self.id,
            name: self.name,
            guard_name: self.guard_name,
            domain_kind: DomainKind::parse(&self.domain_kind),
            level: self.level,
        }
    }
}

const ROLE_COLUMNS: [&str; 5] = ["id", "name", "guard_name", "domain_kind", "level"];

#[async_trait]
impl RbacStore for DatabaseRbac {
    async fn roles_of(&self, user_id: &str) -> laravel::Result<Vec<RoleRow>> {
        let rows: Vec<RoleRecord> = db::table("model_has_roles")
            .join("roles", col("roles.id").eq(col("model_has_roles.role_id")))
            .filter(col("model_has_roles.model_type").eq(morph_type()) & col("model_has_roles.model_id").eq(user_id))
            .select(ROLE_COLUMNS.map(|column| format!("roles.{column}")))
            .order_by(col("roles.level").asc())
            .get()
            .await?;

        Ok(rows.into_iter().map(RoleRecord::into_row).collect())
    }

    async fn permissions_of(&self, user_id: &str) -> laravel::Result<Vec<String>> {
        let mut names: Vec<String> = db::table("model_has_permissions")
            .join(
                "permissions",
                col("permissions.id").eq(col("model_has_permissions.permission_id")),
            )
            .filter(
                col("model_has_permissions.model_id").eq(user_id)
                    & col("model_has_permissions.model_type").eq(morph_type()),
            )
            .pluck("permissions.name")
            .await?;

        let through_roles: Vec<String> = db::table("model_has_roles")
            .join(
                "role_has_permissions",
                col("role_has_permissions.role_id").eq(col("model_has_roles.role_id")),
            )
            .join(
                "permissions",
                col("permissions.id").eq(col("role_has_permissions.permission_id")),
            )
            .filter(col("model_has_roles.model_id").eq(user_id) & col("model_has_roles.model_type").eq(morph_type()))
            .pluck("permissions.name")
            .await?;

        for name in through_roles {
            if !names.contains(&name) {
                names.push(name);
            }
        }

        Ok(names)
    }

    async fn roles_above_level(&self, guard_name: &str, level: i64) -> laravel::Result<Vec<RoleRow>> {
        let rows: Vec<RoleRecord> = db::table("roles")
            .filter(
                col("domain_kind").eq(DomainKind::Core.as_str())
                    & col("guard_name").eq(guard_name)
                    & col("level").gt(level)
                    & col("level").is_not_null(),
            )
            .select(ROLE_COLUMNS)
            .order_by(col("level").asc())
            .get()
            .await?;

        Ok(rows.into_iter().map(RoleRecord::into_row).collect())
    }

    async fn core_roles(&self, selection: RoleSelection<'_>) -> laravel::Result<Vec<RoleRow>> {
        let mut query =
            db::table("roles").filter(col("domain_kind").eq(DomainKind::Core.as_str()) & col("guard_name").eq(GUARD));

        if let Some(search) = selection.search {
            query = query.filter(col("name").like(format!("%{}%", escape_like(search))));
        }
        if let Some(ids) = selection.ids {
            query = query.filter(col("id").is_in(ids));
        }

        if let Some(limit) = selection.limit {
            query = query.offset(selection.offset).limit(limit);
        }

        let rows: Vec<RoleRecord> = query.select(ROLE_COLUMNS).order_by(col("level").asc()).get().await?;

        Ok(rows.into_iter().map(RoleRecord::into_row).collect())
    }

    async fn sync_roles(&self, user_id: &str, role_names: &[String]) -> laravel::Result<()> {
        db::table("model_has_roles")
            .filter(col("model_id").eq(user_id) & col("model_type").eq(morph_type()))
            .delete()
            .await?;

        if role_names.is_empty() {
            return Ok(());
        }

        let ids: Vec<String> = db::table("roles")
            .filter(col("name").is_in(role_names) & col("guard_name").eq(GUARD))
            .pluck("id")
            .await?;

        for role_id in ids {
            db::table("model_has_roles")
                .insert(db::values! {
                    role_id: role_id.as_str(),
                    model_type: USER_MORPH,
                    model_id: user_id,
                })
                .await?;
        }

        Ok(())
    }
}
