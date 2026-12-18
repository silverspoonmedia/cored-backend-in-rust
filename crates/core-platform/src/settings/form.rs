use serde_json::Value;

use super::SettingType;
use super::catalog;
use super::kind::{Incoming, is_boolean, is_integer, is_numeric};

/// `UpdateSettingsGroupRequest`'s rules and payload, split out so they hold no HTTP state.
///
/// The form field for a dotted key is the key with dots as underscores — `platform_jwt_ttl`
/// for `platform.jwt.ttl` — because a dotted name is not a legal form field. A payload may
/// name either spelling; `prepareForValidation()` aliases the dotted one, and the payload
/// below reads the underscored field PHP reads, so a field the request sent under neither
/// spelling is absent and validation skips it rather than writing a null.
///
/// The rules are evaluated here rather than through the host's validator: PHP names its fields
/// by the dotted key and every message beside them is PHP's own (`The platform jwt ttl field
/// must be an integer.`), so the port builds the same error bag from the same rules.
#[derive(Debug, Clone, PartialEq)]
pub struct PayloadField {
    /// The registry key, e.g. `platform.jwt.ttl`.
    pub key: String,
    /// The form field, e.g. `platform_jwt_ttl`.
    pub field: String,
    pub value: Value,
}

/// `prepareForValidation()`: alias every dotted key the request sent to its underscored
/// field, unless the request sent that field itself.
pub fn alias(input: &mut Incoming, group: &str) {
    let mut aliased = Vec::new();

    for (key, _) in catalog::for_group(group) {
        let field = key.replace('.', "_");

        if input.has(&field) {
            continue;
        }

        if let Some(value) = input.get(&key) {
            aliased.push((field, value));
        }
    }

    for (field, value) in aliased {
        input.merge(&field, value);
    }
}

/// The second half of `prepareForValidation()`: an array setting sent as `a, b ,c` splits,
/// trims and drops the blanks, so an empty segment never becomes an empty member.
pub fn normalize_arrays(input: &mut Incoming, group: &str) {
    for (key, definition) in catalog::for_group(group) {
        if definition.kind != SettingType::Array {
            continue;
        }

        let field = key.replace('.', "_");
        let Some(Value::String(text)) = input.get(&field) else {
            continue;
        };

        let members: Vec<Value> = text
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(|part| Value::String(part.to_owned()))
            .collect();

        input.merge(&field, Value::Array(members));
    }
}

/// `settingsPayload()`: the group's fields the request sent, in registry order.
pub fn payload_for(group: &str, input: &Incoming) -> Vec<PayloadField> {
    catalog::for_group(group)
        .into_iter()
        .filter_map(|(key, _)| {
            let field = key.replace('.', "_");
            let value = input.get(&field).or_else(|| input.get(&key))?;

            Some(PayloadField { key, field, value })
        })
        .collect()
}

/// `rules()` and the validator: every message PHP would answer, in registry order.
///
/// `label` renders PHP's field name (`platform.jwt.ttl` → `platform jwt ttl`), so a message
/// reads exactly as the oracle's does.
pub fn validate_group(
    group: &str,
    input: &Incoming,
    locale: &str,
    label: impl Fn(&str) -> String,
) -> Vec<(String, String)> {
    let mut errors = Vec::new();

    for (key, definition) in catalog::for_group(group) {
        let field = key.replace('.', "_");
        let Some(value) = input.get(&field) else {
            continue;
        };

        if let Some(message) = failure(&definition, &value, &label(&field), locale) {
            errors.push((field, message));
        }
    }

    errors
}

/// The first rule that rejects a value, as a message; `sometimes` skips an absent field.
fn failure(definition: &catalog::Definition, value: &Value, label: &str, locale: &str) -> Option<String> {
    let rule = |name: &str, replace: &[(&str, String)]| {
        let key = format!("validation.{name}");
        crate::localization::get_with(locale, &key, replace)
    };
    let attribute = [(":attribute", label.to_owned())];

    match definition.kind {
        SettingType::Bool => (!is_boolean(value)).then(|| rule("boolean", &attribute)),
        SettingType::Int => (!is_integer(value)).then(|| rule("integer", &attribute)),
        SettingType::Float => (!is_numeric(value)).then(|| rule("numeric", &attribute)),
        SettingType::String if !definition.options.is_empty() => {
            if !value.is_string() {
                return Some(rule("string", &attribute));
            }

            let text = value.as_str().unwrap_or_default();
            if definition.options.iter().any(|option| option == text) {
                return None;
            }

            Some(rule("in", &attribute))
        }
        SettingType::String => {
            if !value.is_string() {
                return Some(rule("string", &attribute));
            }

            let length = value.as_str().map(|text| text.chars().count()).unwrap_or_default();
            if length > 255 {
                return Some(rule(
                    "max.string",
                    &[(":attribute", label.to_owned()), (":max", "255".to_owned())],
                ));
            }

            None
        }
        SettingType::Array => (!value.is_array()).then(|| rule("array", &attribute)),
    }
}

/// The rule list `UpdateSettingsGroupRequest::ruleFor()` builds, kept as data for a host that
/// wants to render the form's rules.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub kind: RuleKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RuleKind {
    Sometimes,
    Boolean,
    Integer,
    Numeric,
    String,
    Max(usize),
    In(Vec<String>),
    Array,
}

pub fn rules_for(definition: &catalog::Definition) -> Vec<Rule> {
    let rule = |kind: RuleKind| Rule { kind };
    let typed = match definition.kind {
        SettingType::Bool => rule(RuleKind::Boolean),
        SettingType::Int => rule(RuleKind::Integer),
        SettingType::Float => rule(RuleKind::Numeric),
        SettingType::String if !definition.options.is_empty() => rule(RuleKind::In(definition.options.clone())),
        SettingType::String => rule(RuleKind::Max(255)),
        SettingType::Array => rule(RuleKind::Array),
    };

    match definition.kind {
        SettingType::String => vec![rule(RuleKind::Sometimes), rule(RuleKind::String), typed],
        _ => vec![rule(RuleKind::Sometimes), typed],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn json_input(value: Value) -> Incoming {
        Incoming::Json(value)
    }

    #[test]
    fn an_underscored_form_field_is_the_dotted_key() {
        let input = json_input(json!({
            "platform_jwt_ttl": 601,
            "platform_auth_verification_expire": 2,
            "platform.payment.reporting_timezone": "Asia/Makassar",
        }));

        let payload = payload_for("platform", &input);
        let keys: Vec<&str> = payload.iter().map(|field| field.key.as_str()).collect();

        assert_eq!(
            payload.len(),
            3,
            "only the fields the request sent, in registry order: {keys:?}"
        );
        assert!(keys.contains(&"platform.jwt.ttl"), "{keys:?}");
        assert!(keys.contains(&"platform.auth.verification_expire"), "{keys:?}");
        assert!(
            keys.contains(&"platform.payment.reporting_timezone"),
            "a dotted spelling the request sent aliases to its field too: {keys:?}"
        );
    }

    #[test]
    fn a_dotted_key_aliases_to_its_field() {
        let mut input = json_input(json!({ "platform.jwt.ttl": "601" }));
        alias(&mut input, "platform");

        assert_eq!(input.get("platform_jwt_ttl"), Some(json!("601")));
    }

    #[test]
    fn a_form_reads_the_last_value_for_a_repeated_field() {
        let input = Incoming::Form(vec![
            ("platform_jwt_ttl".to_owned(), "1".to_owned()),
            ("platform_jwt_ttl".to_owned(), "2".to_owned()),
        ]);

        assert_eq!(input.get("platform_jwt_ttl"), Some(json!("2")));
        assert!(input.has("platform_jwt_ttl"));
        assert!(!input.has("platform_jwt_refresh_ttl"));
    }

    #[test]
    fn an_array_setting_splits_a_comma_string() {
        let mut input = json_input(json!({ "identity_discord_connections_snapshot_max_age_minutes": 120 }));
        normalize_arrays(&mut input, "identity");
        assert_eq!(
            input.get("identity_discord_connections_snapshot_max_age_minutes"),
            Some(json!(120))
        );
    }

    #[test]
    fn validation_names_the_dotted_key_in_words() {
        let input = json_input(json!({
            "platform_jwt_ttl": [1, 2],
            "platform_hcaptcha_enabled": "not-a-bool",
            "platform_notifications_delivery": "nope",
        }));

        let errors = validate_group("platform", &input, "en", |field| field.replace('_', " "));

        assert_eq!(
            errors,
            vec![
                (
                    "platform_jwt_ttl".to_owned(),
                    "The platform jwt ttl field must be an integer.".to_owned()
                ),
                (
                    "platform_hcaptcha_enabled".to_owned(),
                    "The platform hcaptcha enabled field must be true or false.".to_owned()
                ),
                (
                    "platform_notifications_delivery".to_owned(),
                    "The selected platform notifications delivery is invalid.".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn a_numeric_string_passes_an_integer_setting() {
        let input = json_input(json!({ "platform_jwt_ttl": "601" }));

        assert!(validate_group("platform", &input, "en", |field| field.replace('_', " ")).is_empty());
    }

    #[test]
    fn a_string_over_255_characters_is_rejected() {
        let input = json_input(json!({ "platform_mail_from_name": "a".repeat(256) }));

        assert_eq!(
            validate_group("platform", &input, "en", |field| field.replace('_', " ")),
            vec![(
                "platform_mail_from_name".to_owned(),
                "The platform mail from name field must not be greater than 255 characters.".to_owned()
            )]
        );
    }

    #[test]
    fn the_rule_list_names_the_type() {
        let definition = catalog::get("platform.jwt.ttl").expect("kernel default");
        assert_eq!(
            rules_for(&definition)
                .into_iter()
                .map(|rule| rule.kind)
                .collect::<Vec<_>>(),
            vec![RuleKind::Sometimes, RuleKind::Integer]
        );

        let delivery = catalog::get("platform.notifications.delivery").expect("kernel default");
        assert_eq!(
            rules_for(&delivery)
                .into_iter()
                .map(|rule| rule.kind)
                .collect::<Vec<_>>(),
            vec![
                RuleKind::Sometimes,
                RuleKind::String,
                RuleKind::In(vec!["polling".to_owned(), "realtime".to_owned()]),
            ]
        );
    }
}
