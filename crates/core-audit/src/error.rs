//! `App\Domain\ErrorLog\Models\ErrorLog` and its repository: grouped application errors.
//!
//! One row per fingerprint. A repeat occurrence bumps `occurrence_count`, refreshes
//! `last_seen_at`, overwrites the snapshot columns, and **re-opens** a resolved or ignored group —
//! an error that comes back is an open error. The list reads newest-`last_seen_at` first and
//! eager-loads the resolver so the resource can print a name and an email.

use laravel::db::{self, col, values};
use laravel::str;
use laravel::time::Timestamp;
use serde_json::Value;

use core_platform::localization;

use super::error_support::STATUS_OPEN;

/// The columns PHP's `select *` returns, in table order.
pub const COLUMNS: &[&str; 18] = &[
    "id",
    "fingerprint",
    "type",
    "level",
    "exception_class",
    "message",
    "file",
    "line",
    "trace",
    "context",
    "occurrence_count",
    "first_seen_at",
    "last_seen_at",
    "status",
    "resolved_at",
    "resolved_by",
    "created_at",
    "updated_at",
];

/// One `error_logs` row, with the resolver's identity loaded where the list asked for it.
#[derive(Debug, Clone, PartialEq)]
pub struct ErrorLog {
    pub id: String,
    pub fingerprint: String,
    pub r#type: String,
    pub level: String,
    pub exception_class: Option<String>,
    pub message: String,
    pub file: Option<String>,
    pub line: Option<i64>,
    pub trace: Option<String>,
    pub context: Option<Value>,
    pub occurrence_count: i64,
    pub first_seen_at: Option<Timestamp>,
    pub last_seen_at: Option<Timestamp>,
    pub status: String,
    pub resolved_at: Option<Timestamp>,
    pub resolved_by: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    /// `$this->resolver` (`with('resolver:id,name,email')`).
    pub resolver: Option<Resolver>,
}

/// The resolver columns the resource prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolver {
    pub id: String,
    pub name: String,
    pub email: String,
}

/// One occurrence about to be merged into a group.
pub struct Occurrence<'a> {
    pub r#type: &'a str,
    pub level: &'a str,
    pub exception_class: Option<&'a str>,
    pub message: &'a str,
    pub file: Option<&'a str>,
    pub line: Option<i64>,
    pub trace: Option<&'a str>,
    pub context: &'a Value,
}

/// `upsertOccurrence($fingerprint, $attributes)`: create, or merge into the existing group.
pub async fn upsert_occurrence(fingerprint: &str, occurrence: Occurrence<'_>) -> laravel::Result<ErrorLog> {
    let now = core_platform::support::instant();
    let existing: Option<Record> = db::table("error_logs")
        .select(COLUMNS.to_vec())
        .filter(col("fingerprint").eq(fingerprint))
        .first()
        .await?;

    let Some(record) = existing else {
        return create(fingerprint, &occurrence, now).await;
    };

    record_occurrence(record.id, &occurrence, now).await
}

async fn create(fingerprint: &str, occurrence: &Occurrence<'_>, now: Timestamp) -> laravel::Result<ErrorLog> {
    let id = str::uuid7().to_string();

    db::table("error_logs")
        .insert(values! {
            id: id.as_str(),
            fingerprint: fingerprint,
            "type": occurrence.r#type,
            level: occurrence.level,
            exception_class: occurrence.exception_class,
            message: occurrence.message,
            file: occurrence.file,
            line: occurrence.line,
            trace: occurrence.trace,
            context: context_value(occurrence),
            occurrence_count: 1,
            first_seen_at: now,
            last_seen_at: now,
            status: STATUS_OPEN,
            created_at: now,
            updated_at: now,
        })
        .await?;

    find_or_fail(&id).await
}

/// `recordOccurrence($existing, ...)`: bump the count, refresh the snapshot, re-open if closed.
///
/// Only the next `upsert_occurrence` can rebuild the row: the update must leave `context` byte
/// for byte as the recorder stored it, since the caller re-reads the group for its response.
async fn record_occurrence(id: String, occurrence: &Occurrence<'_>, now: Timestamp) -> laravel::Result<ErrorLog> {
    let current = find_or_fail(&id).await?;

    let mut update = values! {
        "type": occurrence.r#type,
        level: occurrence.level,
        exception_class: occurrence.exception_class,
        message: occurrence.message,
        file: occurrence.file,
        line: occurrence.line,
        trace: occurrence.trace,
        context: context_value(occurrence),
        last_seen_at: now,
        occurrence_count: current.occurrence_count + 1,
        updated_at: now,
    };
    if current.status != STATUS_OPEN {
        update = update.set("status", STATUS_OPEN);
        update = update.set("resolved_at", Option::<&str>::None);
        update = update.set("resolved_by", Option::<&str>::None);
    }

    db::table("error_logs")
        .filter(col("id").eq(id.as_str()))
        .update(update)
        .await?;

    // The recorded snapshot is the one that was just written, not the earlier group's.
    let mut row = current;
    row.context = Some(occurrence.context.clone());
    row.occurrence_count += 1;
    row.last_seen_at = Some(now);
    row.r#type = occurrence.r#type.to_owned();
    row.level = occurrence.level.to_owned();
    row.exception_class = occurrence.exception_class.map(str::to_owned);
    row.message = occurrence.message.to_owned();
    row.file = occurrence.file.map(str::to_owned);
    row.line = occurrence.line;
    row.trace = occurrence.trace.map(str::to_owned);
    row.updated_at = Some(now);
    if row.status != STATUS_OPEN {
        row.status = STATUS_OPEN.to_owned();
        row.resolved_at = None;
        row.resolved_by = None;
        row.resolver = None;
    }

    Ok(row)
}

/// `list($filters, $limit)`: status, level, type, a `q` over three columns, and a day range.
pub async fn list(filters: &Filter, limit: u64) -> laravel::Result<Vec<ErrorLog>> {
    let mut query = db::table("error_logs")
        .select(COLUMNS.to_vec())
        .latest("last_seen_at")
        .latest("id");

    if let Some(status) = filters.status.as_deref().filter(|value| !value.is_empty()) {
        query = query.filter(col("status").eq(status));
    }
    if let Some(level) = filters.level.as_deref().filter(|value| !value.is_empty()) {
        query = query.filter(col("level").eq(level));
    }
    if let Some(kind) = filters.r#type.as_deref().filter(|value| !value.is_empty()) {
        query = query.filter(col("type").eq(kind));
    }
    if let Some(term) = filters.q.as_deref().filter(|value| !value.is_empty()) {
        let like = format!("%{term}%");
        query = query.filter(
            col("message").like(like.as_str())
                | col("exception_class").like(like.as_str())
                | col("file").like(like.as_str()),
        );
    }

    // `Carbon::parse($from)->startOfDay()` and `->endOfDay()`, on the boundary's own day.
    if let Some(from) = filters.from.as_deref().filter(|value| !value.is_empty()) {
        if let Some(start) = start_of_day(from) {
            query = query.filter(col("last_seen_at").ge(start));
        }
    }
    if let Some(to) = filters.to.as_deref().filter(|value| !value.is_empty()) {
        if let Some(end) = end_of_day(to) {
            query = query.filter(col("last_seen_at").le(end));
        }
    }

    let records: Vec<Record> = query.limit(limit).get().await?;

    with_resolvers(records).await
}

/// `findByIdOrFail($id)`: the row and its resolver, or PHP's `404 Data not found.` at the caller.
pub async fn find_or_fail(id: &str) -> laravel::Result<ErrorLog> {
    let record: Option<Record> = db::table("error_logs")
        .select(COLUMNS.to_vec())
        .filter(col("id").eq(id))
        .first()
        .await?;

    let record = record.ok_or_else(|| {
        core_platform::support::envelope::error_of(
            localization::get(localization::FALLBACK, "api/common.data_not_found"),
            404,
            None,
        )
    })?;

    let mut rows = with_resolvers(vec![record]).await?;

    rows.pop().ok_or_else(|| laravel::Error::msg("Data not found."))
}

/// `updateStatus($errorLog, $status, $resolvedBy)`.
pub async fn update_status(entry: &ErrorLog, status: &str, resolved_by: Option<&str>) -> laravel::Result<ErrorLog> {
    let now = core_platform::support::instant();

    let mut update = values! { status: status, updated_at: now };
    if status == STATUS_OPEN {
        update = update.set("resolved_at", Option::<&str>::None);
        update = update.set("resolved_by", Option::<&str>::None);
    } else {
        update = update.set("resolved_at", now);
        update = update.set("resolved_by", resolved_by);
    }

    db::table("error_logs")
        .filter(col("id").eq(entry.id.as_str()))
        .update(update)
        .await?;

    find_or_fail(&entry.id).await
}

/// `deleteOlderThan($days)`: rows whose `last_seen_at` predates the cut-off.
pub async fn delete_older_than(days: i64) -> laravel::Result<u64> {
    let cutoff = core_platform::support::unix_seconds(core_platform::support::instant()) - days.max(1) * 86_400;

    db::table("error_logs")
        .filter(col("last_seen_at").lt(cutoff))
        .delete()
        .await
}

/// The `json` column stores the document text. Binding the object would insert a JSON string
/// holding the escaped document.
fn context_value(occurrence: &Occurrence<'_>) -> String {
    match occurrence.context {
        Value::String(document) => document.clone(),
        document => db::Json(document).to_string(),
    }
}

/// The list filter set, after validation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub status: Option<String>,
    pub level: Option<String>,
    pub r#type: Option<String>,
    pub q: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// `Carbon::parse($value)->startOfDay()` as an instant, UTC.
fn start_of_day(value: &str) -> Option<Timestamp> {
    day_of(value)
}

/// `Carbon::parse($value)->endOfDay()`: the last second of that day.
fn end_of_day(value: &str) -> Option<Timestamp> {
    day_of(value).map(|start| start + std::time::Duration::from_secs(86_399))
}

fn day_of(value: &str) -> Option<Timestamp> {
    let trimmed = value.trim();
    let date = trimmed.split(['T', ' ']).next().unwrap_or(trimmed);
    let mut parts = date.split('-');
    let year: i16 = parts.next()?.parse().ok()?;
    let month: i8 = parts.next()?.parse().ok()?;
    let day: i8 = parts.next()?.parse().ok()?;

    Timestamp::strptime("%Y-%m-%dT%H:%M:%SZ", format!("{year:04}-{month:02}-{day:02}T00:00:00Z")).ok()
}

/// `with('resolver:id,name,email')`: one query for every distinct id in the page.
async fn with_resolvers(records: Vec<Record>) -> laravel::Result<Vec<ErrorLog>> {
    let mut entries: Vec<ErrorLog> = records.into_iter().map(ErrorLog::from).collect();

    let ids: Vec<String> = {
        let mut ids: Vec<String> = entries.iter().filter_map(|entry| entry.resolved_by.clone()).collect();
        ids.sort();
        ids.dedup();
        ids
    };

    if ids.is_empty() {
        return Ok(entries);
    }

    let resolvers: Vec<Resolver> = db::table("users")
        .select(["id", "name", "email"])
        .filter(col("id").is_in(ids))
        .get()
        .await?;

    for entry in &mut entries {
        entry.resolver = entry
            .resolved_by
            .as_ref()
            .and_then(|id| resolvers.iter().find(|resolver| &resolver.id == id))
            .cloned();
    }

    Ok(entries)
}

/// The `select *` shape.
#[derive(Debug)]
struct Record {
    id: String,
    fingerprint: String,
    r#type: String,
    level: String,
    exception_class: Option<String>,
    message: String,
    file: Option<String>,
    line: Option<i64>,
    trace: Option<String>,
    context: Option<Value>,
    occurrence_count: i64,
    first_seen_at: Option<Timestamp>,
    last_seen_at: Option<Timestamp>,
    status: String,
    resolved_at: Option<Timestamp>,
    resolved_by: Option<String>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl laravel::db::FromRow for Record {
    fn from_row(row: &laravel::db::Row) -> laravel::Result<Self> {
        Ok(Self {
            id: row.try_get("id")?,
            fingerprint: row.try_get("fingerprint")?,
            r#type: row.try_get("type")?,
            level: row.try_get("level")?,
            exception_class: row.try_get("exception_class")?,
            message: row.try_get("message")?,
            file: row.try_get("file")?,
            line: row.try_get("line")?,
            trace: row.try_get("trace")?,
            context: row.try_get("context")?,
            occurrence_count: row.try_get("occurrence_count")?,
            first_seen_at: row.try_get("first_seen_at")?,
            last_seen_at: row.try_get("last_seen_at")?,
            status: row.try_get("status")?,
            resolved_at: row.try_get("resolved_at")?,
            resolved_by: row.try_get("resolved_by")?,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }
}

impl laravel::db::FromRow for Resolver {
    fn from_row(row: &laravel::db::Row) -> laravel::Result<Self> {
        Ok(Self {
            id: row.try_get("id")?,
            name: row.try_get("name")?,
            email: row.try_get("email")?,
        })
    }
}

impl From<Record> for ErrorLog {
    fn from(record: Record) -> Self {
        Self {
            id: record.id,
            fingerprint: record.fingerprint,
            r#type: record.r#type,
            level: record.level,
            exception_class: record.exception_class,
            message: record.message,
            file: record.file,
            line: record.line,
            trace: record.trace,
            context: record.context,
            occurrence_count: record.occurrence_count,
            first_seen_at: record.first_seen_at,
            last_seen_at: record.last_seen_at,
            status: record.status,
            resolved_at: record.resolved_at,
            resolved_by: record.resolved_by,
            created_at: record.created_at,
            updated_at: record.updated_at,
            resolver: None,
        }
    }
}
