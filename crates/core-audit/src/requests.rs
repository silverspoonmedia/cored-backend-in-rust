//! Request validation for both audit domains, ported from the PHP `FormRequest` rules.
//!
//! Each field stops at its first failure, which is Laravel's implicit-rule behaviour, and the
//! 422 body is `{message, errors}` built by `core_platform::identity::requests::FieldErrors` so
//! the audit surface speaks the same envelope as every other endpoint. The `Errors` builder
//! itself stays private to Identity, so this module keeps its own list in rule order and hands
//! it over with `from_pairs`.

use serde_json::Value;

use core_platform::identity::requests::{FieldErrors, is_uuid};
use core_platform::localization;
use core_platform::settings::Incoming;

/// `IndexActivityLogRequest`, as the service consumes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityIndex {
    pub limit: u64,
    pub log_name: Option<String>,
    pub subject: Option<String>,
    pub subject_id: Option<String>,
    pub event: Option<String>,
}

impl ActivityIndex {
    /// `rules()`: `limit` 1–100, a `log_name` in the four names the trail writes, a `subject` in
    /// the resolver's aliases, a uuid `subject_id` required with `subject`, and a free `event`.
    pub fn validate(input: &Incoming, aliases: &[&str], locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        let limit = errors.bounded_integer(input, "limit", 1, 100, locale, 50);
        let log_name = errors.one_of(input, "log_name", &["user", "menu", "auth", "default"], locale);
        let subject = errors.one_of(input, "subject", aliases, locale);

        // `required_with:subject` then `uuid`. `$this->filled()` guards both: an empty string is
        // absent as far as `required`/`uuid` are concerned, so `?subject=user&subject_id=` is a
        // `required_with` failure, not a UUID one.
        let subject_id = match input.get("subject_id") {
            Some(value) if !is_absent(&value) => match text(&value) {
                Some(id) if is_uuid(&id) => Some(id),
                _ => {
                    errors.add("subject_id", message(locale, "validation.uuid", "subject_id"));
                    None
                }
            },
            _ => {
                if subject.is_some() {
                    errors.add(
                        "subject_id",
                        localization::get_with(locale, "validation.required_with", &[
                            (":attribute", String::from("subject_id")),
                            (":values", String::from("subject")),
                        ]),
                    );
                }
                None
            }
        };

        let event = errors.bounded_string(input, "event", 255, locale);

        errors.finish()?;

        Ok(Self { limit, log_name, subject, subject_id, event })
    }
}

/// `IndexErrorLogRequest`, as the repository consumes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErrorIndex {
    pub limit: u64,
    pub status: Option<String>,
    pub level: Option<String>,
    pub r#type: Option<String>,
    pub q: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

impl ErrorIndex {
    /// `rules()` plus `prepareForValidation()`: a `search` with no `q` becomes the `q`.
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();
        let input = with_search_alias(input);

        let limit = errors.bounded_integer(&input, "limit", 1, 100, locale, 50);
        let status = errors.one_of(&input, "status", &["open", "resolved", "ignored"], locale);
        let level = errors.one_of(&input, "level", &["error", "critical", "alert", "emergency"], locale);
        let r#type = errors.one_of(&input, "type", &["exception", "log"], locale);
        let q = errors.bounded_string(&input, "q", 255, locale);
        let from = errors.date(&input, "from", locale);
        let to = errors.date(&input, "to", locale);

        // `after_or_equal:from`, compared only once both values parsed.
        if let (Some(from), Some(to)) = (&from, &to)
            && to < from
        {
            errors.add(
                "to",
                localization::get_with(locale, "validation.after_or_equal", &[
                    (":attribute", String::from("to")),
                    (":date", String::from("from")),
                ]),
            );
        }

        errors.finish()?;

        Ok(Self { limit, status, level, r#type, q, from, to })
    }
}

/// `UpdateErrorLogStatusRequest`: `required|string|in:open,resolved,ignored`.
pub fn validate_status(body: &Value, locale: &str) -> Result<String, FieldErrors> {
    let mut errors = Errors::default();
    let input = Incoming::Json(body.clone());

    let status = errors.one_of(&input, "status", &["open", "resolved", "ignored"], locale);
    errors.finish()?;

    // `one_of` already recorded `required` for an absent value.
    status.ok_or_else(|| FieldErrors::from_pairs(errors.take()))
}

/// The `errors` object being built, in the order the rules named its fields.
#[derive(Default)]
struct Errors(Vec<(String, Vec<String>)>);

impl Errors {
    fn add(&mut self, field: &str, message: String) {
        match self.0.iter_mut().find(|(name, _)| name == field) {
            Some((_, messages)) => messages.push(message),
            None => self.0.push((field.to_owned(), vec![message])),
        }
    }

    /// Hand the collected messages over as the crate's public error type.
    fn finish(&self) -> Result<(), FieldErrors> {
        if self.0.is_empty() {
            return Ok(());
        }

        Err(FieldErrors::from_pairs(self.0.clone()))
    }

    fn take(&self) -> Vec<(String, Vec<String>)> {
        self.0.clone()
    }

    /// `sometimes|integer|min:|max:` with the default PHP's `?? $default` applies.
    fn bounded_integer(&mut self, input: &Incoming, field: &str, min: i64, max: i64, locale: &str, default: i64) -> u64 {
        let Some(value) = input.get(field) else {
            return default as u64;
        };
        let Some(number) = integer(&value) else {
            self.add(field, message(locale, "validation.integer", field));

            return default as u64;
        };
        if number < min {
            self.add(
                field,
                localization::get_with(locale, "validation.min.numeric", &[
                    (":attribute", field.to_owned()),
                    (":min", min.to_string()),
                ]),
            );

            return default as u64;
        }
        if number > max {
            self.add(
                field,
                localization::get_with(locale, "validation.max.numeric", &[
                    (":attribute", field.to_owned()),
                    (":max", max.to_string()),
                ]),
            );

            return default as u64;
        }

        number as u64
    }

    /// `sometimes|string|Rule::in([...])` — an empty string fails `string`, as mutable rules do.
    fn one_of(&mut self, input: &Incoming, field: &str, allowed: &[&str], locale: &str) -> Option<String> {
        let Some(value) = input.get(field) else {
            return None;
        };
        let Some(text) = text(&value) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if !allowed.contains(&text.as_str()) {
            self.add(field, message(locale, "validation.in", field));

            return None;
        }

        Some(text)
    }

    /// `sometimes|string|max:` — an empty string fails `string` here too.
    fn bounded_string(&mut self, input: &Incoming, field: &str, max: usize, locale: &str) -> Option<String> {
        let Some(value) = input.get(field) else {
            return None;
        };
        let Some(text) = text(&value) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if text.chars().count() > max {
            self.add(
                field,
                localization::get_with(locale, "validation.max.string", &[
                    (":attribute", field.to_owned()),
                    (":max", max.to_string()),
                ]),
            );

            return None;
        }

        Some(text)
    }

    /// `sometimes|date`, kept as the calendar day it names so two dates compare as strings. An
    /// empty value is `null`, which `after_or_equal` treats as "no boundary".
    fn date(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<String> {
        let Some(value) = input.get(field) else {
            return None;
        };
        if is_absent(&value) {
            return None;
        }
        let Some(text) = text(&value) else {
            self.add(field, message(locale, "validation.date", field));

            return None;
        };
        let Some(day) = calendar_day(&text) else {
            self.add(field, message(locale, "validation.date", field));

            return None;
        };

        Some(day)
    }
}

/// The field's value, or `None` when it is absent, `null`, or a blank string (`empty()`).
fn present(input: &Incoming, field: &str) -> Option<Value> {
    input.get(field).filter(|value| !is_absent(value))
}

fn is_absent(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    }
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// `Carbon::parse($value)` to the calendar day it names, `YYYY-MM-DD`.
fn calendar_day(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let date = trimmed.split(['T', ' ']).next().unwrap_or(trimmed);
    let mut parts = date.split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u32>().ok()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    Some(format!("{year:04}-{month:02}-{day:02}"))
}

fn with_search_alias(input: &Incoming) -> Incoming {
    let mut copy = input.clone();
    if present(&copy, "q").is_none()
        && let Some(search) = present(&copy, "search")
    {
        copy.merge("q", search);
    }

    copy
}

fn message(locale: &str, key: &str, field: &str) -> String {
    localization::get_with(locale, key, &[(":attribute", field.to_owned())])
}
