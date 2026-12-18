use std::collections::BTreeMap;
use std::sync::RwLock;

use serde_json::Value;

use super::SettingType;

/// `App\Support\Settings\SettingCatalog`: every setting the admin UI may read or write.
///
/// A definition names the group the form shows it under, its type, and the config path it
/// falls back to. The kernel owns the defaults below; a product crate registers the
/// definitions it owns through [`register`], so the kernel never names a product.
///
/// Contributors are closures resolved once, the way PHP stores class strings and resolves
/// them per instance: the catalog holds no product state, so a long-lived worker cannot pin
/// a contributor's view of the world.
#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    pub group: String,
    pub kind: SettingType,
    /// The config path the value falls back to when no row exists — `jwt.ttl`, not `JWT_TTL`.
    pub config: String,
    /// Allowed strings for a `string` setting (`Rule::in`); empty means any string.
    pub options: Vec<String>,
}

impl Definition {
    fn new(group: &str, kind: SettingType, config: &str) -> Self {
        Self {
            group: group.to_owned(),
            kind,
            config: config.to_owned(),
            options: Vec::new(),
        }
    }

    fn in_list(group: &str, config: &str, options: &[&str]) -> Self {
        Self {
            group: group.to_owned(),
            kind: SettingType::String,
            config: config.to_owned(),
            options: options.iter().map(|option| (*option).to_owned()).collect(),
        }
    }
}

/// A contributor: a function that yields the definitions a product owns.
pub type Contributor = fn() -> Vec<(String, Definition)>;

static CONTRIBUTORS: RwLock<Vec<Contributor>> = RwLock::new(Vec::new());

/// `register()`: add a contributor. Registering the same function twice is a no-op.
pub fn register(contributor: Contributor) {
    let Ok(mut contributors) = CONTRIBUTORS.write() else {
        return;
    };

    if contributors
        .iter()
        .any(|existing| *existing as usize == contributor as usize)
    {
        return;
    }

    contributors.push(contributor);
}

/// `definitions()`: kernel defaults, then every contributor, later keys winning.
pub fn definitions() -> BTreeMap<String, Definition> {
    let mut definitions = BTreeMap::new();

    for (key, definition) in ordered() {
        definitions.insert(key, definition);
    }

    definitions
}

/// `SettingRegistry::definitions()` read back in PHP's array order.
///
/// PHP's array keeps insertion order, so `groups()` answers `platform` before `identity`
/// and a group's keys read in the order the catalog declares them. A `BTreeMap` sorts
/// instead, so the registry keeps its own insertion-ordered list beside the map.
fn ordered() -> Vec<(String, Definition)> {
    let mut order = kernel_defaults();
    let mut seen: BTreeMap<String, Definition> = order.iter().cloned().collect();

    let contributors = CONTRIBUTORS
        .read()
        .map(|contributors| contributors.clone())
        .unwrap_or_default();
    for contributor in contributors {
        for (key, definition) in contributor() {
            if !seen.contains_key(&key) {
                order.push((key.clone(), definition.clone()));
            }
            seen.insert(key, definition);
        }
    }

    order
        .into_iter()
        .map(|(key, _)| {
            let definition = seen
                .get(&key)
                .cloned()
                .unwrap_or_else(|| unreachable!("key was inserted"));
            (key, definition)
        })
        .collect()
}

/// `groups()`: each group once, in first-definition order.
pub fn groups() -> Vec<String> {
    let mut groups: Vec<String> = Vec::new();

    for (_, definition) in ordered() {
        if !groups.contains(&definition.group) {
            groups.push(definition.group);
        }
    }

    groups
}

/// `forGroup()`: the definitions one group owns, in registry order.
pub fn for_group(group: &str) -> Vec<(String, Definition)> {
    ordered()
        .into_iter()
        .filter(|(_, definition)| definition.group == group)
        .collect()
}

/// `get()`: one key's definition.
pub fn get(key: &str) -> Option<Definition> {
    definitions().get(key).cloned()
}

/// `configPathIndex()`: config path → registry key, first definition winning.
pub fn config_path_index() -> BTreeMap<String, String> {
    let mut index = BTreeMap::new();

    for (registry_key, definition) in definitions() {
        index.entry(definition.config).or_insert(registry_key);
    }

    index
}

/// `readConfig()`: the registry key a config path maps to, then the section's default.
///
/// The Rust port has no dynamic `config($path)`; every path in [`definitions`] has a
/// `(section, field)` pair here instead, which `crate::config::SettingsConfig::value_of`
/// resolves against the typed sections. A path outside the index answers `None`.
pub fn config_default(path: &str) -> Option<Value> {
    index_of(vec![
        // Platform — JWT
        ("jwt.ttl", json_int(240)),
        ("jwt.refresh_ttl", json_int(20160)),
        ("jwt.remember_ttl", json_int(20160)),
        ("jwt.refresh_skew", json_int(5)),
        ("jwt.blacklist_grace_period", json_int(30)),
        // Platform — auth / 2FA
        ("auth.default_role", json_str("User")),
        ("auth.verification.expire", json_int(60)),
        ("auth.two_factor.window", json_int(1)),
        ("auth.two_factor.issuer", json_str("Monolith")),
        // Platform — hCaptcha
        ("hcaptcha.enabled", Value::Bool(false)),
        // Platform — notifications
        ("notifications.delivery", json_str("polling")),
        ("notifications.polling_interval", json_int(60)),
        // Platform — error log
        ("errorlog.enabled", Value::Bool(true)),
        ("errorlog.clean_after_days", json_int(90)),
        ("errorlog.max_message_length", json_int(2000)),
        ("errorlog.max_trace_length", json_int(65536)),
        ("errorlog.max_context_json_length", json_int(32768)),
        // Platform — activity log
        ("activitylog.enabled", Value::Bool(true)),
        ("activitylog.buffer.enabled", Value::Bool(false)),
        // Platform — localization
        ("localization.cookie_name", json_str("locale")),
        ("localization.cookie_minutes", json_int(525600)),
        // Identity — Discord OAuth
        ("services.discord.connections_snapshot_max_age_minutes", json_int(60)),
        // Platform — mail identity
        ("mail.from.address", json_str("hello@example.com")),
        ("mail.from.name", json_str("Laravel")),
        // Platform — payment checkout
        ("payment.channel_fee_bearer", json_str("buyer")),
        ("payment.reporting_timezone", json_str("Asia/Jakarta")),
        ("payment.checkout.prefer_channel_checkout", Value::Bool(true)),
        ("payment.default_buyer_phone", json_str("081000000000")),
        // Platform — service
        ("service.grace_days", json_int(7)),
        ("service.settlement_currency", json_str("IDR")),
        ("service.purchase.max_quantity", json_int(99)),
        // Platform — inference fallbacks
        ("inference.default_provider_slug", json_str("openwebui-9router")),
        ("inference.default_rates.input_per_million_usd", json_int(5)),
        ("inference.default_rates.output_per_million_usd", json_int(20)),
        ("inference.unknown_model_rates.input_per_million_usd", json_int(15)),
        ("inference.unknown_model_rates.output_per_million_usd", json_int(60)),
        // Platform — Frankfurter FX
        ("services.frankfurter.cache_ttl", json_int(3600)),
        ("services.frankfurter.timeout", json_int(10)),
    ])
    .into_iter()
    .find(|(candidate, _)| candidate == path)
    .map(|(_, value)| value)
}

fn index_of(entries: Vec<(&'static str, Value)>) -> Vec<(String, Value)> {
    entries
        .into_iter()
        .map(|(path, value)| (path.to_owned(), value))
        .collect()
}

fn json_int(value: i64) -> Value {
    Value::from(value)
}

fn json_str(value: &str) -> Value {
    Value::String(value.to_owned())
}

/// The definitions the kernel owns, copied in registry order from
/// `SettingCatalog::kernelDefaults()`.
fn kernel_defaults() -> Vec<(String, Definition)> {
    let mut definitions = Vec::new();
    let mut push = |key: &str, definition: Definition| {
        definitions.push((key.to_owned(), definition));
    };

    // Platform — JWT
    push(
        "platform.jwt.ttl",
        Definition::new("platform", SettingType::Int, "jwt.ttl"),
    );
    push(
        "platform.jwt.refresh_ttl",
        Definition::new("platform", SettingType::Int, "jwt.refresh_ttl"),
    );
    push(
        "platform.jwt.remember_ttl",
        Definition::new("platform", SettingType::Int, "jwt.remember_ttl"),
    );
    push(
        "platform.jwt.refresh_skew",
        Definition::new("platform", SettingType::Int, "jwt.refresh_skew"),
    );
    push(
        "platform.jwt.blacklist_grace_period",
        Definition::new("platform", SettingType::Int, "jwt.blacklist_grace_period"),
    );

    // Platform — auth / 2FA
    push(
        "platform.auth.default_role",
        Definition::new("platform", SettingType::String, "auth.default_role"),
    );
    push(
        "platform.auth.verification_expire",
        Definition::new("platform", SettingType::Int, "auth.verification.expire"),
    );
    push(
        "platform.two_factor.window",
        Definition::new("platform", SettingType::Int, "auth.two_factor.window"),
    );
    push(
        "platform.two_factor.issuer",
        Definition::new("platform", SettingType::String, "auth.two_factor.issuer"),
    );

    // Platform — hCaptcha
    push(
        "platform.hcaptcha.enabled",
        Definition::new("platform", SettingType::Bool, "hcaptcha.enabled"),
    );

    // Platform — notifications
    push(
        "platform.notifications.delivery",
        Definition::in_list("platform", "notifications.delivery", &["polling", "realtime"]),
    );
    push(
        "platform.notifications.polling_interval",
        Definition::new("platform", SettingType::Int, "notifications.polling_interval"),
    );

    // Platform — error log
    push(
        "platform.errorlog.enabled",
        Definition::new("platform", SettingType::Bool, "errorlog.enabled"),
    );
    push(
        "platform.errorlog.clean_after_days",
        Definition::new("platform", SettingType::Int, "errorlog.clean_after_days"),
    );
    push(
        "platform.errorlog.max_message_length",
        Definition::new("platform", SettingType::Int, "errorlog.max_message_length"),
    );
    push(
        "platform.errorlog.max_trace_length",
        Definition::new("platform", SettingType::Int, "errorlog.max_trace_length"),
    );
    push(
        "platform.errorlog.max_context_json_length",
        Definition::new("platform", SettingType::Int, "errorlog.max_context_json_length"),
    );

    // Platform — activity log
    push(
        "platform.activitylog.enabled",
        Definition::new("platform", SettingType::Bool, "activitylog.enabled"),
    );
    push(
        "platform.activitylog.buffer_enabled",
        Definition::new("platform", SettingType::Bool, "activitylog.buffer.enabled"),
    );

    // Platform — localization
    push(
        "platform.localization.locale_cookie",
        Definition::new("platform", SettingType::String, "localization.cookie_name"),
    );

    // Identity — Discord OAuth
    push(
        "identity.discord.connections_snapshot_max_age_minutes",
        Definition::new(
            "identity",
            SettingType::Int,
            "services.discord.connections_snapshot_max_age_minutes",
        ),
    );

    push(
        "platform.localization.locale_cookie_minutes",
        Definition::new("platform", SettingType::Int, "localization.cookie_minutes"),
    );

    // Platform — mail identity (transport secrets stay env)
    push(
        "platform.mail.from_address",
        Definition::new("platform", SettingType::String, "mail.from.address"),
    );
    push(
        "platform.mail.from_name",
        Definition::new("platform", SettingType::String, "mail.from.name"),
    );

    // Platform — payment checkout
    push(
        "platform.payment.channel_fee_bearer",
        Definition::in_list("platform", "payment.channel_fee_bearer", &["buyer", "merchant"]),
    );
    push(
        "platform.payment.reporting_timezone",
        Definition::new("platform", SettingType::String, "payment.reporting_timezone"),
    );
    push(
        "platform.payment.prefer_channel_checkout",
        Definition::new(
            "platform",
            SettingType::Bool,
            "payment.checkout.prefer_channel_checkout",
        ),
    );
    push(
        "platform.payment.default_buyer_phone",
        Definition::new("platform", SettingType::String, "payment.default_buyer_phone"),
    );

    // Platform — service
    push(
        "platform.service.grace_days",
        Definition::new("platform", SettingType::Int, "service.grace_days"),
    );
    push(
        "platform.service.settlement_currency",
        Definition::new("platform", SettingType::String, "service.settlement_currency"),
    );
    push(
        "platform.service.purchase_max_quantity",
        Definition::new("platform", SettingType::Int, "service.purchase.max_quantity"),
    );

    // Platform — inference fallbacks
    push(
        "platform.inference.default_provider_slug",
        Definition::new("platform", SettingType::String, "inference.default_provider_slug"),
    );
    push(
        "platform.inference.default_input_per_million_usd",
        Definition::new(
            "platform",
            SettingType::Float,
            "inference.default_rates.input_per_million_usd",
        ),
    );
    push(
        "platform.inference.default_output_per_million_usd",
        Definition::new(
            "platform",
            SettingType::Float,
            "inference.default_rates.output_per_million_usd",
        ),
    );
    push(
        "platform.inference.unknown_input_per_million_usd",
        Definition::new(
            "platform",
            SettingType::Float,
            "inference.unknown_model_rates.input_per_million_usd",
        ),
    );
    push(
        "platform.inference.unknown_output_per_million_usd",
        Definition::new(
            "platform",
            SettingType::Float,
            "inference.unknown_model_rates.output_per_million_usd",
        ),
    );

    // Platform — Frankfurter FX
    push(
        "platform.frankfurter.cache_ttl",
        Definition::new("platform", SettingType::Int, "services.frankfurter.cache_ttl"),
    );
    push(
        "platform.frankfurter.timeout",
        Definition::new("platform", SettingType::Int, "services.frankfurter.timeout"),
    );

    definitions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_owns_the_same_thirty_eight_keys_as_php() {
        let definitions = kernel_defaults();
        assert_eq!(definitions.len(), 38);
        assert_eq!(groups().len(), 2, "platform and identity");
        assert_eq!(groups()[0], "platform", "platform is declared first");
        assert!(definitions.iter().any(|(key, _)| key == "platform.jwt.ttl"));
        assert!(
            definitions
                .iter()
                .any(|(key, _)| key == "identity.discord.connections_snapshot_max_age_minutes")
        );
    }

    #[test]
    fn every_definition_has_a_config_default() {
        for (key, definition) in definitions() {
            assert!(
                config_default(&definition.config).is_some(),
                "{key} falls back to `{}`, which has no default",
                definition.config
            );
        }
    }

    #[test]
    fn defaults_match_the_oracles_config_literals() {
        assert_eq!(config_default("jwt.ttl"), Some(Value::from(240)));
        assert_eq!(config_default("payment.channel_fee_bearer"), Some(Value::from("buyer")));
        assert_eq!(
            config_default("payment.checkout.prefer_channel_checkout"),
            Some(Value::Bool(true))
        );
        assert_eq!(config_default("localization.cookie_minutes"), Some(Value::from(525600)));
        assert_eq!(
            config_default("inference.default_rates.input_per_million_usd"),
            Some(Value::from(5))
        );
    }

    #[test]
    fn the_config_index_names_the_first_key_for_a_path() {
        let index = config_path_index();
        assert_eq!(index.get("jwt.ttl").map(String::as_str), Some("platform.jwt.ttl"));
        assert_eq!(
            index
                .get("inference.default_rates.input_per_million_usd")
                .map(String::as_str),
            Some("platform.inference.default_input_per_million_usd")
        );
    }
}
