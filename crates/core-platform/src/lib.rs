use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

pub mod broadcasting;
pub mod domain;
pub mod encryption;
pub mod identity;
pub mod localization;
pub mod product;
pub mod settings;
pub mod support;

laravel::db::migrations!(fn migrations = "database/migrations");

/// The kernel provider — the Rust counterpart of `silverspoonmedia/platform`.
///
/// It owns the cross-domain contracts (`ApiResponder`, list pagination, settings,
/// encryption, domain access, product activations, broadcasting registrar) and the
/// Identity hub. Every other `core-*` crate depends on this crate; it never depends on them.
pub struct PlatformServiceProvider;

impl ServiceProvider for PlatformServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
    }
}
