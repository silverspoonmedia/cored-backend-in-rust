//! `App\Domain\ActivityLog\Models\Activity`: one row of the Spatie-style audit trail.
//!
//! The trail is append-only: a row is written by a recorder (`Support\AuthActivityRecorder`,
//! `Support\CryptoActivityRecorder`) and never updated, so this module lists, reads, and appends —
//! nothing else. The morph pairs (`subject_type`/`subject_id`, `causer_type`/`causer_id`) are
//! declared as row values by the recorder; a reader resolves the `user` subject through the
//! repository's label rule.

use laravel::db::{self, col, values};
use laravel::time::Timestamp;
use serde_json::Value;

use core_platform::localization;

/// The columns PHP's `select *` returns, in table order.
pub const COLUMNS: &[&str; 12] = &[
    "id",
    "log_name",
    "description",
    "subject_type",
    "subject_id",
    "event",
    "causer_type",
    "causer_id",
    "attribute_changes",
    "properties",
    "created_at",
    "updated_at",
];

/// `User`'s morph class, the alias `SubjectTypeResolver` seeds as `user`.
pub const USER_MORPH: &str = "App\\Models\\User";

/// One `activity_log` row.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    pub id: i64,
    pub log_name: Option<String>,
    pub description: String,
    pub subject_type: Option<String>,
    pub subject_id: Option<String>,
    pub event: Option<String>,
    pub causer_type: Option<String>,
    pub causer_id: Option<String>,
    pub attribute_changes: Value,
    pub properties: Value,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

/// `findByIdOrFail()`: one row, or PHP's `404 Data not found.` rendered by the caller.
pub async fn find_or_fail(id: i64) -> laravel::Result<Activity> {
    let record: Option<Record> = db::table("activity_log")
        .select(COLUMNS.to_vec())
        .filter(col("id").eq(id))
        .first()
        .await?;

    record.map(Activity::from).ok_or_else(|| {
        core_platform::support::envelope::error_of(
            localization::get(localization::FALLBACK, "api/common.data_not_found"),
            404,
            None,
        )
    })
}

/// `latest('created_at')` with the id as the tie-breaker, so two rows in the same second keep
/// the order PHP's auto-increment gives them.
pub async fn list(limit: u64) -> laravel::Result<Vec<Activity>> {
    let records: Vec<Record> = db::table("activity_log")
        .select(COLUMNS.to_vec())
        .latest("created_at")
        .latest("id")
        .limit(limit)
        .get()
        .await?;

    Ok(records.into_iter().map(Activity::from).collect())
}

/// `forSubject($user)`: the rows a subject owns, newest first.
pub async fn list_for_subject(subject_type: &str, subject_id: &str, limit: u64) -> laravel::Result<Vec<Activity>> {
    let records: Vec<Record> = db::table("activity_log")
        .select(COLUMNS.to_vec())
        .filter(col("subject_type").eq(subject_type) & col("subject_id").eq(subject_id))
        .latest("created_at")
        .latest("id")
        .limit(limit)
        .get()
        .await?;

    Ok(records.into_iter().map(Activity::from).collect())
}

/// `Activity::query()->create([...])` from a recorder: the row a write appends.
///
/// The builder has no typed document parameter, so every value binds as text — a plain string
/// as itself, an object or array as its JSON encoding, which is what a `json` column stores.
pub async fn append(row: &[(&str, Value)]) -> laravel::Result<Activity> {
    let now = core_platform::support::instant();
    let mut builder = values! { created_at: now, updated_at: now };
    for (column, value) in row {
        builder = builder.set(*column, column_value(value));
    }

    let id = db::table("activity_log").insert_get_id(builder, "id").await?;

    find_or_fail(id).await
}

fn column_value(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(if *flag { "1".to_owned() } else { "0".to_owned() }),
        Value::Number(number) => Some(number.to_string()),
        Value::Object(object) => Some(Value::Object(object.clone()).to_string()),
        Value::Array(items) => Some(Value::Array(items.clone()).to_string()),
    }
}

/// A `causer` as the resource prints it (`id`, `name`, `email`), or `null`.
pub async fn causer(causer_type: Option<&str>, causer_id: Option<&str>) -> laravel::Result<Option<Value>> {
    if causer_type != Some(USER_MORPH) {
        return Ok(None);
    }
    let Some(id) = causer_id else {
        return Ok(None);
    };

    let user: Option<UserRef> = db::table("users")
        .select(["id", "name", "email"])
        .filter(col("id").eq(id))
        .first()
        .await?;

    Ok(user.map(|user| serde_json::json!({ "id": user.id, "name": user.name, "email": user.email })))
}

/// The identity columns a causer prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRef {
    pub id: String,
    pub name: String,
    pub email: String,
}

impl laravel::db::FromRow for UserRef {
    fn from_row(row: &laravel::db::Row) -> laravel::Result<Self> {
        Ok(Self {
            id: row.try_get("id")?,
            name: row.try_get("name")?,
            email: row.try_get("email")?,
        })
    }
}

/// The `select *` shape, with the two JSON columns decoded.
#[derive(Debug)]
pub(crate) struct Record {
    id: i64,
    log_name: Option<String>,
    description: String,
    subject_type: Option<String>,
    subject_id: Option<String>,
    event: Option<String>,
    causer_type: Option<String>,
    causer_id: Option<String>,
    attribute_changes: Option<Value>,
    properties: Option<Value>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl laravel::db::FromRow for Record {
    fn from_row(row: &laravel::db::Row) -> laravel::Result<Self> {
        Ok(Self {
            id: row.try_get("id")?,
            log_name: row.try_get("log_name")?,
            description: row.try_get("description")?,
            subject_type: row.try_get("subject_type")?,
            subject_id: row.try_get("subject_id")?,
            event: row.try_get("event")?,
            causer_type: row.try_get("causer_type")?,
            causer_id: row.try_get("causer_id")?,
            attribute_changes: decode(row, "attribute_changes")?,
            properties: decode(row, "properties")?,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }
}

impl From<Record> for Activity {
    fn from(record: Record) -> Self {
        Self {
            id: record.id,
            log_name: record.log_name,
            description: record.description,
            subject_type: record.subject_type,
            subject_id: record.subject_id,
            event: record.event,
            causer_type: record.causer_type,
            causer_id: record.causer_id,
            attribute_changes: record.attribute_changes.unwrap_or_else(array),
            properties: record.properties.unwrap_or_else(array),
            created_at: record.created_at,
            updated_at: record.updated_at,
        }
    }
}

/// The `array` cast: a JSON object hands itself on, anything else is `[]`.
fn decode(row: &laravel::db::Row, column: &str) -> laravel::Result<Option<Value>> {
    let raw: Option<Value> = row.try_get(column)?;

    Ok(raw.filter(|value| value.is_object()))
}

fn array() -> Value {
    Value::Object(serde_json::Map::new())
}
