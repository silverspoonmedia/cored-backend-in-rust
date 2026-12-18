//! `App\Domain\ActivityLog\Repositories\Eloquent\ActivityLogRepository`: the filtered trail.
//!
//! Spatie's query transform per filter (`inLog`, `forEvent`, a `subject_type`/`subject_id`
//! pair), each one opt-in. The `subject` **alias** (`user`, `menu`) is resolved to its morph
//! class before the query runs, which is what `SubjectTypeResolver` is for; the alias set comes
//! from the registries PHP keeps in the kernel, so this crate never imports a sibling domain.

use laravel::db::{self, col};

use core_platform::localization;
use core_platform::support::envelope;

use super::activity::{self, Activity, USER_MORPH};
use super::subject::SubjectAliases;

/// One list request: what the caller asked for, already validated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityFilters {
    pub log_name: Option<String>,
    pub subject: Option<String>,
    pub subject_id: Option<String>,
    pub event: Option<String>,
}

/// `ActivityLogService::list($filters, $limit)`.
///
/// A `subject` alias without a `subject_id` is ignored, exactly as PHP's
/// `if (! empty(...) && ! empty(...))` guard reads: the filter simply does not narrow.
pub async fn list(filters: &ActivityFilters, limit: u64) -> laravel::Result<Vec<Activity>> {
    let mut query = db::table("activity_log").select(activity::COLUMNS.to_vec());

    if let Some(log_name) = filter(&filters.log_name) {
        query = query.filter(col("log_name").eq(log_name));
    }

    let subject_id = filter(&filters.subject_id);
    if let (Some(alias), Some(subject_id)) = (filter(&filters.subject), subject_id) {
        if let Some(morph) = SubjectAliases::resolve(&alias) {
            query = query.filter(col("subject_type").eq(morph) & col("subject_id").eq(subject_id));
        }
    }

    if let Some(event) = filter(&filters.event) {
        query = query.filter(col("event").eq(event));
    }

    let records: Vec<activity::Record> = query.latest("created_at").latest("id").limit(limit).get().await?;

    Ok(records.into_iter().map(Activity::from).collect())
}

/// `listForSubject($user, $limit)`: one subject's trail, newest first.
pub async fn list_for_subject(subject_id: &str, limit: u64) -> laravel::Result<Vec<Activity>> {
    activity::list_for_subject(USER_MORPH, subject_id, limit).await
}

/// `?subject=` must name an alias the resolver knows, or PHP's 422 names it.
pub fn reject_unknown_alias(alias: Option<&str>, locale: &str) -> Option<laravel::http::Response> {
    let alias = alias?;
    if SubjectAliases::resolve(alias).is_some() {
        return None;
    }

    Some(
        core_platform::identity::requests::FieldErrors::from_pairs(vec![(
            "subject".to_owned(),
            vec![localization::get(locale, "validation.in")],
        )])
        .into_response(locale),
    )
}

/// The list an unknown activity id answers: PHP's `404 Data not found.`.
pub fn not_found() -> laravel::Error {
    envelope::error_of(
        localization::get(localization::FALLBACK, "api/common.data_not_found"),
        404,
        None,
    )
}

/// An empty query value is "not set", as `empty()` reads it.
fn filter(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}

/// The filter set from a validated query object.
pub fn filters_from(query: &serde_json::Value) -> ActivityFilters {
    let text = |name: &str| query.get(name).and_then(|value| match value {
        serde_json::Value::String(text) => Some(text.clone()),
        _ => None,
    });

    ActivityFilters {
        log_name: text("log_name"),
        subject: text("subject"),
        subject_id: text("subject_id"),
        event: text("event"),
    }
}
