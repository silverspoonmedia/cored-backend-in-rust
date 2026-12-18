//! `silverspoonmedia/audit`: the two operational domains, ActivityLog and ErrorLog.
//!
//! They share a package but not a table, a permission, or a reader:
//!
//! - **ActivityLog** — an append-only trail (`activity_log`, Spatie's shape). Writers are the
//!   auth recorders and the envelope-decrypt recorder ([`support`]); readers are the admin list,
//!   one row, and a subject's history. Nothing in this crate updates or deletes a trail row.
//! - **ErrorLog** — grouped application failures (`error_logs`). The recorder merges an
//!   occurrence into the row its fingerprint names, re-opening a closed group; the admin list
//!   filters by status, level, type, a search term, and a day range, and one action moves a
//!   group through `open` / `resolved` / `ignored`.
//!
//! Both list endpoints answer through `core_platform`'s list envelope: `display_mode=table`
//! returns every row with its `actions`, anything else paginates.

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

pub mod activity;
pub mod error;
pub mod error_support;
pub mod events;
pub mod repository;
pub mod requests;
pub mod resources;
pub mod row_action;
pub mod subject;
pub mod support;

laravel::db::migrations!(fn migrations = "database/migrations");

/// Audit provider — the Rust counterpart of `silverspoonmedia/audit`.
pub struct AuditServiceProvider;

impl ServiceProvider for AuditServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
    }
}
