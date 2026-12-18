//! `silverspoonmedia/notification`: in-app activity notifications and the bell.
//!
//! The domain is generic by design: `NotificationService::emit()` takes a type plus an audience
//! (roles = broadcast, users = personal) and persists the row; what the reader sees is a
//! localized template rendered at read time from the row's `data`. Visibility is one rule —
//! "holds one of the target roles, or is an explicit target" — and it lives in the repository.
//!
//! Readers are per-user rows in `activity_notification_reads`, so "unread" is an absence, not a
//! column; `mark_all_as_read()` inserts what is missing and reports how many it added.

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

pub mod audience;
pub mod events;
pub mod kind;
pub mod model;
pub mod repository;
pub mod requests;
pub mod resources;
pub mod row_action;
pub mod seed;
pub mod service;

laravel::db::migrations!(fn migrations = "database/migrations");

/// Notification provider — the Rust counterpart of `silverspoonmedia/notification`.
pub struct NotificationServiceProvider;

impl ServiceProvider for NotificationServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
    }
}
