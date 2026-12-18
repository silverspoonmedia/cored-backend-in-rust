//! `App\Domain\Identity\Database\Seeders\RoleSeeder`: the core RBAC ladder.
//!
//! Product domains own their own ladder (a product crate ships its own seeder) with
//! `domain_kind = product`. Spatie still requires unique `(name, guard_name)` across kinds, so a
//! product never reuses a core role name like `Admin`; the ladder itself is the five rows plus
//! the 29 abilities and the per-role grants, and re-running it converges rather than duplicating.
//!
//! `syncPermissions` is delete-then-insert: a role's grants are "these abilities and no others",
//! so a row left over from an earlier ladder is removed the next time the seeder runs.

use laravel::db::{self, col, values};

use super::kinds::DomainKind;
use super::role::GUARD;

/// `FixtureRole`: the fixtures' five roles, in ladder order.
pub const ROLES: [(&str, i64); 5] = [
    ("Root", 1),
    ("Admin", 100),
    ("Moderator", 200),
    ("Management", 300),
    ("User", 400),
];

/// `$permissions`: every core ability the policies check.
pub const PERMISSIONS: [&str; 29] = [
    "view user",
    "create user",
    "edit user",
    "delete user",
    "view menu",
    "manage menu",
    "restore menu",
    "view notification",
    "view activity log",
    "view error log",
    "view payment gateway",
    "manage payment gateway",
    "view inference catalog",
    "manage inference catalog",
    "view ai connections",
    "manage ai connections",
    "view invoice",
    "initiate payment",
    "view subscription",
    "manage subscription",
    "view service",
    "manage service",
    "purchase service",
    "view product activations",
    "manage product activations",
    "view domain access",
    "manage domain access",
    "view settings",
    "manage settings",
];

/// `$rolePermissions`: what each role may do, verbatim from the seeder.
pub const ROLE_PERMISSIONS: [(&str, &[&str]); 5] = [
    (
        "Root",
        &[
            "view user",
            "create user",
            "edit user",
            "delete user",
            "view menu",
            "manage menu",
            "restore menu",
            "view notification",
            "view activity log",
            "view error log",
            "view payment gateway",
            "manage payment gateway",
            "view inference catalog",
            "manage inference catalog",
            "view ai connections",
            "manage ai connections",
            "view invoice",
            "initiate payment",
            "view subscription",
            "manage subscription",
            "view service",
            "manage service",
            "purchase service",
            "view product activations",
            "manage product activations",
            "view domain access",
            "manage domain access",
            "view settings",
            "manage settings",
        ],
    ),
    (
        "Admin",
        &[
            "view user",
            "create user",
            "edit user",
            "delete user",
            "view menu",
            "manage menu",
            "restore menu",
            "view notification",
            "view activity log",
            "view error log",
            "view payment gateway",
            "manage payment gateway",
            "view inference catalog",
            "manage inference catalog",
            "view ai connections",
            "manage ai connections",
            "view invoice",
            "initiate payment",
            "view subscription",
            "manage subscription",
            "view service",
            "manage service",
            "purchase service",
            "view product activations",
            "manage product activations",
            "view domain access",
            "manage domain access",
            "view settings",
            "manage settings",
        ],
    ),
    (
        "Moderator",
        &[
            "view user",
            "create user",
            "edit user",
            "view menu",
            "manage menu",
            "restore menu",
            "view notification",
            "view payment gateway",
            "view inference catalog",
            "view ai connections",
            "view invoice",
            "initiate payment",
            "view subscription",
            "manage subscription",
            "view service",
            "purchase service",
            "view product activations",
        ],
    ),
    (
        "Management",
        &[
            "view user",
            "view menu",
            "view notification",
            "view payment gateway",
            "view inference catalog",
            "view ai connections",
            "view invoice",
            "view subscription",
            "view service",
            "view product activations",
        ],
    ),
    ("User", &["view notification", "view service", "purchase service"]),
];

/// `RoleSeeder::run()` over the host's database.
pub async fn seed() -> laravel::Result<()> {
    let now = crate::support::instant();
    let domain_kind = DomainKind::Core.as_str();

    for (name, level) in ROLES {
        let existing = db::table("roles")
            .filter(col("name").eq(name) & col("guard_name").eq(GUARD))
            .exists()
            .await?;

        if existing {
            db::table("roles")
                .filter(col("name").eq(name) & col("guard_name").eq(GUARD))
                .update(values! { level: level, domain_kind: domain_kind, updated_at: now })
                .await?;

            continue;
        }

        db::table("roles")
            .insert(values! {
                id: laravel::str::uuid7().to_string(),
                name: name,
                guard_name: GUARD,
                domain_kind: domain_kind,
                level: level,
                created_at: now,
                updated_at: now,
            })
            .await?;
    }

    for permission in PERMISSIONS {
        let existing = db::table("permissions")
            .filter(col("name").eq(permission) & col("guard_name").eq(GUARD))
            .exists()
            .await?;

        if existing {
            db::table("permissions")
                .filter(col("name").eq(permission) & col("guard_name").eq(GUARD))
                .update(values! { domain_kind: domain_kind, updated_at: now })
                .await?;

            continue;
        }

        db::table("permissions")
            .insert(values! {
                id: laravel::str::uuid7().to_string(),
                name: permission,
                guard_name: GUARD,
                domain_kind: domain_kind,
                created_at: now,
                updated_at: now,
            })
            .await?;
    }

    for (role_name, permission_names) in ROLE_PERMISSIONS {
        let Some(role_id) = db::table("roles")
            .filter(col("name").eq(role_name) & col("guard_name").eq(GUARD))
            .value::<String>("id")
            .await?
        else {
            continue;
        };

        // `syncPermissions`: the named abilities and no others.
        db::table("role_has_permissions")
            .filter(col("role_id").eq(role_id.as_str()))
            .delete()
            .await?;

        for permission_name in permission_names {
            let Some(permission_id) = db::table("permissions")
                .filter(col("name").eq(*permission_name) & col("guard_name").eq(GUARD))
                .value::<String>("id")
                .await?
            else {
                continue;
            };

            db::table("role_has_permissions")
                .insert(values! {
                    permission_id: permission_id.as_str(),
                    role_id: role_id.as_str(),
                })
                .await?;
        }
    }

    Ok(())
}
