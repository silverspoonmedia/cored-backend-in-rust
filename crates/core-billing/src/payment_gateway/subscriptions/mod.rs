//! `App\Domain\PaymentGateway`: the gateway subscription mirror, its list, the single-row read,
//! and the create/update/delete writes that keep a pending invoice beside every subscription.
//!
//! | Rust | PHP |
//! | --- | --- |
//! | [`requests`] | `Http\Requests\{IndexSubscriptionRequest,StoreSubscriptionRequest,UpdateSubscriptionRequest}` |
//! | [`resources`] | `Http\Resources\SubscriptionResource` |
//! | [`row_action`] | `Support\ListActions\SubscriptionQueryRowActions` |
//! | [`service`] | `Services\SubscriptionService` |

pub mod requests;
pub mod resources;
pub mod row_action;
pub mod service;
