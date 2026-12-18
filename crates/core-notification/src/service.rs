//! `Services\NotificationService`: emit, read, and mark read — the one place the visibility
//! rule lives.
//!
//! `emit()` takes a type plus its audience: roles (a broadcast) and/or users (a personal
//! note). `broadcast_to_roles()` and `send_to_users()` are readable wrappers over it. A role
//! list left `None` means "the type's audience", which is the stored setting when an admin has
//! saved one and the enum default before that. Passing `[]` explicitly is a user-only note.

use laravel::config::broadcasting::Broadcasting;
use serde_json::Value;

use core_platform::broadcasting::connection::uses_realtime_notifications;

use super::events::UserActivityNotificationReceived;
use super::kind::NotificationType;
use super::model::{self, ActivityNotification, Viewer};
use super::repository::DatabaseTypeSettingStore;

/// `NotificationService`.
pub struct NotificationService {
    settings: DatabaseTypeSettingStore,
    broadcasting: Broadcasting,
    delivery: Option<String>,
}

impl NotificationService {
    /// Bound to the host's broadcast config and the stored `platform.notifications.delivery`.
    pub fn new(broadcasting: Broadcasting, delivery: Option<String>) -> Self {
        Self { settings: DatabaseTypeSettingStore, broadcasting, delivery }
    }

    /// `emit()`: resolve the audience, persist, then ping whoever can see it.
    pub async fn emit(
        &self,
        kind: NotificationType,
        data: &Value,
        roles: Option<&[String]>,
        users: &[String],
        action_route: Option<&str>,
        action_params: &Value,
    ) -> laravel::Result<ActivityNotification> {
        let audience = self.settings.resolve_audience(kind, data, roles, users).await?;

        let notification = model::create(
            kind,
            data,
            action_route,
            action_params,
            &audience.roles,
            &audience.users,
        )
        .await?;

        self.push_realtime(&notification).await?;

        Ok(notification)
    }

    /// `broadcastToRoles()`: a role-targeted note, personal list empty.
    pub async fn broadcast_to_roles(
        &self,
        kind: NotificationType,
        data: &Value,
        roles: Option<&[String]>,
        action_route: Option<&str>,
        action_params: &Value,
    ) -> laravel::Result<ActivityNotification> {
        self.emit(kind, data, roles, &[], action_route, action_params).await
    }

    /// `sendToUsers()`: a personal note — empty roles, never the type's defaults.
    pub async fn send_to_users(
        &self,
        kind: NotificationType,
        users: &[String],
        data: &Value,
        action_route: Option<&str>,
        action_params: &Value,
    ) -> laravel::Result<ActivityNotification> {
        self.emit(kind, data, Some(&[]), users, action_route, action_params).await
    }

    /// `listForViewer()`.
    pub async fn list_for_viewer(&self, viewer: &Viewer, limit: u64) -> laravel::Result<Vec<ActivityNotification>> {
        model::list_for_viewer(viewer, limit).await
    }

    /// `unreadCount()`.
    pub async fn unread_count(&self, viewer: &Viewer) -> laravel::Result<i64> {
        model::unread_count_for_viewer(viewer).await
    }

    /// `isVisibleTo()`.
    pub async fn is_visible_to(&self, notification: &ActivityNotification, viewer: &Viewer) -> laravel::Result<bool> {
        model::is_visible_to(notification, viewer).await
    }

    /// `markAsRead()`.
    pub async fn mark_as_read(&self, notification: &ActivityNotification, viewer: &Viewer) -> laravel::Result<()> {
        model::mark_as_read(&notification.id, &viewer.id).await
    }

    /// `markAllAsRead()`: how many rows newly became read.
    pub async fn mark_all_as_read(&self, viewer: &Viewer) -> laravel::Result<i64> {
        model::mark_all_as_read(viewer).await
    }

    /// `pushRealtimeToRecipients()`: only when the bell is in realtime *and* a driver exists;
    /// a host without websockets must still publish the notification.
    async fn push_realtime(&self, notification: &ActivityNotification) -> laravel::Result<()> {
        if !uses_realtime_notifications(&self.broadcasting, self.delivery.as_deref()) {
            return Ok(());
        }

        let Some(kind) = notification.kind() else {
            return Ok(());
        };

        for user_id in model::recipient_user_ids(notification).await? {
            let unread = model::unread_count_for_viewer(&Viewer::new(user_id.clone())).await?;

            UserActivityNotificationReceived::new(user_id, kind, unread)
                .dispatch()
                .await?;
        }

        Ok(())
    }
}
