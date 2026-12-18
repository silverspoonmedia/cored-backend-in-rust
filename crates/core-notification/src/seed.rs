//! `App\Domain\Notification\Database\Seeders\NotificationTypeSettingSeeder`: the default
//! per-type audiences.
//!
//! A broadcast type reaches the roles named here; a personal type reaches only the person the
//! event is about, so a stray role pivot on it is cleared every run. `sync([])` on the personal
//! types is what makes that convergence, not a one-time insert.

use laravel::db::{self, col, values};

use core_platform::identity::GUARD;

/// The list-change signals every admin sees, so a table reloads on another operator's write.
const BROADCAST_TO_ADMINS: [&str; 3] = ["user_created", "user_updated", "user_deleted"];

/// A personal note: subject only, never a broadcast.
const PERSONAL: [&str; 3] = [
    "account_updated",
    "service_subscription_grace",
    "service_subscription_expired",
];

/// The one type that reaches management as well as the admins.
const INFERENCE_UNREGISTERED_MODEL: (&str, [&str; 3]) =
    ("inference_unregistered_model", ["Root", "Admin", "Management"]);

/// `NotificationTypeSettingSeeder::run()`.
pub async fn seed() -> laravel::Result<()> {
    let admin_roles = ["Root", "Admin"];

    for setting in BROADCAST_TO_ADMINS {
        let setting_id = first_or_create(setting, false).await?;
        sync_roles(&setting_id, &admin_roles).await?;
    }

    for setting in PERSONAL {
        let setting_id = first_or_create(setting, true).await?;
        sync_roles(&setting_id, &[]).await?;
    }

    let (setting, roles) = INFERENCE_UNREGISTERED_MODEL;
    let setting_id = first_or_create(setting, false).await?;
    sync_roles(&setting_id, &roles).await?;

    Ok(())
}

/// `NotificationTypeSetting::query()->firstOrCreate(['type' => …], …)`, returning the row id
/// either way so the caller can sync the pivots.
async fn first_or_create(setting: &str, notify_subject_user: bool) -> laravel::Result<String> {
    if let Some(id) = db::table("notification_type_settings")
        .filter(col("type").eq(setting))
        .value::<String>("id")
        .await?
    {
        return Ok(id);
    }

    let id = laravel::str::uuid7().to_string();
    let now = core_platform::support::instant();
    db::table("notification_type_settings")
        .insert(values! {
            id: id.as_str(),
            "type": setting,
            notify_subject_user: notify_subject_user,
            created_at: now,
            updated_at: now,
        })
        .await?;

    Ok(id)
}

/// `$setting->roles()->sync($roleIds)`: replace the setting's role audience.
async fn sync_roles(setting_id: &str, role_names: &[&str]) -> laravel::Result<()> {
    db::table("notification_type_setting_roles")
        .filter(col("setting_id").eq(setting_id))
        .delete()
        .await?;

    if role_names.is_empty() {
        return Ok(());
    }

    let role_ids: Vec<String> = db::table("roles")
        .filter(col("guard_name").eq(GUARD) & col("name").is_in(role_names))
        .pluck("id")
        .await?;

    for role_id in role_ids {
        db::table("notification_type_setting_roles")
            .insert(values! {
                setting_id: setting_id,
                role_id: role_id.as_str(),
            })
            .await?;
    }

    Ok(())
}
