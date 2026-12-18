use serde_json::Value;

/// `App\Support\Settings\SettingType` — how a stored value is cast before it is read.
///
/// PHP casts with `filter_var` / `(int)` / `(float)` / `(string)` / `array_values`, and the
/// port copies each rule rather than leaning on `serde`'s, because the wire output has to
/// match: a `1` that arrives as `true` is a different JSON value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingType {
    Bool,
    Int,
    Float,
    String,
    Array,
}

impl SettingType {
    /// The string PHP names the type in the `type` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Float => "float",
            Self::String => "string",
            Self::Array => "array",
        }
    }

    /// `SettingType::tryFrom($row->type)`.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "bool" => Some(Self::Bool),
            "int" => Some(Self::Int),
            "float" => Some(Self::Float),
            "string" => Some(Self::String),
            "array" => Some(Self::Array),
            _ => None,
        }
    }

    /// `cast($value)`: the stored or configured value, in this type.
    ///
    /// `filter_var(..., FILTER_VALIDATE_BOOL, FILTER_NULL_ON_FAILURE) ?? (bool) $value` is
    /// the bool rule: `"yes"`, `"on"`, `"1"`, `1`, `"true"` are true, `"off"`, `"0"`, `0`
    /// are false, and anything else falls to PHP's truthiness. `(int)` and `(float)` accept
    /// a numeric string; `(string)` stringifies; an array keeps its values, reindexed.
    pub fn cast(self, value: &Value) -> Value {
        match self {
            Self::Bool => Value::Bool(truthy(value)),
            Self::Int => Value::from(int_of(value)),
            Self::Float => Value::from(float_of(value)),
            Self::String => Value::String(string_of(value)),
            Self::Array => match value {
                Value::Array(items) => Value::Array(items.clone()),
                Value::Object(map) => Value::Array(map.values().cloned().collect()),
                _ => Value::Array(Vec::new()),
            },
        }
    }
}

/// A settings payload as the request carried it: the JSON body's typed value, a `text/plain`
/// body, or a urlencoded form's pairs.
///
/// PHP reads all three through `$request->all()`, so the host converts once and every rule
/// below reads the same `Value`.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Json(Value),
    Text(String),
    Form(Vec<(String, String)>),
}

impl Incoming {
    /// Whether the request sent the field as non-empty input (`$request->has()`).
    pub fn has(&self, field: &str) -> bool {
        match self {
            Self::Form(pairs) => pairs
                .iter()
                .rev()
                .find(|(key, _)| key == field)
                .is_some_and(|(_, value)| !value.is_empty()),
            Self::Json(object) => object
                .as_object()
                .and_then(|object| object.get(field))
                .is_some_and(|value| !value.is_null()),
            Self::Text(text) => text.trim() == field,
        }
    }

    /// `$request->input($field)`: the typed JSON value, the last form value with the same name,
    /// or the trimmed text body.
    pub fn get(&self, field: &str) -> Option<Value> {
        match self {
            Self::Form(pairs) => pairs
                .iter()
                .rev()
                .find(|(key, _)| key == field)
                .map(|(_, value)| Value::String(value.clone())),
            Self::Json(object) => object.as_object()?.get(field).cloned(),
            Self::Text(text) => (text.trim() == field).then(|| Value::String(text.trim().to_owned())),
        }
    }

    /// `$request->merge()` over an aliased field: a JSON object gains the key, a form
    /// keeps the pair.
    pub fn merge(&mut self, field: &str, value: Value) {
        match self {
            Self::Json(Value::Object(object)) => {
                object.insert(field.to_owned(), value);
            }
            Self::Json(_) => {}
            Self::Form(pairs) => {
                pairs.retain(|(key, _)| key != field);
                let text = match value {
                    Value::String(text) => text,
                    other => string_of(&other),
                };
                pairs.push((field.to_owned(), text));
            }
            Self::Text(_) => {}
        }
    }

    /// `$this->request->remove($field)`: the key stops being input at all, which is what
    /// PHP's `normalizePlacementFields()` does to `position` and `reference_id`.
    pub fn remove(&mut self, field: &str) {
        match self {
            Self::Json(Value::Object(object)) => {
                object.remove(field);
            }
            Self::Json(_) => {}
            Self::Form(pairs) => pairs.retain(|(key, _)| key != field),
            Self::Text(_) => {}
        }
    }
}

/// `validateBoolean`: PHP's `true`, `false`, `0`, `1`, `'0'` and `'1'`.
pub fn is_boolean(value: &Value) -> bool {
    match value {
        Value::Bool(_) => true,
        Value::Number(number) => number.as_i64().is_some_and(|number| number == 0 || number == 1),
        Value::String(text) => matches!(text.as_str(), "0" | "1"),
        _ => false,
    }
}

/// `validateInteger`: `filter_var($value, FILTER_VALIDATE_INT)`, which rejects a float, a
/// non-numeric string and an empty string alike.
pub fn is_integer(value: &Value) -> bool {
    match value {
        Value::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(_), _) => true,
            (None, Some(float)) => float.fract() == 0.0 && float.abs() < 9.2e18,
            _ => false,
        },
        Value::String(text) => parse_integer(text).is_some(),
        _ => false,
    }
}

/// `FILTER_VALIDATE_INT`: an optional sign, then digits, and nothing a sign left behind.
pub fn parse_integer(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    let unsigned = trimmed.trim_start_matches(['-', '+']);

    if unsigned.is_empty() || !unsigned.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    trimmed.parse::<i64>().ok()
}

/// `validateNumeric`: `is_numeric($value)`, which accepts an integer, a decimal with a
/// fractional part (`5.`, `.5`) and a leading sign, and rejects a bare sign or an empty string.
pub fn is_numeric(value: &Value) -> bool {
    match value {
        Value::Number(_) => true,
        Value::String(text) => parse_numeric(text),
        _ => false,
    }
}

pub fn parse_numeric(text: &str) -> bool {
    let trimmed = text.trim();
    let unsigned = trimmed.trim_start_matches(['-', '+']);

    if unsigned.is_empty() || !unsigned.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.') {
        return false;
    }

    unsigned.bytes().filter(|byte| *byte == b'.').count() <= 1
}

/// PHP's `filter_var($value, FILTER_VALIDATE_BOOL, FILTER_NULL_ON_FAILURE)` then `(bool)`.
fn truthy(value: &Value) -> bool {
    let validated = match value {
        Value::Bool(flag) => Some(*flag),
        Value::Number(number) => match number.as_i64() {
            Some(1) => Some(true),
            Some(0) => Some(false),
            _ => None,
        },
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "on" | "yes" => Some(true),
            "0" | "false" | "off" | "no" | "" => Some(false),
            _ => None,
        },
        _ => None,
    };

    validated.unwrap_or_else(|| php_bool(value))
}

/// `(bool) $value`: PHP's truthiness for the values that reach a settings row.
fn php_bool(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty() && text != "0",
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `(int) $value`: a numeric string converts, anything else zero.
fn int_of(value: &Value) -> i64 {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|number| number as i64))
            .unwrap_or_default(),
        Value::Bool(flag) => i64::from(*flag),
        Value::String(text) => text
            .trim()
            .parse::<i64>()
            .ok()
            .or_else(|| text.trim().parse::<f64>().ok().map(|number| number as i64))
            .unwrap_or_default(),
        _ => 0,
    }
}

/// `(float) $value`: a numeric string converts, anything else zero.
fn float_of(value: &Value) -> f64 {
    match value {
        Value::Number(number) => number.as_f64().unwrap_or_default(),
        Value::Bool(flag) => {
            if *flag {
                1.0
            } else {
                0.0
            }
        }
        Value::String(text) => text.trim().parse::<f64>().unwrap_or_default(),
        _ => 0.0,
    }
}

/// `(string) $value`: scalars stringify, arrays become `Array` like PHP's notice-free cast.
fn string_of(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(true) => "1".to_owned(),
        Value::Bool(false) => String::new(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Array(_) | Value::Object(_) => "Array".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bool_follows_filter_var_then_truthiness() {
        assert_eq!(SettingType::Bool.cast(&json!("yes")), json!(true));
        assert_eq!(SettingType::Bool.cast(&json!("off")), json!(false));
        assert_eq!(SettingType::Bool.cast(&json!(1)), json!(true));
        assert_eq!(SettingType::Bool.cast(&json!(0)), json!(false));
        // Not a bool spelling, so PHP's truthiness decides: a non-empty string is true.
        assert_eq!(SettingType::Bool.cast(&json!("maybe")), json!(true));
        assert_eq!(SettingType::Bool.cast(&json!("")), json!(false));
    }

    #[test]
    fn numbers_parse_from_strings_and_fall_to_zero() {
        assert_eq!(SettingType::Int.cast(&json!("240")), json!(240));
        assert_eq!(SettingType::Int.cast(&json!(7.9)), json!(7), "PHP casts toward zero");
        assert_eq!(SettingType::Int.cast(&json!("x")), json!(0));
        assert_eq!(SettingType::Float.cast(&json!("5")), json!(5.0));
        assert_eq!(SettingType::Float.cast(&json!("1.5")), json!(1.5));
        assert_eq!(SettingType::Float.cast(&json!(null)), json!(0.0));
    }

    #[test]
    fn strings_and_arrays_keep_php_shape() {
        assert_eq!(SettingType::String.cast(&json!("buyer")), json!("buyer"));
        assert_eq!(SettingType::String.cast(&json!(true)), json!("1"));
        assert_eq!(SettingType::String.cast(&json!(false)), json!(""));
        assert_eq!(SettingType::String.cast(&json!([1, 2])), json!("Array"));
        assert_eq!(SettingType::Array.cast(&json!(["a", "b"])), json!(["a", "b"]));
        assert_eq!(SettingType::Array.cast(&json!("a")), json!([]), "a non-array is empty");
    }

    #[test]
    fn the_column_name_round_trips() {
        for kind in [
            SettingType::Bool,
            SettingType::Int,
            SettingType::Float,
            SettingType::String,
            SettingType::Array,
        ] {
            assert_eq!(SettingType::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(SettingType::parse("money"), None);
    }
}
