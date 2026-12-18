//! `silverspoonmedia/billing`: three domains that only meet at checkout.
//!
//! - **Currency** — the ISO-4217 catalog, the single settlement pointer, and the Frankfurter
//!   quote every cross-currency amount is converted through.
//! - **Service** — the sellable catalog, the purchase record, the entitlement ledger, and the
//!   main-plan change math a checkout quotes with.
//! - **PaymentGateway** — the routing policy, the channels and their fee routes, invoices, and
//!   the two providers (Midtrans, iPaymu) that turn an invoice into money.
//!
//! The crate answers `app`'s handlers; nothing here reads an HTTP request.

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

pub mod currency;
pub mod events;
pub mod payment_gateway;
pub mod service;

laravel::db::migrations!(fn migrations = "database/migrations");

/// Billing provider — the Rust counterpart of `silverspoonmedia/billing`.
pub struct BillingServiceProvider;

impl ServiceProvider for BillingServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
    }
}
