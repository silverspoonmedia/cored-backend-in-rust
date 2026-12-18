use serde::Serialize;
use serde_json::{Value, json};

use super::catalog;
use super::repository::{SettingsStore, Snapshot};

/// `App\Support\Settings\SettingsReader` — the runtime reader handlers call.
///
/// A read is: the cached DB snapshot, then the config literal, then the caller's default.
/// The port keeps the same order because the admin form shows the resolved value and the
/// source it came from, and a mismatch there is a visible one.
pub struct SettingsReader<'a, S: SettingsStore> {
    pub store: &'a S,
}

impl<'a, S: SettingsStore> SettingsReader<'a, S> {
    pub fn new(store: &'a S) -> Self {
        Self { store }
    }

    /// `get($key, $default)`: the stored value, else the config literal cast to the type.
    pub async fn get(&self, key: &str, default: Option<Value>) -> laravel::Result<Option<Value>> {
        let snapshot = self.store.snapshot().await?;

        if let Some(value) = snapshot.get(key) {
            return Ok(Some(value.clone()));
        }

        if let Some(definition) = catalog::get(key)
            && let Some(from_config) = catalog::config_default(&definition.config)
        {
            return Ok(Some(definition.kind.cast(&from_config)));
        }

        Ok(default)
    }

    /// `config($path, $default)`: a registered path resolves through the registry; an
    /// unregistered path answers its section default. A parent array path overlays every
    /// registered descendant leaf over the section's base array, so a mixed Tier A/B
    /// block stays coherent.
    pub async fn config(&self, path: &str, default: Option<Value>) -> laravel::Result<Option<Value>> {
        if let Some(registry_key) = catalog::config_path_index().get(path) {
            return self.get(registry_key, default).await;
        }

        let Some(from_config) = catalog::config_default(path) else {
            return Ok(default);
        };

        if !from_config.is_object() {
            return Ok(Some(from_config));
        }

        self.overlay_registered_descendants(path, from_config).await
    }

    async fn overlay_registered_descendants(&self, path: &str, base: Value) -> laravel::Result<Option<Value>> {
        let prefix = format!("{path}.");
        let mut result = base;

        for (registered_path, registry_key) in catalog::config_path_index() {
            if !registered_path.starts_with(&prefix) {
                continue;
            }

            let relative = &registered_path[prefix.len()..];
            let value = self.get(&registry_key, None).await?;

            set_path(&mut result, relative, value);
        }

        Ok(Some(result))
    }
}

/// Assign `value` at a dotted path, creating intermediate objects the way PHP does.
fn set_path(target: &mut Value, path: &str, value: Option<Value>) {
    let segments: Vec<&str> = path.split('.').collect();
    let mut cursor = target;

    for (index, segment) in segments.iter().enumerate() {
        if !cursor.is_object() {
            *cursor = json!({});
        }

        let Some(map) = cursor.as_object_mut() else {
            return;
        };

        if index == segments.len() - 1 {
            map.insert((*segment).to_owned(), value.unwrap_or(Value::Null));
            return;
        }

        cursor = map.entry((*segment).to_owned()).or_insert_with(|| json!({}));
    }
}

/// `App\Support\Settings\SettingsService` — the admin read and write, in PHP's shape.
pub struct SettingsService<'a, S: SettingsStore> {
    pub store: &'a S,
}

/// One setting as the admin form reads it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PresentedSetting {
    pub value: Value,
    /// `database` when a row exists, `config` when the value is the literal.
    pub source: &'static str,
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

impl<'a, S: SettingsStore> SettingsService<'a, S> {
    pub fn new(store: &'a S) -> Self {
        Self { store }
    }

    /// `presentGroup()`: every key in the group with its value and where it came from.
    pub async fn present_group(
        &self,
        group: &str,
    ) -> laravel::Result<std::collections::BTreeMap<String, PresentedSetting>> {
        self.present_group_ordered(group)
            .await
            .map(|rows| rows.into_iter().collect())
    }

    /// The same rows in PHP's array order, for a response body that has to keep it.
    pub async fn present_group_ordered(&self, group: &str) -> laravel::Result<Vec<(String, PresentedSetting)>> {
        let snapshot: Snapshot = self.store.snapshot().await?;
        let mut presented = Vec::new();

        for (key, definition) in catalog::for_group(group) {
            let in_db = snapshot.contains_key(&key);
            let value = match snapshot.get(&key) {
                Some(value) => value.clone(),
                None => catalog::config_default(&definition.config).unwrap_or(Value::Null),
            };

            presented.push((
                key,
                PresentedSetting {
                    value: definition.kind.cast(&value),
                    source: if in_db { "database" } else { "config" },
                    kind: definition.kind.as_str(),
                    options: definition.options.clone(),
                },
            ));
        }

        Ok(presented)
    }

    /// `groups()`.
    pub fn groups(&self) -> Vec<String> {
        catalog::groups()
    }

    /// `updateGroup()`: reject unknown keys, reject an empty payload, then upsert and present
    /// the fresh group.
    ///
    /// Both rejections are `ValidationException`s in PHP, so both answer `422` with an
    /// `errors` bag and the translated sentence under the field PHP names: the offending key
    /// for an unknown setting, `settings` for an empty payload. The offending key is the one
    /// the form keys the payload by — `platform_jwt_ttl` for a field the request sent
    /// underscored, `platform.jwt.ttl` for one it sent dotted — so the bag matches PHP's.
    #[allow(clippy::too_many_arguments)]
    pub async fn update_group(
        &self,
        group: &str,
        payload: &[(String, Value)],
        user_id: Option<&str>,
        locale: &str,
        field_name: impl Fn(&str) -> String,
        validate: impl FnOnce(Vec<(String, Vec<String>)>) -> laravel::Error,
    ) -> laravel::Result<Vec<(String, Value)>> {
        let allowed = catalog::for_group(group);
        let mut filtered = Vec::new();

        for (key, value) in payload {
            if !allowed.iter().any(|(allowed_key, _)| allowed_key == key) {
                let message = crate::localization::get_with(locale, "settings.unknown_key", &[(":key", key.clone())]);
                return Err(validate(vec![(field_name(key), vec![message])]));
            }

            filtered.push((key.clone(), value.clone()));
        }

        if filtered.is_empty() {
            let message = crate::localization::get(locale, "settings.empty_payload");
            return Err(validate(vec![("settings".to_owned(), vec![message])]));
        }

        self.store.upsert_many(&filtered, user_id).await?;

        Ok(filtered)
    }
}
