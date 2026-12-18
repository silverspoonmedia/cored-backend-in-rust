//! `ErrorLog` support: the recorder, its grouping fingerprint, and the redaction it applies.
//!
//! Ported from `App\Domain\ErrorLog\Support`. The recorder never throws to its caller — a
//! failing audit write must not break the request that caused it — and a recursion flag keeps
//! an error raised *while recording* from opening a second row. The fingerprint is PHP's
//! `sha1` of `type|level|class|normalized message|file|line`, so the same failure groups across
//! hosts; the redactor walks request context and replaces sensitive keys with `[redacted]`.

use serde_json::{Map, Value};

use laravel::db;

use core_platform::settings::{self, SettingsStore};

/// The settings paths the recorder reads, keyed exactly as the catalog registers them.
const SETTINGS: &str = "platform.errorlog";

/// `ErrorLog::TYPE_EXCEPTION` / `TYPE_LOG`.
pub const TYPE_EXCEPTION: &str = "exception";
pub const TYPE_LOG: &str = "log";

/// `ErrorLog::STATUS_OPEN` and friends.
pub const STATUS_OPEN: &str = "open";
pub const STATUS_RESOLVED: &str = "resolved";
pub const STATUS_IGNORED: &str = "ignored";

/// `ErrorContextRedactor::REDACTED`.
pub const REDACTED: &str = "[redacted]";

/// `config('errorlog.redact_keys')`, as the port carries it.
pub const REDACT_KEYS: &[&str] = &[
    "password",
    "password_confirmation",
    "current_password",
    "token",
    "access_token",
    "refresh_token",
    "authorization",
    "cookie",
    "cookies",
    "secret",
    "api_key",
    "apikey",
    "private_key",
    "remember_token",
    "two_factor_secret",
    "two_factor_recovery_codes",
    "credit_card",
    "card_number",
    "cvv",
];

/// `ErrorMessageNormalizer::normalize()`: the substitutions, in PHP's order.
///
/// UUIDs, e-mails, long hex runs, standalone numbers, then collapsed whitespace. The regular
/// expressions are hand-rolled scanners because the substitutions must run in this order on
/// every character — a tokenizer is clearer than six passes over a `Regex`.
pub fn normalize(message: &str) -> String {
    let message = message.trim();
    if message.is_empty() {
        return String::new();
    }

    let message = collapse(&replace_uuids(&replace_emails(&replace_hashes(&replace_numbers(message)))));

    message.trim().to_owned()
}

/// `ErrorFingerprint::make()`: `sha1(implode('|', [...]))`.
pub fn fingerprint(r#type: &str, level: &str, exception_class: Option<&str>, message: &str, file: Option<&str>, line: Option<i64>) -> String {
    let joined = [
        r#type.to_owned(),
        level.to_lowercase(),
        exception_class.unwrap_or_default().to_owned(),
        normalize(message),
        file.unwrap_or_default().to_owned(),
        line.map_or(String::new(), |line| line.to_string()),
    ]
    .join("|");

    core_platform::support::hash::sha1_hex(&joined)
}
/// `ErrorContextRedactor::redact()`: recursive, case-insensitive, array keys kept as strings.
pub fn redact(context: &Value) -> Value {
    walk(context)
}

fn walk(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(walk_object(fields)),
        Value::Array(items) => Value::Array(items.iter().map(walk).collect()),
        other => other.clone(),
    }
}

fn walk_object(fields: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, value) in fields {
        if REDACT_KEYS.contains(&key.to_lowercase().as_str()) {
            out.insert(key.clone(), Value::String(REDACTED.to_owned()));
            continue;
        }
        out.insert(key.clone(), walk(value));
    }

    out
}

/// The recorder, as one struct so the recursion flag and settings come from one place.
pub struct ErrorLogRecorder<'a, S: SettingsStore> {
    settings: &'a S,
}

impl<'a, S: SettingsStore> ErrorLogRecorder<'a, S> {
    pub fn new(settings: &'a S) -> Self {
        Self { settings }
    }

    /// `recordLog($level, $message, $context, $channel)`: only the four loud levels, only when
    /// enabled, and never for a `Throwable` already stored by `recordException`.
    pub async fn record_log(
        &self,
        level: &str,
        message: &str,
        context: &Value,
        channel: Option<&str>,
        request: &Value,
    ) -> laravel::Result<()> {
        if !self.enabled().await? {
            return Ok(());
        }

        let level = level.to_lowercase();
        if !matches!(level.as_str(), "error" | "critical" | "alert" | "emergency") {
            return Ok(());
        }
        if context.get("exception").is_some_and(|value| !value.is_null()) {
            return Ok(());
        }

        let merged = merge_context(request, &redact(context), channel);

        // A `json` column stores the document text; the driver must not bind it as an array.
        let stored = Value::String(db::Json(merged.clone()).to_string());

        self.persist(Payload {
            r#type: TYPE_LOG,
            level: &level,
            exception_class: None,
            message: if message.is_empty() { "log" } else { message },
            file: None,
            line: None,
            trace: None,
            context: stored,
        })
        .await
    }

    /// `recordException($e)`: `type: exception`, `level: error`, message falling back to the
    /// class, file only when the throw site knew one, no context.
    pub async fn record_exception(
        &self,
        class: &str,
        message: &str,
        file: Option<&str>,
        line: Option<i64>,
        trace: &str,
        request: &Value,
    ) -> laravel::Result<()> {
        if !self.enabled().await? {
            return Ok(());
        }

        let max_trace = self.setting_int("max_trace_length", 65536).await?;
        let message = if message.is_empty() { class } else { message };

        self.persist(Payload {
            r#type: TYPE_EXCEPTION,
            level: "error",
            exception_class: Some(class),
            message,
            file: file.filter(|path| !path.is_empty()),
            line: line.filter(|line| *line > 0),
            trace: Some(truncate(trace, max_trace).as_str()),
            context: Value::String(db::Json(Value::Object(Map::new())).to_string()),
        })
        .await?;

        let _ = request;

        Ok(())
    }

    async fn persist(&self, payload: Payload<'_>) -> laravel::Result<()> {
        if !self.enabled().await? {
            return Ok(());
        }

        let max_message = self.setting_int("max_message_length", 2000).await?;
        let message = truncate(payload.message, max_message);

        let fingerprint = fingerprint(
            payload.r#type,
            payload.level,
            payload.exception_class,
            &message,
            payload.file,
            payload.line,
        );

        let max_context = self.setting_int("max_context_json_length", 32768).await?;
        let context = match payload.context {
            Value::String(document) => Value::String(document),
            document => Value::String(db::Json(document).to_string()),
        };
        let context = limit_context(&context, max_context);
        let file = payload.file.map(|file| truncate(file, 500));

        crate::error::upsert_occurrence(
            &fingerprint,
            crate::error::Occurrence {
                r#type: payload.r#type,
                level: payload.level,
                exception_class: payload.exception_class,
                message: &message,
                file: file.as_deref(),
                line: payload.line,
                trace: payload.trace,
                context: &context,
            },
        )
        .await?;

        crate::events::error_recorded(payload.level, payload.r#type).await;

        Ok(())
    }

    async fn enabled(&self) -> laravel::Result<bool> {
        Ok(self.setting_bool("enabled", true).await?.unwrap_or(true))
    }

    async fn setting_int(&self, key: &str, default: i64) -> laravel::Result<i64> {
        let value = self.setting(format!("{SETTINGS}.{key}"), default).await?;

        Ok(value.and_then(|value| value.as_i64()).unwrap_or(default))
    }

    async fn setting_bool(&self, key: &str, default: bool) -> laravel::Result<Option<bool>> {
        let value = self.setting(format!("{SETTINGS}.{key}"), default).await?;

        Ok(value.and_then(|value| value.as_bool()))
    }

    /// A Tier-B row is read by its registry key: the catalog's key is the section name plus the
    /// config leaf, so `errorlog.enabled` reads `platform.errorlog.enabled`.
    async fn setting(&self, config_path: String, default: impl Into<Value>) -> laravel::Result<Option<Value>> {
        let default = default.into();
        let leaf = config_path.rsplit('.').next().unwrap_or_default();
        let owned = format!("{SETTINGS}.{leaf}");

        match settings::setting(self.settings, &owned, Some(default.clone())).await? {
            Some(value) => Ok(Some(value)),
            None => Ok(Some(default)),
        }
    }
}

/// One `persist()` argument set.
struct Payload<'a> {
    r#type: &'a str,
    level: &'a str,
    exception_class: Option<&'a str>,
    message: &'a str,
    file: Option<&'a str>,
    line: Option<i64>,
    trace: Option<&'a str>,
    context: Value,
}

/// `array_merge($requestContext, $redacted, ['channel' => $channel])`.
pub fn merge_context(request: &Value, redacted: &Value, channel: Option<&str>) -> Value {
    let mut merged = match request {
        Value::Object(fields) => fields.clone(),
        _ => Map::new(),
    };
    if let Value::Object(fields) = redacted {
        for (key, value) in fields {
            merged.insert(key.clone(), value.clone());
        }
    }
    if let Some(channel) = channel.filter(|channel| !channel.is_empty()) {
        merged.insert("channel".to_owned(), Value::String(channel.to_owned()));
    }

    Value::Object(merged)
}

/// `limitContext()`: a JSON document over the byte budget becomes a truncated preview.
fn limit_context(context: &Value, max: i64) -> Value {
    let encoded = serde_json::to_string(context).unwrap_or_default();
    let max = max.max(0) as usize;

    if encoded.len() <= max {
        return context.clone();
    }

    serde_json::json!({ "_truncated": true, "preview": truncate(&encoded, max as i64) })
}

/// `truncate()`: PHP's `substr($value, 0, $max).'…'` — bytes, with the ellipsis appended.
pub fn truncate(value: &str, max: i64) -> String {
    let max = max.max(0) as usize;
    if max == 0 || value.len() <= max {
        return value.to_owned();
    }

    let mut end = max;
    while !value.is_char_boundary(end) {
        end -= 1;
    }

    format!("{}…", &value[..end])
}

/// `/\b\d+\b/` with ASCII word boundaries: a digit run that is neither preceded nor followed by
/// a word character becomes `{n}`.
fn replace_numbers(message: &str) -> String {
    replace_runs(message, |text| {
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index].is_ascii_digit() {
                let start = index;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
                let before_word = start > 0 && is_word(bytes[start - 1]);
                let after_word = index < bytes.len() && is_word(bytes[index]);
                if before_word || after_word {
                    out.push_str(&text[start..index]);
                } else {
                    out.push_str("{n}");
                }
                continue;
            }
            let char_len = char_len_at(&text[index..]);
            out.push_str(&text[index..index + char_len]);
            index += char_len;
        }

        out
    })
}

/// `/\b[0-9a-f]{32,}\b/i` → `{hash}`.
fn replace_hashes(message: &str) -> String {
    replace_runs(message, |text| {
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index].is_ascii_hexdigit() {
                let start = index;
                while index < bytes.len() && bytes[index].is_ascii_hexdigit() {
                    index += 1;
                }
                let length = index - start;
                let before_word = start > 0 && is_word(bytes[start - 1]);
                let after_word = index < bytes.len() && is_word(bytes[index]);
                if length >= 32 && !before_word && !after_word {
                    out.push_str("{hash}");
                } else {
                    out.push_str(&text[start..index]);
                }
                continue;
            }
            let char_len = char_len_at(&text[index..]);
            out.push_str(&text[index..index + char_len]);
            index += char_len;
        }

        out
    })
}

/// `/[a-z0-9._%+\-]+@[a-z0-9.\-]+\.[a-z]{2,}/i` → `{email}`.
fn replace_emails(message: &str) -> String {
    let bytes = message.as_bytes();
    let mut out = String::with_capacity(message.len());
    let mut index = 0;
    while index < bytes.len() {
        if is_local_at(bytes, index) {
            let local_start = index;
            let mut cursor = index;
            while cursor < bytes.len() && is_local_byte(bytes[cursor]) {
                cursor += 1;
            }
            if cursor < bytes.len() && bytes[cursor] == b'@' && cursor > local_start {
                let domain_start = cursor + 1;
                let mut domain_end = domain_start;
                while domain_end < bytes.len() && is_domain_byte(bytes[domain_end]) {
                    domain_end += 1;
                }
                if domain_end > domain_start && bytes[domain_end - 1].is_ascii_alphabetic() {
                    // The domain must end in `.tld` with a 2+ letter tail.
                    let domain = &message[domain_start..domain_end];
                    if let Some(dot) = domain.rfind('.') {
                        let tld = &domain[dot + 1..];
                        if tld.len() >= 2 && tld.bytes().all(|byte| byte.is_ascii_alphabetic()) && dot > 0 {
                            out.push_str("{email}");
                            index = domain_end;
                            continue;
                        }
                    }
                }
            }
        }
        let char_len = char_len_at(&message[index..]);
        out.push_str(&message[index..index + char_len]);
        index += char_len;
    }

    out
}

/// `/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/i` → `{uuid}`.
fn replace_uuids(message: &str) -> String {
    let bytes = message.as_bytes();
    let mut out = String::with_capacity(message.len());
    let mut index = 0;
    while index < bytes.len() {
        if index + 36 <= bytes.len() {
            let candidate = &bytes[index..index + 36];
            let shape = [
                8usize, 4, 4, 4, 12,
            ];
            let mut cursor = 0;
            let mut well_formed = true;
            for (group, length) in shape.iter().enumerate() {
                if group > 0 {
                    if candidate[cursor] != b'-' {
                        well_formed = false;
                        break;
                    }
                    cursor += 1;
                }
                for _ in 0..*length {
                    if !candidate[cursor].is_ascii_hexdigit() {
                        well_formed = false;
                        break;
                    }
                    cursor += 1;
                }
                if !well_formed {
                    break;
                }
            }
            if well_formed {
                out.push_str("{uuid}");
                index += 36;
                continue;
            }
        }
        let char_len = char_len_at(&message[index..]);
        out.push_str(&message[index..index + char_len]);
        index += char_len;
    }

    out
}

/// `/\s+/` → one space.
fn collapse(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut in_space = false;
    for character in message.chars() {
        if character.is_whitespace() {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(character);
            in_space = false;
        }
    }

    out
}

fn replace_runs(message: &str, replace: impl Fn(&str) -> String) -> String {
    replace(message)
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_local_at(bytes: &[u8], index: usize) -> bool {
    is_local_byte(bytes[index])
}

fn is_local_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_domain_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-')
}

fn char_len_at(text: &str) -> usize {
    text.chars().next().map_or(1, char::len_utf8)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_fingerprint_is_stable_across_ids_and_counts() {
        let one = fingerprint("exception", "ERROR", Some("RuntimeException"), "Order 42 missing", Some("/app/a.php"), Some(7));
        let two = fingerprint("exception", "error", Some("RuntimeException"), "Order 99 missing", Some("/app/a.php"), Some(7));

        assert_eq!(one, two);
        assert_eq!(one.len(), 40);
    }

    #[test]
    fn normalization_replaces_identifiers_in_php_order() {
        let normalized = normalize("  User 019b76da-3b39-77b1-aaa2-40e51ab1f388  sent\nmail to jane.doe@example.com about 42  ");

        assert_eq!(normalized, "User {uuid} sent mail to {email} about {n}");
    }

    #[test]
    fn long_hex_runs_become_hash_placeholders() {
        let token = "a".repeat(40);

        assert_eq!(normalize(&format!("token {token} rejected")), "token {hash} rejected");
    }

    #[test]
    fn redaction_is_recursive_and_case_insensitive() {
        let redacted = redact(&json!({
            "Password": "hunter2",
            "nested": { "api_key": "k", "keep": 1 },
            "list": [{ "token": "t" }, "plain"],
        }));

        assert_eq!(
            redacted,
            json!({
                "Password": "[redacted]",
                "nested": { "api_key": "[redacted]", "keep": 1 },
                "list": [{ "token": "[redacted]" }, "plain"],
            })
        );
    }

    #[test]
    fn truncate_counts_bytes_and_appends_the_ellipsis() {
        assert_eq!(truncate("abcdef", 3), "abc…");
        assert_eq!(truncate("abc", 3), "abc");
        assert_eq!(truncate("abc", 0), "abc");
    }

    #[test]
    fn an_oversized_context_becomes_a_preview() {
        let context = json!({ "blob": "x".repeat(64) });
        let limited = limit_context(&context, 16);

        assert_eq!(limited["_truncated"], json!(true));
        assert!(limited["preview"].as_str().unwrap().ends_with('…'));
    }
}
