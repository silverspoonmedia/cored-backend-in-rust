//! `App\Domain\Service`: the sellable catalog, the purchase record, the entitlement ledger,
//! and the checkout math a main-plan change quotes with.
//!
//! | Rust | PHP |
//! | --- | --- |
//! | [`enums`] | `Enums\{PlanKind,BillingInterval,ServiceStatus,EntitlementStatus,PurchaseStatus,PurchaseChangeType}` |
//! | [`model`] | `Models\{Service,ServicePrice,ServicePurchase,ServiceEntitlement}` |
//! | `catalog` | `Services\ServiceCatalogService` |
//! | `quote` | `Support\PlanChangeQuote`, `Services\MainPlanChangeCalculator` |
//! | `entitlements` | `Services\ServiceEntitlementService` |
//! | `checkout` | `Services\ServiceCheckoutService` |
//! | `fulfillment` | `Support\Billing\{BillingClock,FulfillmentRegistry,…}` + `Services\ServiceFulfillmentService` |
//! | `requests` | `Http\Requests\*` |
//! | `resources` | `Http\Resources\*` |
//! | `row_action` | `Support\ListActions\ServiceQueryRowActions` |

pub mod catalog;
pub mod checkout;
pub mod enums;
pub mod entitlements;
pub mod events;
pub mod fulfillment;
pub mod fulfillment_service;
pub mod invoices;
pub mod ledger;
pub mod model;
pub mod policy;
pub mod quote;
pub mod requests;
pub mod resources;
pub mod row_action;

