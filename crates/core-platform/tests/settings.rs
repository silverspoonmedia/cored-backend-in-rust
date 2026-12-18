use std::collections::BTreeMap;
use std::sync::Mutex;

use core_platform::settings::{
    self, CachedSettingsStore, PresentedSetting, SettingsReader, SettingsService, SettingsTable, SystemSettingRow,
};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

/// An in-memory `system_settings` table, so the chain is proven without a database.
#[derive(Default)]
struct FakeTable {
    rows: Mutex<BTreeMap<String, SystemSettingRow>>,
    exists: Mutex<bool>,
}

impl FakeTable {
    fn present() -> Self {
        Self {
            rows: Mutex::new(BTreeMap::new()),
            exists: Mutex::new(true),
        }
    }

    fn missing() -> Self {
        Self {
            rows: Mutex::new(BTreeMap::new()),
            exists: Mutex::new(false),
        }
    }

    fn seed(&self, key: &str, group: &str, kind: &str, value: Value) {
        self.rows.lock().expect("rows").insert(
            key.to_owned(),
            SystemSettingRow {
                key: key.to_owned(),
                group: group.to_owned(),
                kind: kind.to_owned(),
                value,
                is_locked: false,
                updated_by: None,
            },
        );
    }
}

#[async_trait::async_trait]
impl SettingsTable for FakeTable {
    async fn rows(&self) -> laravel::Result<Vec<SystemSettingRow>> {
        Ok(self.rows.lock().expect("rows").values().cloned().collect())
    }

    async fn upsert(&self, row: SystemSettingRow) -> laravel::Result<()> {
        self.rows.lock().expect("rows").insert(row.key.clone(), row);

        Ok(())
    }

    async fn exists(&self) -> laravel::Result<bool> {
        Ok(*self.exists.lock().expect("exists"))
    }
}

/// `#[laravel::test]` boots the application from this crate; the chain under test is pure.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create()
}

/// PHP's update path answers `422` with one field's message; the test stands in for the
/// framework's validation error so the service can be exercised without a router.
fn no_validation(errors: Vec<(String, Vec<String>)>) -> laravel::Error {
    let bag: serde_json::Map<String, Value> = errors
        .into_iter()
        .map(|(field, messages)| (field, json!(messages)))
        .collect();

    laravel::abort_with(
        422,
        serde_json::to_string(&json!({ "message": "invalid", "errors": bag })).expect("json"),
    )
}

#[laravel::test(app = create)]
async fn the_snapshot_reads_the_row_then_the_config_literal(_app: Application) -> laravel::Result<()> {
    let table = FakeTable::present();
    // A row exists and disagrees with the literal; the row must win.
    table.seed("platform.notifications.polling_interval", "platform", "int", json!(120));
    let store = CachedSettingsStore { table };
    let reader = SettingsReader::new(&store);

    assert_eq!(
        reader.get("platform.notifications.polling_interval", None).await?,
        Some(json!(120)),
        "tier B outranks tier A"
    );
    assert_eq!(
        reader.get("platform.jwt.ttl", None).await?,
        Some(json!(240)),
        "no row falls back to the config literal, cast to the declared type"
    );
    assert_eq!(reader.get("platform.unknown.key", None).await?, None);
    assert_eq!(
        reader.get("platform.unknown.key", Some(json!("fallback"))).await?,
        Some(json!("fallback"))
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_missing_table_reads_as_an_empty_snapshot(_app: Application) -> laravel::Result<()> {
    let store = CachedSettingsStore {
        table: FakeTable::missing(),
    };
    let reader = SettingsReader::new(&store);

    assert_eq!(reader.get("platform.jwt.ttl", None).await?, Some(json!(240)));

    Ok(())
}

#[laravel::test(app = create)]
async fn the_config_path_resolves_through_the_registry(_app: Application) -> laravel::Result<()> {
    let table = FakeTable::present();
    table.seed("platform.mail.from_name", "platform", "string", json!("Cored"));
    let store = CachedSettingsStore { table };
    let reader = SettingsReader::new(&store);

    assert_eq!(reader.config("mail.from.name", None).await?, Some(json!("Cored")));
    assert_eq!(
        reader.config("mail.transport", None).await?,
        None,
        "an unregistered path has no literal"
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_write_updates_the_row_and_the_snapshot(_app: Application) -> laravel::Result<()> {
    let store = CachedSettingsStore {
        table: FakeTable::present(),
    };
    let service = SettingsService::new(&store);

    let before = service.present_group("platform").await?;
    assert_eq!(before["platform.jwt.ttl"].source, "config");
    assert_eq!(
        before["platform.notifications.delivery"].options,
        vec!["polling", "realtime"]
    );

    service
        .update_group(
            "platform",
            &[("platform.jwt.ttl".to_owned(), json!("600"))],
            Some("user-1"),
            "en",
            |field: &str| field.to_owned(),
            no_validation,
        )
        .await?;

    let after = service.present_group("platform").await?;
    assert_eq!(after["platform.jwt.ttl"].source, "database");
    assert_eq!(after["platform.jwt.ttl"].value, json!(600), "(int) \"600\"");
    assert_eq!(after["platform.jwt.ttl"].kind, "int");

    // The reader sees the fresh value without another rebuild: the cache was replaced.
    let reader = SettingsReader::new(&store);
    assert_eq!(reader.get("platform.jwt.ttl", None).await?, Some(json!(600)));

    Ok(())
}

#[laravel::test(app = create)]
async fn an_unknown_key_is_a_validation_failure_naming_the_key(_app: Application) -> laravel::Result<()> {
    let store = CachedSettingsStore {
        table: FakeTable::present(),
    };
    let service = SettingsService::new(&store);

    let error = service
        .update_group(
            "platform",
            &[("platform.jwt.typo".to_owned(), json!(1))],
            None,
            "en",
            |field: &str| field.to_owned(),
            no_validation,
        )
        .await
        .expect_err("an unknown key is refused");
    let text = error.to_string();
    assert!(text.contains("Unknown setting key: platform.jwt.typo."), "{text}");

    // The same refusal in Indonesian, the way L2 compares it per locale.
    let error = service
        .update_group(
            "platform",
            &[("platform.jwt.typo".to_owned(), json!(1))],
            None,
            "id",
            |field: &str| field.to_owned(),
            no_validation,
        )
        .await
        .expect_err("an unknown key is refused");
    assert!(
        error
            .to_string()
            .contains("Kunci pengaturan tidak dikenal: platform.jwt.typo.")
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn an_empty_payload_is_a_validation_failure(_app: Application) -> laravel::Result<()> {
    let store = CachedSettingsStore {
        table: FakeTable::present(),
    };
    let service = SettingsService::new(&store);

    let error = service
        .update_group(
            "platform",
            &[],
            None,
            "en",
            |field: &str| field.to_owned(),
            no_validation,
        )
        .await
        .expect_err("an empty payload is refused");
    assert!(error.to_string().contains("No settings were submitted."), "{error}");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_seeder_fills_unset_keys_and_keeps_operator_edits(_app: Application) -> laravel::Result<()> {
    let table = FakeTable::present();
    table.seed("platform.jwt.ttl", "platform", "int", json!(600));
    let store = CachedSettingsStore { table };

    let written = settings::seed_defaults(&store).await?;
    let total = settings::definitions().len();
    assert_eq!(written, total - 1, "every key but the one that already had a row");

    let reader = SettingsReader::new(&store);
    assert_eq!(
        reader.get("platform.jwt.ttl", None).await?,
        Some(json!(600)),
        "the edit survives"
    );
    assert_eq!(
        reader.get("platform.mail.from_address", None).await?,
        Some(json!("hello@example.com"))
    );

    // A second run writes nothing, which is PHP's `firstOrCreate` on every key.
    assert_eq!(settings::seed_defaults(&store).await?, 0);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_catalog_exposes_two_groups_and_forty_keys(_app: Application) -> laravel::Result<()> {
    let store = CachedSettingsStore {
        table: FakeTable::present(),
    };
    let service = SettingsService::new(&store);

    assert_eq!(service.groups(), vec!["platform".to_owned(), "identity".to_owned()]);
    assert_eq!(settings::for_group("platform").len(), 37);
    assert_eq!(settings::for_group("identity").len(), 1);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_form_field_with_underscores_aliases_back_to_the_dotted_key(_app: Application) -> laravel::Result<()> {
    let mut input = serde_json::Map::new();
    input.insert("platform_jwt_ttl".to_owned(), json!("600"));
    input.insert("platform_notifications_delivery".to_owned(), json!("realtime"));
    input.insert("platform_unrelated".to_owned(), json!("ignored"));

    assert_eq!(
        core_platform::settings::payload_for(
            "platform",
            &core_platform::settings::Incoming::Json(Value::Object(input))
        ),
        vec![
            core_platform::settings::PayloadField {
                key: "platform.jwt.ttl".to_owned(),
                field: "platform_jwt_ttl".to_owned(),
                value: json!("600"),
            },
            core_platform::settings::PayloadField {
                key: "platform.notifications.delivery".to_owned(),
                field: "platform_notifications_delivery".to_owned(),
                value: json!("realtime"),
            },
        ],
        "the alias maps back, and a field outside the group is not in the payload"
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_presented_row_keeps_php_field_order(_app: Application) -> laravel::Result<()> {
    let store = CachedSettingsStore {
        table: FakeTable::present(),
    };
    let service = SettingsService::new(&store);
    let presented = service.present_group("identity").await?;

    let row: &PresentedSetting = &presented["identity.discord.connections_snapshot_max_age_minutes"];
    assert_eq!(row.value, json!(60));
    assert_eq!(row.source, "config");
    assert!(row.options.is_empty(), "a row without options omits the key entirely");

    let encoded = serde_json::to_value(row)?;
    assert_eq!(
        encoded,
        json!({ "value": 60, "source": "config", "type": "int" }),
        "no `options` key when there are none — PHP adds it only when non-empty"
    );

    Ok(())
}
