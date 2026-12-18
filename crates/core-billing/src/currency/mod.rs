//! `App\Domain\Currency`: the catalog, the settlement pointer, and the FX quote every checkout
//! converts through.
//!
//! | Rust | PHP |
//! | --- | --- |
//! | [`model`] | `Models\Currency`, `Models\ExchangeRateSnapshot` |
//! | [`exchange_rates`] | `Services\ExchangeRateService` |
//! | [`service`] | `Services\CurrencyAdminService` |
//! | [`requests`] | `UpdateCurrencyRequest` |
//! | [`resources`] | `CurrencyResource` |
//! | [`row_action`] | `Support\ListActions\CurrencyQueryRowActions` |
//! | [`events`] | `Events\CurrencyChanged` |

pub mod exchange_rates;
pub mod model;
pub mod requests;
pub mod resources;
pub mod row_action;
pub mod service;
