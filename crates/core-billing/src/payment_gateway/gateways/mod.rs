//! `App\Domain\PaymentGateway`: the PaymentGateway admin CRUD surface (`/api/v1/payment-gateways`),
//! its request rules, its resource, its list row actions, and its service.
//!
//! | Rust | PHP |
//! | --- | --- |
//! | [`requests`] | `Http\Requests\{IndexPaymentGatewayRequest,StorePaymentGatewayRequest,UpdatePaymentGatewayRequest}` |
//! | [`resources`] | `Http\Resources\PaymentGatewayResource` |
//! | [`row_action`] | `Support\ListActions\PaymentGatewayQueryRowActions` |
//! | [`service`] | `Services\PaymentGatewayService` |

pub mod requests;
pub mod resources;
pub mod row_action;
pub mod service;
