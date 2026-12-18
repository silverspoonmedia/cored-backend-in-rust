//! `App\Domain\PaymentGateway\Enums`: the six string enums the channel, the route, the invoice,
//! and the subscription cast to.

/// `ChannelRoutingType`: how a channel walks its provider routes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelRoutingType {
    Single,
    Dual,
    QrisProxy,
}

impl ChannelRoutingType {
    pub const VALUES: [&str; 3] = ["single", "dual", "qris_proxy"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "single" => Some(Self::Single),
            "dual" => Some(Self::Dual),
            "qris_proxy" => Some(Self::QrisProxy),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Dual => "dual",
            Self::QrisProxy => "qris_proxy",
        }
    }

    fn from_policy(value: &str) -> Option<Self> {
        match value {
            "single" => Some(Self::Single),
            "dual" => Some(Self::Dual),
            _ => None,
        }
    }
}

/// `PaymentChannelKind`: what the buyer is actually paying with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentChannelKind {
    Qris,
    Va,
    Ewallet,
}

impl PaymentChannelKind {
    pub const VALUES: [&str; 3] = ["qris", "va", "ewallet"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "qris" => Some(Self::Qris),
            "va" => Some(Self::Va),
            "ewallet" => Some(Self::Ewallet),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Qris => "qris",
            Self::Va => "va",
            Self::Ewallet => "ewallet",
        }
    }
}

/// `PaymentRouteRole`: the member a route plays inside a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentRouteRole {
    Primary,
    Fallback,
    Only,
}

impl PaymentRouteRole {
    pub const VALUES: [&str; 3] = ["primary", "fallback", "only"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "primary" => Some(Self::Primary),
            "fallback" => Some(Self::Fallback),
            "only" => Some(Self::Only),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Fallback => "fallback",
            Self::Only => "only",
        }
    }

    /// `PaymentRouteSort::roleWeight()`: `only`/`primary` walk first, `fallback` second, and
    /// anything unrecognised (including a blank cast) sorts last.
    pub fn weight(self) -> i64 {
        match self {
            Self::Only | Self::Primary => 0,
            Self::Fallback => 1,
        }
    }
}

/// `PaymentRouteSort::roleWeight()` for a raw column string (`null` and `''` are `2`).
pub fn role_weight(value: Option<&str>) -> i64 {
    value.and_then(PaymentRouteRole::parse).map_or(2, PaymentRouteRole::weight)
}

/// `BillingCycle`: the gateway subscription's recurrence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BillingCycle {
    Daily,
    Weekly,
    Monthly,
    Quarterly,
    Yearly,
}

impl BillingCycle {
    pub const VALUES: [&str; 5] = ["daily", "weekly", "monthly", "quarterly", "yearly"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "daily" => Some(Self::Daily),
            "weekly" => Some(Self::Weekly),
            "monthly" => Some(Self::Monthly),
            "quarterly" => Some(Self::Quarterly),
            "yearly" => Some(Self::Yearly),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Quarterly => "quarterly",
            Self::Yearly => "yearly",
        }
    }
}

/// `SubscriptionStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubscriptionStatus {
    Trial,
    Active,
    Expired,
    Cancelled,
    Suspended,
}

impl SubscriptionStatus {
    pub const VALUES: [&str; 5] = ["trial", "active", "expired", "cancelled", "suspended"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "trial" => Some(Self::Trial),
            "active" => Some(Self::Active),
            "expired" => Some(Self::Expired),
            "cancelled" => Some(Self::Cancelled),
            "suspended" => Some(Self::Suspended),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trial => "trial",
            Self::Active => "active",
            Self::Expired => "expired",
            Self::Cancelled => "cancelled",
            Self::Suspended => "suspended",
        }
    }
}

/// `DisbursementStatus`: where the money sits after the customer paid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisbursementStatus {
    None,
    Eligible,
    Processing,
    Completed,
    Failed,
}

impl DisbursementStatus {
    pub const VALUES: [&str; 5] = ["none", "eligible", "processing", "completed", "failed"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "eligible" => Some(Self::Eligible),
            "processing" => Some(Self::Processing),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Eligible => "eligible",
            Self::Processing => "processing",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }
}

/// `ChannelPolicyDefinition::fromPolicyNode` casts `type` through this, and refuses anything
/// but `single`/`dual` — `qris_proxy` exists only on the stored row, never in the YAML.
pub(crate) fn routing_type_from_policy(value: &str) -> Option<ChannelRoutingType> {
    ChannelRoutingType::from_policy(value)
}
