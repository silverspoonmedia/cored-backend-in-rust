use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

pub mod database;
pub mod errors;
pub mod events;
pub mod filter;
pub mod layout;
pub mod lookup;
pub mod model;
pub mod repository;
pub mod requests;
pub mod resources;
pub mod seed;
pub mod service;
pub mod store;

laravel::db::migrations!(fn migrations = "database/migrations");

/// Navigation provider — the Rust counterpart of `silverspoonmedia/navigation`.
pub struct NavigationServiceProvider;

impl ServiceProvider for NavigationServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
    }
}
