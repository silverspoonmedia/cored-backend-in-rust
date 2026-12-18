//! `App\Domain\PaymentGateway`: the routing policy, the channels and their fee routes,
//! invoices, the gateway subscriptions, and the two providers (Midtrans, iPaymu) that turn an
//! invoice into money.
//!
//! | Rust | PHP |
//! | --- | --- |
//! | [`enums`] | `Enums\{ChannelRoutingType,PaymentChannelKind,PaymentRouteRole,BillingCycle,SubscriptionStatus,DisbursementStatus}` |
//! | [`routing`] | `Support\Routing\{RoutingPolicyLoader,RoutingPolicyValidator,RoutingPolicy,ChannelPolicyDefinition,RoutePolicyDefinition,FeePolicyDefinition,VaBankCatalog,PaymentRouteSort,PaymentChannelFeeCalculator}` |
//! | [`model`] | `Models\{PaymentGateway,PaymentChannel,PaymentChannelRoute,PaymentChannelRouteSnapshot,Invoice,Subscription}` |
//! | [`materializer`] | `Support\Routing\PaymentRouteMaterializer` |
//! | [`channels`] | `Services\{PaymentChannelService,Payment\PaymentChannelResolver,Payment\InvoiceChannelFeeService}` and their requests/resources |
//! | [`subscriptions`] | `Services\SubscriptionService`, `Support\ListActions\SubscriptionQueryRowActions`, and their requests/resources |

pub mod enums;
pub mod gateways;
pub mod invoices;
pub mod materializer;
pub mod model;
pub mod realtime;
pub mod routing;
pub mod seed;
pub mod channels;
pub mod subscriptions;

/// The policy file the PHP consumer install ships, resolved from this crate's own resources.
pub fn default_policy_path() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("routing")
        .join("price.yaml")
}
