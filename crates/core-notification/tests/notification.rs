//! The notification feed against a real SQLite database.
//!
//! These are the rules the controllers lean on and a unit test cannot prove: the audience a
//! type resolves to (stored setting, enum default, subject user), who may see a row (role
//! overlap OR explicit target), the read state that makes "unread" an absence, and the realtime
//! ping gated on delivery mode. Nothing here repeats a framework behaviour.

use laravel::config::broadcasting::Broadcasting;
use laravel::db::{self, col, values};
use laravel::foundation::Application;
use serde_json::json;

use core_notification::audience::NotificationAudienceService;
use core_notification::kind::NotificationType;
use core_notification::model::Viewer;
use core_notification::repository::{DatabaseTypeSettingStore, SNAPSHOT_CACHE_KEY};
use core_notification::service::NotificationService;

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_providers(|providers| {
            providers.add(core_platform::PlatformServiceProvider);
            providers.add(core_notification::NotificationServiceProvider);
        })
        .refresh_database()
        .create()
}

/// A service in the bell's default state: polling delivery, no websocket driver.
fn polling_service() -> NotificationService {
    NotificationService::new(Broadcasting::default(), Some("polling".to_owned()))
}

async fn create_users_table() {
    db::query!("CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT, email TEXT UNIQUE, password TEXT, created_at TEXT, updated_at TEXT, deleted_at TEXT)")
        .statement()
        .await
        .expect("the users table");

    for id in ["u-1", "u-9", "u-root", "u-other", "u-stranger"] {
        seed_user(id, &format!("{id}@example.test")).await;
    }
}

/// `roles` is migrated by `core-platform`; only this crate's own pivot is missing.
async fn create_pivot_table() {
    db::query!("CREATE TABLE IF NOT EXISTS model_has_roles (role_id TEXT, model_type TEXT, model_id TEXT, PRIMARY KEY (role_id, model_type, model_id))")
        .statement()
        .await
        .expect("the role pivot");
}

async fn seed_user(id: &str, email: &str) {
    db::table("users")
        .insert(values! {
            id: id,
            name: email,
            email: email,
            created_at: core_platform::support::instant(),
            updated_at: core_platform::support::instant(),
        })
        .await
        .expect("a user");
}

async fn seed_role(id: &str, name: &str, level: i64) {
    db::table("roles")
        .insert(values! {
            id: id,
            name: name,
            guard_name: core_platform::identity::GUARD,
            level: level,
            created_at: core_platform::support::instant(),
            updated_at: core_platform::support::instant(),
        })
        .await
        .expect("a role");
}

async fn assign_role(user_id: &str, role_id: &str) {
    db::table("model_has_roles")
        .insert(values! {
            role_id: role_id,
            model_type: "App\\Domain\\Identity\\Models\\User",
            model_id: user_id,
        })
        .await
        .expect("a role assignment");
}

#[laravel::test(app = create)]
async fn an_emit_without_a_setting_reaches_the_types_default_roles(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    seed_role("r-root", "Root", 1).await;
    seed_role("r-admin", "Admin", 2).await;
    seed_role("r-user", "User", 3).await;

    let notification = polling_service()
        .broadcast_to_roles(NotificationType::UserCreated, &json!({ "name": "Ayu" }), None, None, &json!([]))
        .await?;

    let role_ids: Vec<String> = db::table("activity_notification_roles")
        .select(["role_id"])
        .filter(col("notification_id").eq(notification.id.as_str()))
        .pluck("role_id")
        .await?;

    let mut role_ids = role_ids;
    role_ids.sort();
    assert_eq!(role_ids, vec!["r-admin", "r-root"], "the enum default is Root + Admin, not User");
    assert!(notification.action_params().is_array());

    Ok(())
}

#[laravel::test(app = create)]
async fn a_stored_setting_wins_over_the_enum_default(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    seed_role("r-root", "Root", 1).await;
    seed_role("r-manager", "Management", 2).await;

    let audiences = NotificationAudienceService::new();
    audiences
        .update("user_created", false, &["Management".to_owned()], &[], "en")
        .await?;

    let notification = polling_service()
        .emit(NotificationType::UserCreated, &json!({}), None, &[], None, &json!([]))
        .await?;

    let role_ids: Vec<String> = db::table("activity_notification_roles")
        .select(["role_id"])
        .filter(col("notification_id").eq(notification.id.as_str()))
        .pluck("role_id")
        .await?;

    assert_eq!(role_ids, vec!["r-manager"], "the saved audience replaced the defaults");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_personal_type_targets_only_the_listed_users(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    let notification = polling_service()
        .send_to_users(NotificationType::AccountUpdated, &["u-1".to_owned()], &json!({}), None, &json!([]))
        .await?;

    let roles: Vec<String> = db::table("activity_notification_roles")
        .select(["role_id"])
        .filter(col("notification_id").eq(notification.id.as_str()))
        .pluck("role_id")
        .await?;

    assert!(roles.is_empty(), "send_to_users passes an empty role list, never the defaults");
    assert_eq!(notification.target_users, vec!["u-1"]);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_subject_user_joins_the_audience_when_the_type_says_so(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    let audiences = NotificationAudienceService::new();
    audiences
        .update("service_subscription_grace", true, &[], &[], "en")
        .await?;

    let notification = polling_service()
        .broadcast_to_roles(
            NotificationType::ServiceSubscriptionGrace,
            &json!({ "subject_user_id": "u-9", "service": "Storage" }),
            None,
            None,
            &json!([]),
        )
        .await?;

    assert_eq!(notification.target_users, vec!["u-9"]);
    assert!(notification.roles.is_empty(), "a personal type stores no roles");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_viewer_sees_a_role_broadcast_and_a_personal_note_but_not_a_stranger(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    seed_role("r-root", "Root", 1).await;
    seed_role("r-user", "User", 3).await;
    assign_role("u-root", "r-root").await;
    assign_role("u-other", "r-user").await;

    let service = polling_service();
    service
        .broadcast_to_roles(NotificationType::UserCreated, &json!({}), None, None, &json!([]))
        .await?;
    service
        .send_to_users(NotificationType::AccountUpdated, &["u-other".to_owned()], &json!({}), None, &json!([]))
        .await?;

    let root = service.list_for_viewer(&Viewer::new("u-root"), 50).await?;
    let other = service.list_for_viewer(&Viewer::new("u-other"), 50).await?;
    let stranger = service.list_for_viewer(&Viewer::new("u-stranger"), 50).await?;

    assert_eq!(root.len(), 1, "the root sees the broadcast, not another user's personal note");
    assert_eq!(other.len(), 1, "a plain user sees only their own note");
    assert!(stranger.is_empty(), "someone with no role and no target sees nothing");

    Ok(())
}

#[laravel::test(app = create)]
async fn reading_a_row_clears_it_from_the_unread_count_once(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    let service = polling_service();
    let notification = service
        .send_to_users(NotificationType::AccountUpdated, &["u-1".to_owned()], &json!({}), None, &json!([]))
        .await?;
    let viewer = Viewer::new("u-1");

    assert_eq!(service.unread_count(&viewer).await?, 1);
    assert!(!service.list_for_viewer(&viewer, 50).await?[0].is_read);

    service.mark_as_read(&notification, &viewer).await?;
    service.mark_as_read(&notification, &viewer).await?;

    assert_eq!(service.unread_count(&viewer).await?, 0, "marking twice is idempotent");
    assert!(service.list_for_viewer(&viewer, 50).await?[0].is_read);

    Ok(())
}

#[laravel::test(app = create)]
async fn marking_everything_read_reports_only_the_rows_it_changed(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    let service = polling_service();
    let first = service
        .send_to_users(NotificationType::AccountUpdated, &["u-1".to_owned()], &json!({}), None, &json!([]))
        .await?;
    service
        .send_to_users(NotificationType::AccountUpdated, &["u-1".to_owned()], &json!({}), None, &json!([]))
        .await?;

    let viewer = Viewer::new("u-1");
    service.mark_as_read(&first, &viewer).await?;

    assert_eq!(service.mark_all_as_read(&viewer).await?, 1, "only the unread row is newly marked");
    assert_eq!(service.mark_all_as_read(&viewer).await?, 0, "a second pass changes nothing");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_row_outside_the_viewers_audience_is_not_visible(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    seed_role("r-root", "Root", 1).await;
    assign_role("u-root", "r-root").await;

    let service = polling_service();
    let foreign = service
        .send_to_users(NotificationType::AccountUpdated, &["u-1".to_owned()], &json!({}), None, &json!([]))
        .await?;
    let broadcast = service
        .broadcast_to_roles(NotificationType::UserCreated, &json!({}), None, None, &json!([]))
        .await?;

    let root = Viewer::new("u-root");
    assert!(!service.is_visible_to(&foreign, &root).await?);
    assert!(service.is_visible_to(&broadcast, &root).await?);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_audience_snapshot_is_flushed_when_a_setting_changes(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    seed_role("r-root", "Root", 1).await;
    seed_role("r-admin", "Admin", 2).await;

    let store = DatabaseTypeSettingStore;
    let before = store.snapshot().await?;
    assert!(before.is_empty(), "no setting row yet");

    NotificationAudienceService::new()
        .update("user_created", false, &["Admin".to_owned()], &[], "en")
        .await?;

    let after = store.snapshot().await?;
    assert_eq!(after["user_created"].roles, vec!["Admin"], "the cache was dropped, not stale");
    assert!(laravel::cache::get::<serde_json::Value>(SNAPSHOT_CACHE_KEY).await?.is_some());

    Ok(())
}

#[laravel::test(app = create)]
async fn an_unknown_type_is_absent_from_the_audience_surface(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    let audiences = NotificationAudienceService::new();

    assert!(audiences.present_type("nope", "en").await?.is_none());
    assert!(audiences.update("nope", true, &[], &[], "en").await?.is_none());
    assert_eq!(audiences.list_presented("en").await?.len(), NotificationType::ALL.len());

    Ok(())
}

#[laravel::test(app = create)]
async fn every_type_renders_a_localized_label_before_a_setting_exists(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    let rows = NotificationAudienceService::new().list_presented("en").await?;

    let created = &rows[0];
    assert_eq!(created["type"], "user_created");
    assert_eq!(created["roles"], json!(["Root", "Admin"]));
    assert_eq!(created["users"], json!([]));
    assert_eq!(created["notify_subject_user"], false);
    assert!(created["label"].as_str().is_some_and(|label| !label.is_empty()));

    Ok(())
}

#[laravel::test(app = create)]
async fn polling_delivery_publishes_without_a_websocket_driver(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    create_pivot_table().await;
    let service = polling_service();
    let notification = service
        .send_to_users(NotificationType::AccountUpdated, &["u-1".to_owned()], &json!({}), None, &json!([]))
        .await?;

    assert_eq!(notification.r#type, "account_updated");
    assert_eq!(notification.kind(), Some(NotificationType::AccountUpdated));

    Ok(())
}
