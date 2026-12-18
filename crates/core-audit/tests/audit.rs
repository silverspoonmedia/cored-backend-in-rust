//! The audit domains against a real SQLite database.
//!
//! These are the rules the two lists lean on and a unit test cannot prove: the trail's filters
//! (log name, event, a subject alias resolved to its morph), a causer that was deleted, the
//! error log's grouping fingerprint, the re-open on a repeat occurrence, the status update that
//! clears the resolver, and the two redaction nets the recorder applies. Nothing here repeats a
//! framework behaviour.

use laravel::config::broadcasting::Broadcasting;
use laravel::db::{self, values};
use laravel::foundation::Application;
use serde_json::json;

use core_audit::activity::{self, Activity};
use core_audit::error::{self, Filter};
use core_audit::error_support::{self, ErrorLogRecorder, STATUS_IGNORED, STATUS_OPEN, STATUS_RESOLVED};
use core_audit::repository::{self, ActivityFilters};
use core_audit::subject::SubjectAliases;
use core_audit::support;

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_providers(|providers| {
            providers.add(core_platform::PlatformServiceProvider);
            providers.add(core_audit::AuditServiceProvider);
        })
        .refresh_database()
        .create()
}

const USER_MORPH: &str = "App\\Models\\User";
const MENU_MORPH: &str = "App\\Domain\\Navigation\\Models\\Menu";

/// `users` is the host's table (`app/database/migrations`), so a crate test creates the same
/// shape Notification's tests do: the columns both services read.
async fn create_users_table() {
    db::query!("CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT, email TEXT UNIQUE, password TEXT, created_at TEXT, updated_at TEXT, deleted_at TEXT)")
        .statement()
        .await
        .expect("the users table");
}

async fn seed_user(id: &str, name: &str, email: &str) {
    let now = core_platform::support::instant();
    db::table("users")
        .insert(values! {
            id: id,
            name: name,
            email: email,
            password: "x",
            created_at: now,
            updated_at: now,
        })
        .await
        .expect("a user");
}

async fn seed_activity(log_name: &str, event: &str, subject: Option<(&str, &str)>, causer: Option<&str>) -> i64 {
    let row = vec![
        ("log_name", json!(log_name)),
        ("description", json!(event)),
        ("event", json!(event)),
        ("subject_type", subject.map_or(json!(null), |(kind, _)| json!(kind))),
        ("subject_id", subject.map_or(json!(null), |(_, id)| json!(id))),
        ("causer_type", causer.map_or(json!(null), |_| json!(USER_MORPH))),
        ("causer_id", causer.map_or(json!(null), |id| json!(id))),
        ("attribute_changes", json!({})),
        ("properties", json!({ "ip_address": "127.0.0.1" })),
    ];

    let written = activity::append(&row).await.expect("a trail row");
    assert_eq!(written.event.as_deref(), Some(event), "the row reads back what was written");

    written.id
}

fn emails(rows: &[Activity]) -> Vec<Option<String>> {
    rows.iter().map(|row| row.event.clone()).collect()
}

/// The real settings chain, cached the way a request sees it. The cache is process-wide, so a
/// test that swaps tables must start from an empty snapshot.
async fn store() -> core_platform::settings::CachedSettingsStore<core_platform::settings::DatabaseSettingsTable> {
    use core_platform::settings::SettingsStore;

    let store = core_platform::settings::CachedSettingsStore {
        table: core_platform::settings::DatabaseSettingsTable,
    };
    store.flush_cache().await.expect("an empty snapshot");

    store
}

#[laravel::test(app = create)]
async fn the_trail_filters_by_log_name_event_and_a_resolved_subject_alias(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    seed_user("u-1", "Ayu", "ayu@example.test").await;
    seed_user("u-2", "Budi", "budi@example.test").await;
    seed_activity("auth", "login", Some((USER_MORPH, "u-1")), Some("u-1")).await;
    seed_activity("auth", "logout", Some((USER_MORPH, "u-1")), Some("u-1")).await;
    seed_activity("menu", "created", Some((MENU_MORPH, "m-1")), Some("u-2")).await;

    let auth_only = repository::list(&ActivityFilters { log_name: Some("auth".to_owned()), ..Default::default() }, 50).await?;
    assert_eq!(emails(&auth_only), vec![Some("logout".to_owned()), Some("login".to_owned())]);

    let logins = repository::list(&ActivityFilters { event: Some("login".to_owned()), ..Default::default() }, 50).await?;
    assert_eq!(emails(&logins), vec![Some("login".to_owned())]);

    let user_four = repository::list(
        &ActivityFilters {
            subject: Some("user".to_owned()),
            subject_id: Some("u-1".to_owned()),
            ..Default::default()
        },
        50,
    )
    .await?;
    assert_eq!(user_four.len(), 2, "the alias resolves to App\\Models\\User");

    let menu = repository::list(
        &ActivityFilters {
            subject: Some("menu".to_owned()),
            subject_id: Some("m-1".to_owned()),
            ..Default::default()
        },
        50,
    )
    .await?;
    assert_eq!(menu.len(), 1);

    // An unknown alias narrows nothing, which is PHP's `if (! empty(...))` guard on both sides.
    let unknown = repository::list(
        &ActivityFilters {
            subject: Some("bogus".to_owned()),
            subject_id: Some("u-1".to_owned()),
            ..Default::default()
        },
        50,
    )
    .await?;
    assert_eq!(unknown.len(), 3);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_subject_history_reads_only_that_users_rows(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    seed_user("u-1", "Ayu", "ayu@example.test").await;
    seed_user("u-2", "Budi", "budi@example.test").await;
    seed_activity("auth", "login", Some((USER_MORPH, "u-1")), Some("u-1")).await;
    seed_activity("auth", "login", Some((USER_MORPH, "u-2")), Some("u-2")).await;

    let history = repository::list_for_subject("u-1", 50).await?;

    assert_eq!(history.len(), 1);
    assert_eq!(history[0].subject_id.as_deref(), Some("u-1"));

    Ok(())
}

#[laravel::test(app = create)]
async fn a_causer_that_was_deleted_prints_null(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    seed_activity("auth", "login", None, Some("u-gone")).await;

    let causer = activity::causer(Some(USER_MORPH), Some("u-gone")).await?;
    assert_eq!(causer, None);

    seed_user("u-1", "Ayu", "ayu@example.test").await;
    let present = activity::causer(Some(USER_MORPH), Some("u-1")).await?;
    assert_eq!(present, Some(json!({ "id": "u-1", "name": "Ayu", "email": "ayu@example.test" })));

    Ok(())
}

#[laravel::test(app = create)]
async fn an_unknown_activity_id_is_data_not_found(_app: Application) -> laravel::Result<()> {
    let error = activity::find_or_fail(999_999).await.expect_err("a miss");

    assert_eq!(format!("{error}"), "Data not found.");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_auth_recorder_attributes_both_morphs(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    seed_user("u-1", "Ayu", "ayu@example.test").await;

    support::login("u-1", Some("10.0.0.1"), Some("Mozilla"), "password").await?;

    let rows = repository::list(&ActivityFilters { log_name: Some("auth".to_owned()), ..Default::default() }, 50).await?;
    let row = rows.first().expect("one row");

    assert_eq!(row.event.as_deref(), Some("login"));
    assert_eq!(row.description, "login");
    assert_eq!(row.subject_type.as_deref(), Some(USER_MORPH));
    assert_eq!(row.causer_id.as_deref(), Some("u-1"));
    assert_eq!(row.properties["login_method"], json!("password"));

    Ok(())
}

#[laravel::test(app = create)]
async fn a_failed_login_keeps_the_email_and_no_causer(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    seed_user("u-1", "Ayu", "ayu@example.test").await;

    support::login_failed("ayu@example.test", Some("10.0.0.1"), None).await?;
    support::login_failed("nobody@example.test", None, None).await?;

    let rows = repository::list(&ActivityFilters { event: Some("login_failed".to_owned()), ..Default::default() }, 50).await?;

    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.causer_id.is_none()));
    assert_eq!(
        rows.iter().filter(|row| row.subject_id.is_some()).count(),
        1,
        "only the known e-mail becomes a subject"
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn the_crypto_recorder_drops_keys_outside_the_allow_list(_app: Application) -> laravel::Result<()> {
    support::field_decrypted(
        "bank_accounts",
        Some("b-1"),
        "iban",
        Some("admin_read"),
        None,
        Some(true),
        Some(2),
        None,
        &json!({ "plaintext": "ID00-1234", "resource_type": "overridden", "audit_reason": "x" }),
    )
    .await?;

    let rows = repository::list(&ActivityFilters { log_name: Some("crypto".to_owned()), ..Default::default() }, 50).await?;
    let properties = &rows[0].properties;

    assert_eq!(rows[0].event.as_deref(), Some("field_decrypted"));
    assert_eq!(properties["resource_type"], json!("bank_accounts"), "the positional value wins");
    assert_eq!(properties["cache_hit"], json!(true));
    assert_eq!(properties["envelope_version"], json!(2));
    assert_eq!(properties.get("plaintext"), None);
    assert_eq!(properties.get("audit_reason"), None);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_alias_table_is_what_the_request_rule_accepts() -> laravel::Result<()> {
    for alias in SubjectAliases::supported() {
        assert!(SubjectAliases::resolve(alias).is_some());
    }

    Ok(())
}

async fn record_log() -> laravel::Result<()> {
    let settings = store().await;
    let recorder = ErrorLogRecorder::new(&settings);
    recorder
        .record_log("error", "Order 42 failed", &json!({ "password": "hunter2", "order": 42 }), None, &json!({}))
        .await?;
    recorder
        .record_log("error", "Order 99 failed", &json!({ "order": 99 }), None, &json!({ "request_id": "r-1" }))
        .await?;
    recorder.record_log("debug", "noise", &json!({}), None, &json!({})).await?;

    Ok(())
}

#[laravel::test(app = create)]
async fn the_error_recorder_groups_repeats_by_fingerprint(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    record_log().await?;

    let rows = error::list(&Filter::default(), 50).await?;

    assert_eq!(rows.len(), 1, "the ids collapse into one group, and `debug` is not stored");
    assert_eq!(rows[0].occurrence_count, 2);
    assert_eq!(rows[0].status, STATUS_OPEN);

    let stored = rows[0].context.clone().unwrap_or_default();
    assert_eq!(stored["order"], json!(99), "the snapshot is the latest: {stored}");
    assert_eq!(stored["request_id"], json!("r-1"), "the latest merge keeps the request context");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_repeat_occurrence_reopens_a_resolved_group(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    seed_user("u-1", "Ayu", "ayu@example.test").await;
    record_log().await?;

    let rows = error::list(&Filter::default(), 50).await?;
    let resolved = error::update_status(&rows[0], STATUS_RESOLVED, Some("u-1")).await?;

    assert_eq!(resolved.status, STATUS_RESOLVED);
    assert!(resolved.resolved_at.is_some());
    assert_eq!(resolved.resolver.as_ref().map(|resolver| resolver.name.as_str()), Some("Ayu"));

    let settings = store().await;
    let recorder = ErrorLogRecorder::new(&settings);
    recorder.record_log("error", "Order 7 failed", &json!({}), None, &json!({})).await?;

    let reopened = error::find_or_fail(&resolved.id).await?;
    assert_eq!(reopened.status, STATUS_OPEN);
    assert!(reopened.resolved_at.is_none());
    assert!(reopened.resolved_by.is_none());
    assert_eq!(reopened.occurrence_count, 3);

    Ok(())
}

#[laravel::test(app = create)]
async fn ignoring_a_group_clears_the_resolver(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    seed_user("u-1", "Ayu", "ayu@example.test").await;
    record_log().await?;
    let rows = error::list(&Filter::default(), 50).await?;

    let resolved = error::update_status(&rows[0], STATUS_RESOLVED, Some("u-1")).await?;
    let ignored = error::update_status(&resolved, STATUS_IGNORED, Some("u-1")).await?;
    let still_ignored = error::update_status(&ignored, STATUS_IGNORED, None).await?;
    let reopened = error::update_status(&still_ignored, STATUS_OPEN, None).await?;

    assert_eq!(ignored.status, STATUS_IGNORED);
    assert!(still_ignored.resolved_at.is_some());
    assert!(reopened.resolved_at.is_none());
    assert!(reopened.resolved_by.is_none(), "open clears who resolved it");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_error_list_filters_by_status_level_and_a_search_term(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    record_log().await?;
    let settings = store().await;
    let recorder = ErrorLogRecorder::new(&settings);
    recorder
        .record_exception("RuntimeException", "Payment gateways exhausted", Some("/app/a.php"), Some(12), "trace", &json!({}))
        .await?;

    let exceptions = error::list(&Filter { r#type: Some("exception".to_owned()), ..Default::default() }, 50).await?;
    let logs = error::list(&Filter { r#type: Some("log".to_owned()), ..Default::default() }, 50).await?;
    let searched = error::list(&Filter { q: Some("gateways".to_owned()), ..Default::default() }, 50).await?;
    let by_level = error::list(&Filter { level: Some("error".to_owned()), ..Default::default() }, 50).await?;

    assert_eq!(exceptions.len(), 1);
    assert_eq!(exceptions[0].exception_class.as_deref(), Some("RuntimeException"));
    assert_eq!(exceptions[0].line, Some(12));
    assert_eq!(logs.len(), 1);
    assert_eq!(searched.len(), 1);
    assert_eq!(by_level.len(), 2);

    Ok(())
}

#[laravel::test(app = create)]
async fn cleaning_keeps_recent_groups(_app: Application) -> laravel::Result<()> {
    create_users_table().await;
    record_log().await?;

    let deleted = error::delete_older_than(1).await?;
    assert_eq!(deleted, 0, "a fresh group is inside the window");
    assert_eq!(error::list(&Filter::default(), 50).await?.len(), 1);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_domain_keeps_a_broadcast_disabled_by_default() -> laravel::Result<()> {
    // `isConfigured()` is false on a host without a driver, so the ping is a silence and the
    // recorder never fails for want of a channel.
    assert!(!core_platform::broadcasting::connection::is_configured(&Broadcasting::default()));

    let _ = error_support::normalize("x");

    Ok(())
}
