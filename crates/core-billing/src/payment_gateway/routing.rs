//! `App\Domain\PaymentGateway\Support\Routing`: the YAML routing policy, its validator, the
//! VA bank catalog, and the two fee calculators the channel screen and checkout read.
//!
//! The YAML is the source of truth: `PaymentRouteMaterializer` walks it into
//! `payment_channels` / `payment_channel_routes`, and every fee shown to a buyer is one of
//! these definitions.

use std::collections::BTreeMap;
use std::path::Path;

use crate::payment_gateway::enums::{routing_type_from_policy, ChannelRoutingType, PaymentRouteRole};

/// The only gateway keys the policy may name.
const ALLOWED_GATEWAYS: [&str; 2] = ["midtrans", "ipaymu"];

/// `FeePolicyDefinition`: a flat rupiah amount **or** a percentage, never both.
#[derive(Debug, Clone, PartialEq)]
pub struct FeePolicy {
    pub flat_idr: Option<i64>,
    pub percent: Option<f64>,
    pub vat_inclusive: bool,
}

impl FeePolicy {
    /// `fromMixed($fee, $vatInclusive)`.
    pub fn from_mixed(fee: &serde_yaml::Value, vat_inclusive: bool) -> Result<Self, PolicyError> {
        match fee {
            serde_yaml::Value::Number(number) => {
                if let Some(flat) = number.as_i64() {
                    return Ok(Self::flat(flat, vat_inclusive));
                }
                if let Some(value) = number.as_f64() {
                    if value.floor() == value {
                        return Ok(Self::flat(value as i64, vat_inclusive));
                    }
                }

                Err(PolicyError::Fee)
            }
            serde_yaml::Value::String(text) => Self::from_percent_text(text, vat_inclusive).ok_or(PolicyError::Fee),
            _ => Err(PolicyError::Fee),
        }
    }

    /// The `^(\d+(?:\.\d+)?)\s*%$` branch of `fromMixed`, over a trimmed value.
    fn from_percent_text(text: &str, vat_inclusive: bool) -> Option<Self> {
        let trimmed = text.trim();
        let number = trimmed.strip_suffix('%')?.trim_end();

        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return None;
        }

        let mut parts = number.split('.');
        let whole = parts.next()?;
        if whole.is_empty() || !whole.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        if let Some(fraction) = parts.next() {
            if fraction.is_empty() || !fraction.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
        }
        if parts.next().is_some() {
            return None;
        }

        let percent = number.parse().ok()?;

        Some(Self {
            flat_idr: None,
            percent: Some(percent),
            vat_inclusive,
        })
    }

    fn flat(flat_idr: i64, vat_inclusive: bool) -> Self {
        Self {
            flat_idr: Some(flat_idr),
            percent: None,
            vat_inclusive,
        }
    }

    /// `isFlat()`.
    pub fn is_flat(&self) -> bool {
        self.flat_idr.is_some()
    }

    /// `isPercent()`.
    pub fn is_percent(&self) -> bool {
        self.percent.is_some()
    }

    /// `PaymentChannelFeeCalculator::estimateFromPolicy()`.
    pub fn estimate(&self, subtotal: f64, currency: &str) -> f64 {
        if let Some(flat) = self.flat_idr {
            return round_money(flat as f64, currency);
        }

        if let Some(percent) = self.percent {
            return round_money(subtotal * (percent / 100.0), currency);
        }

        0.0
    }
}

/// `RoutePolicyDefinition`: one provider path inside a channel.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutePolicy {
    pub gateway: String,
    pub settlement_days: i32,
    pub fee: FeePolicy,
    pub role: PaymentRouteRole,
    pub provider_payment_type: Option<String>,
    pub provider_payment_channel: Option<String>,
    pub policy_tag: Option<String>,
}

impl RoutePolicy {
    /// `fromPolicyNode($node, $role, $vatInclusive, $policyTag)`.
    pub fn from_policy_node(
        node: &serde_yaml::Mapping,
        role: PaymentRouteRole,
        vat_inclusive: bool,
        policy_tag: Option<&str>,
    ) -> Result<Self, PolicyError> {
        let gateway = node
            .get("pg")
            .and_then(serde_yaml::Value::as_str)
            .ok_or(PolicyError::Message("Route policy node requires string pg.".to_owned()))?
            .to_lowercase();

        let settlement = node
            .get("settlement")
            .and_then(serde_yaml::Value::as_str)
            .ok_or(PolicyError::Message(
                "Route policy node requires settlement like H+2.".to_owned(),
            ))?;

        let fee = node
            .get("fee")
            .ok_or(PolicyError::Message("Route policy node requires fee.".to_owned()))?;

        Ok(Self {
            gateway,
            settlement_days: parse_settlement_days(settlement).map_err(|message| PolicyError::Message(message))?,
            fee: FeePolicy::from_mixed(fee, vat_inclusive).map_err(|_| {
                PolicyError::Message(
                    "Fee must be a flat IDR integer or a percentage string like \"0.7%\".".to_owned(),
                )
            })?,
            role,
            provider_payment_type: None,
            provider_payment_channel: None,
            policy_tag: policy_tag.map(str::to_owned),
        })
    }
}

/// `RoutePolicyDefinition::parseSettlementDays()`: `H+{n}`, else a policy error.
pub fn parse_settlement_days(settlement: &str) -> Result<i32, String> {
    let trimmed = settlement.trim();
    let Some(days) = trimmed
        .strip_prefix("H+")
        .or_else(|| trimmed.strip_prefix("h+"))
    else {
        return Err(format!("Invalid settlement tier: {settlement}"));
    };

    if days.is_empty() || !days.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("Invalid settlement tier: {settlement}"));
    }

    days.parse()
        .map_err(|_| format!("Invalid settlement tier: {settlement}"))
}

/// `ChannelPolicyDefinition`: one YAML `channels` entry, parsed.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelPolicy {
    pub key: String,
    pub routing_type: ChannelRoutingType,
    pub routes: Vec<RoutePolicy>,
    pub cheap_alt_code: Option<String>,
    /// bank slug → gateway name (`strtolower`), for a dual channel's per-bank override.
    pub single_overrides: BTreeMap<String, String>,
    pub avoid_tags: Vec<String>,
    pub qris_proxy_primary: Option<String>,
    pub shared_fee: Option<FeePolicy>,
}

impl ChannelPolicy {
    /// `fromPolicyNode($key, $node)`.
    pub fn from_policy_node(key: &str, node: &serde_yaml::Mapping) -> Result<Self, PolicyError> {
        let type_raw = node
            .get("type")
            .and_then(serde_yaml::Value::as_str)
            .ok_or_else(|| PolicyError::Message(format!("Channel {key} requires type.")))?;

        let routing_type = routing_type_from_policy(type_raw)
            .ok_or_else(|| PolicyError::Message(format!("Channel {key} has invalid type: {type_raw}")))?;

        let cheap_alt_code = node
            .get("cheap_alt")
            .and_then(serde_yaml::Value::as_str)
            .map(str::to_owned);
        let avoid_tags = string_list(node.get("avoid"));
        let single_overrides = string_map(node.get("single_overrides"));

        if key == "linkaja" {
            return Self::linkaja_from_node(key, node, avoid_tags);
        }

        if routing_type == ChannelRoutingType::Single {
            return Self::single_from_node(key, node, cheap_alt_code);
        }

        Self::dual_from_node(key, node, cheap_alt_code, single_overrides, avoid_tags)
    }

    fn single_from_node(key: &str, node: &serde_yaml::Mapping, cheap_alt_code: Option<String>) -> Result<Self, PolicyError> {
        let gateway = node
            .get("pg")
            .and_then(serde_yaml::Value::as_str)
            .ok_or_else(|| PolicyError::Message(format!("Single channel {key} requires pg.")))?
            .to_lowercase();

        let vat_inclusive = key == "qris" && gateway == "midtrans";
        let settlement = node
            .get("settlement")
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or("H+2");
        let fee = node
            .get("fee")
            .ok_or_else(|| PolicyError::Message(format!("Channel {key} requires fee.")))?;

        let route = RoutePolicy {
            gateway,
            settlement_days: parse_settlement_days(settlement).map_err(PolicyError::Message)?,
            fee: FeePolicy::from_mixed(fee, vat_inclusive)?,
            role: PaymentRouteRole::Only,
            provider_payment_type: None,
            provider_payment_channel: None,
            policy_tag: None,
        };

        Ok(Self {
            key: key.to_owned(),
            routing_type: ChannelRoutingType::Single,
            routes: vec![route],
            cheap_alt_code,
            single_overrides: BTreeMap::new(),
            avoid_tags: Vec::new(),
            qris_proxy_primary: None,
            shared_fee: None,
        })
    }

    fn dual_from_node(
        key: &str,
        node: &serde_yaml::Mapping,
        cheap_alt_code: Option<String>,
        single_overrides: BTreeMap<String, String>,
        avoid_tags: Vec<String>,
    ) -> Result<Self, PolicyError> {
        let mut routes = Vec::new();

        if let Some(serde_yaml::Value::Mapping(primary)) = node.get("primary") {
            let vat_inclusive = key == "qris"
                && primary
                    .get("pg")
                    .and_then(serde_yaml::Value::as_str)
                    .is_some_and(|pg| pg.to_lowercase() == "midtrans");
            routes.push(RoutePolicy::from_policy_node(primary, PaymentRouteRole::Primary, vat_inclusive, None)?);
        }

        if let Some(serde_yaml::Value::Mapping(fallback)) = node.get("fallback") {
            let policy_tag = (key == "qris"
                && fallback
                    .get("pg")
                    .and_then(serde_yaml::Value::as_str)
                    .is_some_and(|pg| pg.to_lowercase() == "ipaymu"))
            .then_some("ipaymu_h2");

            routes.push(RoutePolicy::from_policy_node(fallback, PaymentRouteRole::Fallback, false, policy_tag)?);
        }

        if routes.is_empty() {
            return Err(PolicyError::Message(format!(
                "Dual channel {key} requires primary and/or fallback routes."
            )));
        }

        Ok(Self {
            key: key.to_owned(),
            routing_type: ChannelRoutingType::Dual,
            routes,
            cheap_alt_code,
            single_overrides,
            avoid_tags,
            qris_proxy_primary: None,
            shared_fee: None,
        })
    }

    fn linkaja_from_node(key: &str, node: &serde_yaml::Mapping, avoid_tags: Vec<String>) -> Result<Self, PolicyError> {
        let shared_fee = match node.get("fee") {
            Some(fee) => Some(FeePolicy::from_mixed(fee, false)?),
            None => None,
        };

        let qris_proxy_primary = node
            .get("primary")
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or("qris")
            .to_owned();

        Ok(Self {
            key: key.to_owned(),
            routing_type: ChannelRoutingType::QrisProxy,
            routes: Vec::new(),
            cheap_alt_code: None,
            single_overrides: BTreeMap::new(),
            avoid_tags,
            qris_proxy_primary: Some(qris_proxy_primary),
            shared_fee,
        })
    }

    /// `overrideGatewayForBank()`.
    pub fn override_gateway_for_bank(&self, bank_slug: Option<&str>) -> Option<&str> {
        let bank_slug = bank_slug.filter(|slug| !slug.is_empty())?;

        self.single_overrides.get(bank_slug).map(String::as_str)
    }

    /// `isAvoidedTag()`: a listed tag, or the hard-blocked `ipaymu_h0` path.
    pub fn is_avoided_tag(&self, tag: Option<&str>) -> bool {
        let Some(tag) = tag.filter(|tag| !tag.is_empty()) else {
            return false;
        };

        self.avoid_tags.iter().any(|avoided| avoided == tag) || tag == "ipaymu_h0"
    }
}

/// `RoutingPolicy`: the channel map the loader hands back.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutingPolicy {
    pub channels: BTreeMap<String, ChannelPolicy>,
}

impl RoutingPolicy {
    /// `channel($key)`.
    pub fn channel(&self, key: &str) -> Option<&ChannelPolicy> {
        self.channels.get(key)
    }

    /// `vaPolicy()`.
    pub fn va_policy(&self) -> Option<&ChannelPolicy> {
        self.channel("va")
    }

    /// `qrisPolicy()`.
    pub fn qris_policy(&self) -> Option<&ChannelPolicy> {
        self.channel("qris")
    }
}

/// A refusal `RoutingPolicyValidator` or a definition raises.
#[derive(Debug, Clone, PartialEq)]
pub enum PolicyError {
    /// A sentence the validator composed, printed verbatim.
    Message(String),
    /// `Fee must be a flat IDR integer or a percentage string like "0.7%".`
    Fee,
}

impl std::fmt::Display for PolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Message(message) => f.write_str(message),
            Self::Fee => f.write_str("Fee must be a flat IDR integer or a percentage string like \"0.7%\"."),
        }
    }
}

impl std::error::Error for PolicyError {}

/// `RoutingPolicyValidator`.
pub struct RoutingPolicyValidator;

impl RoutingPolicyValidator {
    /// `validateRoot($root)`.
    pub fn validate_root(root: &serde_yaml::Mapping) -> Result<(), PolicyError> {
        let channels = match root.get("channels") {
            Some(serde_yaml::Value::Mapping(channels)) => channels,
            _ => {
                return Err(PolicyError::Message(
                    "Routing policy requires channels map.".to_owned(),
                ));
            }
        };

        for (key, node) in channels {
            let Some(key) = key.as_str() else {
                return Err(PolicyError::Message("Each channel entry must be a keyed array.".to_owned()));
            };
            let serde_yaml::Value::Mapping(node) = node else {
                return Err(PolicyError::Message("Each channel entry must be a keyed array.".to_owned()));
            };

            Self::validate_channel(key, node)?;
        }

        Ok(())
    }

    /// `validateChannel($key, $node)`.
    pub fn validate_channel(key: &str, node: &serde_yaml::Mapping) -> Result<(), PolicyError> {
        let type_raw = node.get("type").and_then(serde_yaml::Value::as_str);
        if !matches!(type_raw, Some("single" | "dual")) {
            return Err(PolicyError::Message(format!("Channel {key} requires type single or dual.")));
        }

        if key == "linkaja" {
            return Self::validate_fee(node.get("fee"), &format!("{key}.fee"));
        }

        if type_raw == Some("single") {
            Self::validate_route_node(node, key)?;

            if let Some(cheap_alt) = node.get("cheap_alt") {
                if !cheap_alt.is_string() {
                    return Err(PolicyError::Message(format!("Channel {key} cheap_alt must be a string.")));
                }
            }

            return Ok(());
        }

        if let Some(serde_yaml::Value::Mapping(primary)) = node.get("primary") {
            Self::validate_route_node(primary, &format!("{key}.primary"))?;
        }
        if let Some(serde_yaml::Value::Mapping(fallback)) = node.get("fallback") {
            Self::validate_route_node(fallback, &format!("{key}.fallback"))?;
        }

        if node.get("primary").is_none() && node.get("fallback").is_none() {
            return Err(PolicyError::Message(format!(
                "Dual channel {key} requires primary or fallback."
            )));
        }

        if let Some(single_overrides) = node.get("single_overrides") {
            if !single_overrides.is_mapping() {
                return Err(PolicyError::Message(format!("Channel {key} single_overrides must be a map.")));
            }
        }

        if let Some(avoid) = node.get("avoid") {
            if !avoid.is_sequence() {
                return Err(PolicyError::Message(format!("Channel {key} avoid must be a list.")));
            }
        }

        Ok(())
    }

    fn validate_route_node(node: &serde_yaml::Mapping, path: &str) -> Result<(), PolicyError> {
        let gateway = node.get("pg").and_then(serde_yaml::Value::as_str);
        if !gateway.is_some_and(|pg| ALLOWED_GATEWAYS.contains(&pg.to_lowercase().as_str())) {
            return Err(PolicyError::Message(format!("{path}.pg must be midtrans or ipaymu.")));
        }

        let settlement = node.get("settlement").and_then(serde_yaml::Value::as_str);
        let well_formed = settlement.is_some_and(|value| {
            value
                .trim()
                .strip_prefix("H+")
                .or_else(|| value.trim().strip_prefix("h+"))
                .is_some_and(|days| !days.is_empty() && days.chars().all(|c| c.is_ascii_digit()))
        });
        if !well_formed {
            return Err(PolicyError::Message(format!("{path}.settlement must be like H+2.")));
        }

        Self::validate_fee(node.get("fee"), &format!("{path}.fee"))
    }

    fn validate_fee(fee: Option<&serde_yaml::Value>, path: &str) -> Result<(), PolicyError> {
        let Some(fee) = fee else {
            return Err(PolicyError::Message(format!("{path} is required.")));
        };

        FeePolicy::from_mixed(fee, false).map(|_| ())
    }
}

/// `RoutingPolicyLoader`: the file read, the parse, and the channel map.
pub struct RoutingPolicyLoader;

impl RoutingPolicyLoader {
    /// `load($path)`: the policy at `path`, refusing a missing file or a non-mapping root.
    pub fn load(path: &Path) -> Result<RoutingPolicy, PolicyError> {
        if !path.is_file() {
            return Err(PolicyError::Message(format!(
                "Routing policy file not found: {}",
                path.display()
            )));
        }

        let raw = std::fs::read_to_string(path)
            .map_err(|error| PolicyError::Message(format!("Routing policy file not readable: {error}")))?;
        let parsed: serde_yaml::Value = serde_yaml::from_str(&raw)
            .map_err(|error| PolicyError::Message(format!("Routing policy YAML is invalid: {error}")))?;

        let serde_yaml::Value::Mapping(root) = parsed else {
            return Err(PolicyError::Message("Routing policy YAML must parse to an array.".to_owned()));
        };

        RoutingPolicyValidator::validate_root(&root)?;

        let channels = root
            .get("channels")
            .and_then(serde_yaml::Value::as_mapping)
            .expect("the validator proved a channels map");

        let mut parsed_channels = BTreeMap::new();
        for (key, node) in channels {
            let (Some(key), serde_yaml::Value::Mapping(node)) = (key.as_str(), node) else {
                continue;
            };

            parsed_channels.insert(key.to_owned(), ChannelPolicy::from_policy_node(key, node)?);
        }

        Ok(RoutingPolicy { channels: parsed_channels })
    }
}

/// `VaBankDefinition`: one bank that can back a virtual account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaBankDefinition {
    pub slug: String,
    pub display_name: String,
    pub midtrans_code: Option<String>,
    pub ipaymu_code: Option<String>,
}

impl VaBankDefinition {
    /// `channelCode()`: `va_{slug}`.
    pub fn channel_code(&self) -> String {
        format!("va_{}", self.slug)
    }

    /// `supportsMidtrans()`.
    pub fn supports_midtrans(&self) -> bool {
        self.midtrans_code.is_some()
    }

    /// `supportsIpaymu()`.
    pub fn supports_ipaymu(&self) -> bool {
        self.ipaymu_code.is_some()
    }
}

/// `VaBankCatalog`: the fixed bank list, in display order.
pub struct VaBankCatalog;

impl VaBankCatalog {
    /// `all()`.
    pub fn all() -> Vec<VaBankDefinition> {
        Self::definitions()
            .into_iter()
            .map(|(slug, display_name, midtrans, ipaymu)| VaBankDefinition {
                slug: slug.to_owned(),
                display_name: display_name.to_owned(),
                midtrans_code: midtrans.map(str::to_owned),
                ipaymu_code: ipaymu.map(str::to_owned),
            })
            .collect()
    }

    /// `find($slug)`.
    pub fn find(slug: &str) -> Option<VaBankDefinition> {
        Self::all().into_iter().find(|bank| bank.slug == slug)
    }

    fn definitions() -> Vec<(&'static str, &'static str, Option<&'static str>, Option<&'static str>)> {
        vec![
            ("bca", "BCA Virtual Account", Some("bca"), Some("bca")),
            ("bni", "BNI Virtual Account", Some("bni"), Some("bni")),
            ("mandiri", "Mandiri Virtual Account", Some("mandiri"), Some("mandiri")),
            ("bri", "BRI Virtual Account", Some("bri"), Some("bri")),
            ("permata", "Permata Virtual Account", Some("permata"), Some("permata")),
            ("cimb", "CIMB Niaga Virtual Account", Some("cimb"), Some("cimb")),
            ("danamon", "Danamon Virtual Account", Some("danamon"), Some("danamon")),
            ("bsi", "BSI Virtual Account", Some("bsi"), Some("bsi")),
            ("seabank", "SeaBank Virtual Account", Some("seabank"), None),
            ("saqu", "Bank Saqu Virtual Account", Some("saqu"), None),
            ("artha_graha", "Bank Artha Graha Virtual Account", None, Some("bag")),
            ("muamalat", "Bank Muamalat Virtual Account", None, Some("bmi")),
            ("bpdbali", "BPD Bali Virtual Account", None, Some("bpdbali")),
        ]
    }
}

/// `PaymentChannelFeeCalculator`: the fee a route or a policy quotes for a subtotal.
pub struct PaymentChannelFeeCalculator;

/// The fee picture every calculator reads, so a route, a snapshot, and a policy quote the
/// same way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RouteFee {
    pub fee_flat: Option<i64>,
    pub fee_percent: Option<f64>,
}

impl PaymentChannelFeeCalculator {
    /// `estimateFromRoute()`.
    pub fn estimate(fee: RouteFee, subtotal: f64, currency: &str) -> f64 {
        if let Some(flat) = fee.fee_flat {
            return round_money(flat as f64, currency);
        }

        if let Some(percent) = fee.fee_percent {
            return round_money(subtotal * (percent / 100.0), currency);
        }

        0.0
    }

    /// `formatFeeLabel()`: `Rp 4.000`, `0.7%`, or `—`.
    pub fn format_fee_label(fee: RouteFee) -> String {
        if let Some(flat) = fee.fee_flat {
            return format!("Rp {}", thousands(flat));
        }

        if let Some(percent) = fee.fee_percent {
            let formatted = format!("{percent:.3}");
            let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');

            return format!("{trimmed}%");
        }

        "—".to_owned()
    }
}

/// `roundMoney()`: IDR to the unit, anything else to the cent.
pub fn round_money(amount: f64, currency: &str) -> f64 {
    if currency.trim().to_uppercase() == "IDR" {
        amount.round()
    } else {
        (amount * 100.0).round() / 100.0
    }
}

/// `number_format($value, 0, ',', '.')`: the Indonesian thousands separator.
pub fn thousands(value: i64) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let mut grouped = String::new();

    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(digit);
    }

    if negative {
        grouped.insert(0, '-');
    }

    grouped
}

/// `stringList($value)`: the string members of a YAML sequence, in order.
fn string_list(value: Option<&serde_yaml::Value>) -> Vec<String> {
    let Some(serde_yaml::Value::Sequence(items)) = value else {
        return Vec::new();
    };

    items
        .iter()
        .filter_map(serde_yaml::Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// `stringMap($value)`: a bank → gateway map with the gateway lowercased.
fn string_map(value: Option<&serde_yaml::Value>) -> BTreeMap<String, String> {
    let Some(serde_yaml::Value::Mapping(map)) = value else {
        return BTreeMap::new();
    };

    map.iter()
        .filter_map(|(bank, gateway)| Some((bank.as_str()?.to_owned(), gateway.as_str()?.to_lowercase())))
        .collect()
}
