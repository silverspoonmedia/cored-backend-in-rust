use serde_json::{Map, Value};

/// Differential normalizer — Rust side.
///
/// Must produce byte-identical output to `tools/parity/normalize/php.php`.
/// Both read `tools/parity/normalize/spec.json`; the `normalize-parity` test
/// feeds the same fixtures to both implementations and compares the bytes.
#[derive(Debug, Clone)]
pub struct Normalizer {
    spec: Spec,
    tokens: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

#[derive(Debug, Clone)]
struct Spec {
    indent: usize,
    sort_object_keys: bool,
    coerce_number_forms: bool,
    truncate_timestamps: bool,
    drop_absolute_hosts: bool,
    header_allowlist: Vec<String>,
    id_fields: Vec<String>,
    secret_fields: Vec<String>,
}

impl Default for Normalizer {
    /// Every consumer (harness, CLI, tests) must read the same `spec.json`; a
    /// hard-coded spec here would let the two implementations drift silently.
    fn default() -> Self {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("normalize/spec.json");
        Self::from_spec_file(&path).unwrap_or_else(|err| panic!("{}", err))
    }
}

impl Normalizer {
    pub fn default_spec() -> Self {
        Self::default()
    }

    pub fn from_spec_file(path: &std::path::Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let value: Value = serde_json::from_str(&raw).map_err(|e| format!("invalid spec JSON: {e}"))?;
        Self::from_spec(value)
    }

    fn from_spec(spec: Value) -> Result<Self, String> {
        let rules = spec
            .get("rules")
            .and_then(Value::as_object)
            .ok_or_else(|| "spec is missing `rules`".to_owned())?;
        let rule = |name: &str, key: &str| -> bool {
            rules
                .get(name)
                .and_then(|r| r.get(key))
                .and_then(Value::as_bool)
                .unwrap_or(false)
        };
        let strings = |list: Option<&Value>| -> Vec<String> {
            list.and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.to_ascii_lowercase())
                        .collect()
                })
                .unwrap_or_default()
        };

        Ok(Self {
            spec: Spec {
                indent: spec.get("indent").and_then(Value::as_u64).unwrap_or(2) as usize,
                sort_object_keys: rule("sort_object_keys", "enabled"),
                coerce_number_forms: rule("coerce_number_forms", "enabled"),
                truncate_timestamps: rule("truncate_timestamps", "enabled"),
                drop_absolute_hosts: rule("drop_absolute_hosts", "enabled"),
                header_allowlist: strings(rules.get("header_allowlist")),
                id_fields: strings(spec.get("id_fields")),
                secret_fields: strings(rules.get("tokenize_secrets").and_then(|s| s.get("fields"))),
            },
            tokens: std::collections::BTreeMap::new(),
        })
    }

    /// Normalize a whole differential observation (`status`, `headers`, `body`, `state`, `side_effects`).
    /// Normalize a borrowed observation (the owned form is used internally so raw documents can be sorted too).
    #[allow(dead_code)]
    pub fn apply(&mut self, payload: &Value) -> Value {
        self.apply_owned(payload.clone())
    }

    /// Same as [`apply`], but consumes the payload so it can normalize a raw (unsorted) document.
    pub fn apply_owned(&mut self, payload: Value) -> Value {
        let Value::Object(obj) = payload else {
            return payload;
        };

        let mut out = Map::new();

        for section in ["status", "headers", "body", "state", "side_effects"] {
            let Some(value) = obj.get(section) else {
                continue;
            };
            let value = if section == "headers" {
                match value.as_object() {
                    Some(headers) => normalize_headers(self.filter_headers(headers)),
                    None => value.clone(),
                }
            } else {
                value.clone()
            };
            let walked = self.walk(section, "", &value);
            out.insert(section.to_owned(), self.sort_keys(walked));
        }

        self.sort_keys(Value::Object(out))
    }

    /// Render a normalized value exactly as the PHP implementation writes it
    /// (`json_encode(..., JSON_PRETTY_PRINT)`: four spaces, trailing newline added by the caller).
    pub fn render(&self, value: &Value) -> String {
        let mut buffer = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ".repeat(self.spec.indent).leak());
        let mut serializer = serde_json::Serializer::with_formatter(&mut buffer, formatter);
        serde::Serialize::serialize(value, &mut serializer).expect("normalized value serializes");
        String::from_utf8(buffer).expect("utf-8 JSON")
    }

    /// Filter response headers down to the allowlist.
    pub fn filter_headers(&self, headers: &Map<String, Value>) -> Map<String, Value> {
        headers
            .iter()
            .filter(|(k, _)| self.spec.header_allowlist.contains(&k.to_ascii_lowercase()))
            .map(|(k, v)| {
                let text = match v {
                    Value::Array(items) => items.iter().map(value_to_text).collect::<Vec<_>>().join(", "),
                    other => value_to_text(other),
                };
                (k.to_ascii_lowercase(), Value::String(text))
            })
            .collect()
    }

    fn walk(&mut self, _section: &str, key: &str, value: &Value) -> Value {
        let key_lower = key.to_ascii_lowercase();
        if self.spec.id_fields.contains(&key_lower) {
            return Value::String(self.token("*", &key_lower, value));
        }
        if self.spec.secret_fields.contains(&key_lower) {
            return Value::String(self.token("*", &key_lower, value));
        }

        match value {
            Value::Array(items) => Value::Array(items.iter().map(|inner| self.walk(_section, key, inner)).collect()),
            Value::Object(map) => {
                let mut out = Map::new();
                for (k, v) in map {
                    out.insert(k.clone(), self.walk(_section, k, v));
                }
                Value::Object(out)
            }
            Value::Number(_) if self.spec.coerce_number_forms => Value::String(canonical_number(&value_to_text(value))),
            Value::String(text) => {
                if self.spec.coerce_number_forms && is_numeric(text) {
                    return Value::String(canonical_number(text));
                }
                if self.spec.truncate_timestamps && looks_like_timestamp(text) {
                    return Value::String(truncate_timestamp(text));
                }
                if self.spec.drop_absolute_hosts && text.starts_with("http") {
                    return Value::String(strip_origin(text));
                }
                Value::String(text.clone())
            }
            other => other.clone(),
        }
    }

    fn token(&mut self, scope: &str, field: &str, value: &Value) -> String {
        if value.is_null() {
            return "<null>".to_owned();
        }

        let raw = match value {
            Value::String(s) => s.clone(),
            other => serde_json::to_string(other).unwrap_or_default(),
        };
        if raw.is_empty() {
            return "<empty>".to_owned();
        }

        let bucket_key = format!("{scope}:{field}");
        let bucket = self.tokens.entry(bucket_key.clone()).or_default();
        if let Some(existing) = bucket.get(&raw) {
            return existing.clone();
        }
        let token = format!("{bucket_key}#{}", bucket.len() + 1).to_ascii_lowercase();
        bucket.insert(raw, token.clone());
        token
    }

    fn sort_keys(&self, value: Value) -> Value {
        match value {
            Value::Array(items) => Value::Array(items.into_iter().map(|v| self.sort_keys(v)).collect()),
            Value::Object(map) => {
                let mut out: Vec<(String, Value)> = map.into_iter().map(|(k, v)| (k, self.sort_keys(v))).collect();
                if self.spec.sort_object_keys {
                    out.sort_by(|a, b| a.0.cmp(&b.0));
                }
                Value::Object(out.into_iter().collect())
            }
            other => other,
        }
    }
}

fn normalize_headers(headers: Map<String, Value>) -> Value {
    if headers.is_empty() {
        Value::Array(Vec::new())
    } else {
        Value::Object(headers)
    }
}

fn value_to_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn is_numeric(text: &str) -> bool {
    let mut chars = text.chars().peekable();
    if matches!(chars.peek(), Some('-')) {
        chars.next();
    }
    let mut digits = 0;
    let mut dots = 0;
    for c in chars {
        match c {
            '0'..='9' => digits += 1,
            '.' => dots += 1,
            _ => return false,
        }
    }
    digits > 0 && dots <= 1
}

fn canonical_number(text: &str) -> String {
    let trimmed = if text.contains('.') {
        let t = text.trim_end_matches('0');
        t.trim_end_matches('.').to_owned()
    } else {
        text.to_owned()
    };
    if trimmed == "-0" { "0".to_owned() } else { trimmed }
}

fn looks_like_timestamp(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return false;
    }
    let digits = [0usize, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18];
    digits.iter().all(|i| bytes[*i].is_ascii_digit())
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && (bytes[10] == b'T' || bytes[10] == b' ')
        && bytes[13] == b':'
        && bytes[16] == b':'
}

fn truncate_timestamp(text: &str) -> String {
    // Keep "YYYY-MM-DDTHH:MM:SS" and drop any fractional seconds; the timezone suffix stays as-is.
    if text.len() > 19 {
        let suffix = &text[19..];
        match suffix.chars().next() {
            Some('.') => {
                let rest = suffix.trim_start_matches('.');
                let offset = rest
                    .find(|c: char| !c.is_ascii_digit())
                    .map(|pos| &rest[pos..])
                    .unwrap_or("");
                format!("{}{}", &text[..19], offset)
            }
            _ => text.to_owned(),
        }
    } else {
        text.to_owned()
    }
}

fn strip_origin(text: &str) -> String {
    let after_scheme = match text.find("://") {
        Some(pos) => &text[pos + 3..],
        None => return text.to_owned(),
    };
    match after_scheme.find('/') {
        Some(pos) => after_scheme[pos..].to_owned(),
        None => "/".to_owned(),
    }
}
