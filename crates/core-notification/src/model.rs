//! `App\Domain\Notification\Models\ActivityNotification` and its table shape.
//!
//! One row per published notification, fanned out through three pivots: `roles` (a broadcast —
//! any current or future holder of the role sees it), `targetUsers` (a personal note), and
//! `readers` (`read_at`, which makes "unread" the absence of a row rather than a column).

use laravel::db::{self, FromRow, col, values};
use laravel::str;
use laravel::time::Timestamp;
use serde_json::Value;

use super::kind::NotificationType;

/// The columns a feed row reads, in the order PHP's `select *` returns them.
pub const COLUMNS: &[&str; 7] = &["id", "type", "data", "action_route", "action_params", "created_at", "updated_at"];

/// One `activity_notifications` row as the repository hands it on, with the viewer's `is_read`
/// already resolved and the audience loaded where a caller asked for it.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityNotification {
    pub id: String,
    pub r#type: String,
    pub data: Option<Value>,
    pub action_route: Option<String>,
    pub action_params: Option<Value>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    pub roles: Vec<String>,
    pub target_users: Vec<String>,
    pub is_read: bool,
}

impl ActivityNotification {
    /// `NotificationType::tryFrom($this->type)`.
    pub fn kind(&self) -> Option<NotificationType> {
        NotificationType::parse(&self.r#type)
    }

    /// The `data` object as message replacements, keyed `:name` the way the translator reads
    /// them. PHP keeps only string and numeric values; anything else would break `str_replace`.
    pub fn replacements(&self) -> Vec<(String, String)> {
        let Some(Value::Object(fields)) = &self.data else {
            return Vec::new();
        };

        fields
            .iter()
            .filter_map(|(key, value)| match value {
                Value::String(text) => Some((format!(":{key}"), text.clone())),
                Value::Number(number) => Some((format!(":{key}"), number.to_string())),
                _ => None,
            })
            .collect()
    }

    /// `action_params ?? []`, as the resource renders it.
    pub fn action_params(&self) -> Value {
        self.action_params.clone().unwrap_or_else(|| Value::Array(Vec::new()))
    }
}

/// `DB::transaction(fn () => create + sync both audiences)`.
pub async fn create(
    kind: NotificationType,
    data: &Value,
    action_route: Option<&str>,
    action_params: &Value,
    role_names: &[String],
    user_ids: &[String],
) -> laravel::Result<ActivityNotification> {
    let id = str::uuid7().to_string();
    let now = core_platform::support::instant();

    db::table("activity_notifications")
        .insert(values! {
            id: id.as_str(),
            "type": kind.value(),
            data: data,
            action_route: action_route,
            action_params: action_params,
            created_at: now,
            updated_at: now,
        })
        .await?;

    for role_id in resolve_role_ids(role_names).await? {
        db::table("activity_notification_roles")
            .insert(values! { notification_id: id.as_str(), role_id: role_id.as_str() })
            .await?;
    }

    let mut targeted = user_ids.to_vec();
    targeted.sort();
    targeted.dedup();
    for user_id in &targeted {
        db::table("activity_notification_users")
            .insert(values! { notification_id: id.as_str(), user_id: user_id.as_str() })
            .await?;
    }

    read(&id).await
}

/// Read one row, audience included, refusing `404 Resource not found.` when the id is not a row.
pub async fn read(id: &str) -> laravel::Result<ActivityNotification> {
    let record: Option<Record> = db::table("activity_notifications")
        .select(COLUMNS.to_vec())
        .filter(col("id").eq(id))
        .first()
        .await?;

    let record = record.ok_or_else(|| laravel::Error::msg("Resource not found."))?;
    let mut notification = record.into_notification();
    notification.roles = pivot_ids("activity_notification_roles", "role_id", id).await?;
    notification.target_users = pivot_ids("activity_notification_users", "user_id", id).await?;

    Ok(notification)
}

/// `listForViewer()`: visible rows, newest first, capped at `limit`, each with `is_read`.
pub async fn list_for_viewer(viewer: &Viewer, limit: u64) -> laravel::Result<Vec<ActivityNotification>> {
    let visible = visible_ids(viewer).await?;
    if visible.is_empty() {
        return Ok(Vec::new());
    }

    let records: Vec<Record> = db::table("activity_notifications")
        .select(COLUMNS.to_vec())
        .filter(col("id").is_in(visible))
        .latest("created_at")
        .limit(limit)
        .get()
        .await?;

    let mut out = Vec::with_capacity(records.len());
    for record in records {
        let mut notification = record.into_notification();
        notification.is_read = is_read(&notification.id, &viewer.id).await?;
        out.push(notification);
    }

    Ok(out)
}

/// `unreadCountForViewer()`.
pub async fn unread_count_for_viewer(viewer: &Viewer) -> laravel::Result<i64> {
    let visible = visible_ids(viewer).await?;
    if visible.is_empty() {
        return Ok(0);
    }

    let read: Vec<String> = db::table("activity_notification_reads")
        .select(["notification_id"])
        .filter(col("user_id").eq(viewer.id.as_str()))
        .filter(col("notification_id").is_in(visible.clone()))
        .pluck("notification_id")
        .await?;

    Ok((visible.len() - read.len()) as i64)
}

/// `isVisibleTo()`: role overlap or an explicit target — the same rule `scopeVisibleTo` encodes.
pub async fn is_visible_to(notification: &ActivityNotification, viewer: &Viewer) -> laravel::Result<bool> {
    let roles = viewer_role_ids(viewer).await?;

    if notification.roles.iter().any(|role| roles.contains(role)) {
        return Ok(true);
    }

    Ok(notification.target_users.iter().any(|user| user == &viewer.id))
}

/// `markAsRead()`: `syncWithoutDetaching([$viewer->id => ['read_at' => now()]])`, idempotent.
pub async fn mark_as_read(notification_id: &str, viewer_id: &str) -> laravel::Result<()> {
    if is_read(notification_id, viewer_id).await? {
        return Ok(());
    }

    db::table("activity_notification_reads")
        .insert(values! {
            notification_id: notification_id,
            user_id: viewer_id,
            read_at: core_platform::support::instant(),
        })
        .await?;

    Ok(())
}

/// `markAllAsRead()`: insert a read row for every unread visible notification, returning the count.
pub async fn mark_all_as_read(viewer: &Viewer) -> laravel::Result<i64> {
    let visible = visible_ids(viewer).await?;
    if visible.is_empty() {
        return Ok(0);
    }

    let read: Vec<String> = db::table("activity_notification_reads")
        .select(["notification_id"])
        .filter(col("user_id").eq(viewer.id.as_str()))
        .filter(col("notification_id").is_in(visible.clone()))
        .pluck("notification_id")
        .await?;

    let now = core_platform::support::instant();
    let mut marked = 0;
    for id in visible.iter().filter(|id| !read.contains(id)) {
        db::table("activity_notification_reads")
            .insert(values! { notification_id: id.as_str(), user_id: viewer.id.as_str(), read_at: now })
            .await?;
        marked += 1;
    }

    Ok(marked)
}

/// `recipientUserIds()`: role holders plus explicit targets, deduplicated.
pub async fn recipient_user_ids(notification: &ActivityNotification) -> laravel::Result<Vec<String>> {
    let mut ids: Vec<String> = Vec::new();

    if !notification.roles.is_empty() {
        let holders: Vec<String> = db::table("model_has_roles")
            .select(["model_id"])
            .filter(col("role_id").is_in(notification.roles.clone()))
            .pluck("model_id")
            .await?;
        ids.extend(holders);
    }

    ids.extend(notification.target_users.iter().cloned());
    ids.sort();
    ids.dedup();

    Ok(ids)
}

/// The authenticated viewer the feed is scoped to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer {
    pub id: String,
}

impl Viewer {
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into() }
    }
}

/// `scopeVisibleTo()`: the ids whose audience the viewer is in — role overlap OR direct target.
async fn visible_ids(viewer: &Viewer) -> laravel::Result<Vec<String>> {
    let roles = viewer_role_ids(viewer).await?;
    let mut ids: Vec<String> = Vec::new();

    if !roles.is_empty() {
        let by_role: Vec<String> = db::table("activity_notification_roles")
            .select(["notification_id"])
            .filter(col("role_id").is_in(roles))
            .pluck("notification_id")
            .await?;
        ids.extend(by_role);
    }

    let by_user: Vec<String> = db::table("activity_notification_users")
        .select(["notification_id"])
        .filter(col("user_id").eq(viewer.id.as_str()))
        .pluck("notification_id")
        .await?;
    ids.extend(by_user);

    ids.sort();
    ids.dedup();

    Ok(ids)
}

/// `viewerRoleIds()`: every role the viewer holds.
async fn viewer_role_ids(viewer: &Viewer) -> laravel::Result<Vec<String>> {
    db::table("model_has_roles")
        .select(["role_id"])
        .filter(col("model_id").eq(viewer.id.as_str()))
        .pluck("role_id")
        .await
}

/// `resolveRoleIds()`: a mixed list of role ids or names, on the `api` guard.
async fn resolve_role_ids(ids_or_names: &[String]) -> laravel::Result<Vec<String>> {
    if ids_or_names.is_empty() {
        return Ok(Vec::new());
    }

    let list = ids_or_names.to_vec();
    db::table("roles")
        .select(["id"])
        .filter(col("guard_name").eq(core_platform::identity::GUARD))
        .filter(col("id").is_in(list.clone()) | col("name").is_in(list))
        .pluck("id")
        .await
}

async fn pivot_ids(table: &str, column: &str, notification_id: &str) -> laravel::Result<Vec<String>> {
    db::table(table)
        .select([column])
        .filter(col("notification_id").eq(notification_id))
        .pluck(column)
        .await
}

async fn is_read(notification_id: &str, viewer_id: &str) -> laravel::Result<bool> {
    db::table("activity_notification_reads")
        .select(["notification_id"])
        .filter(col("notification_id").eq(notification_id) & col("user_id").eq(viewer_id))
        .exists()
        .await
}

/// The `select *` shape.
#[derive(Debug, FromRow)]
struct Record {
    id: String,
    #[db(rename = "type")]
    r#type: String,
    #[db(json)]
    data: Option<Value>,
    action_route: Option<String>,
    #[db(json)]
    action_params: Option<Value>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl Record {
    fn into_notification(self) -> ActivityNotification {
        ActivityNotification {
            id: self.id,
            r#type: self.r#type,
            data: self.data,
            action_route: self.action_route,
            action_params: self.action_params,
            created_at: self.created_at,
            updated_at: self.updated_at,
            roles: Vec::new(),
            target_users: Vec::new(),
            is_read: false,
        }
    }
}
