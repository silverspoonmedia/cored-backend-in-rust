//! `App\Domain\PaymentGateway`: the buyer-facing channel list, its admin view with the gateway
//! routes each channel walks, and the two switches the admin screen flips.
//!
//! | Rust | PHP |
//! | --- | --- |
//! | [`requests`] | `Http\Requests\{IndexPaymentChannelRequest,UpdatePaymentChannelRequest,UpdatePaymentChannelRouteRequest}` |
//! | [`resources`] | `Http\Resources\{PaymentChannelResource,PaymentChannelRouteResource}` |
//! | [`resolver`] | `Services\Payment\{PaymentChannelResolver,PaymentGatewayCredentialChecker}` |
//! | [`fee_service`] | `Services\Payment\InvoiceChannelFeeService::{quoteForChannel,feeBasisFromRoute}` |
//! | [`service`] | `Services\PaymentChannelService` |

pub mod fee_service;
pub mod requests;
pub mod resolver;
pub mod resources;
pub mod service;

use crate::payment_gateway::model::{PaymentChannel, PaymentChannelRoute, PaymentGateway};

/// One channel with the gateway each of its routes points at, which is the pair both the admin
/// list and the resolver read.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelRow {
    pub channel: PaymentChannel,
    pub routes: Vec<RouteRow>,
}

/// One route and its gateway: `routes.paymentGateway` in PHP.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteRow {
    pub route: PaymentChannelRoute,
    pub gateway: Option<PaymentGateway>,
}

/// The provider credentials `PaymentGatewayCredentialChecker::isConfigured()` reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GatewayCredentials {
    pub midtrans_server_key: Option<String>,
    pub ipaymu_api_key: Option<String>,
    pub ipaymu_va: Option<String>,
}

impl GatewayCredentials {
    /// `isConfigured($gateway)`: a midtrans server key, an iPaymu api key **and** VA, nothing
    /// else — a gateway name the checker does not know is never configured.
    pub fn is_configured(&self, name: &str) -> bool {
        match name {
            "midtrans" => filled(&self.midtrans_server_key),
            "ipaymu" => filled(&self.ipaymu_api_key) && filled(&self.ipaymu_va),
            _ => false,
        }
    }
}

fn filled(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|value| !value.trim().is_empty())
}
