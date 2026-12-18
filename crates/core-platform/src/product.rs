//! `App\Support\Product`: the runtime-access catalog and the activation state machine.
//!
//! `config/products.php` is the catalog, `config/domains.php` the module taxonomy — PHP keeps
//! the two apart on purpose, so a product can exist (by domain key) without ever being sold
//! through `Service`, and a `Service` fulfilment target can exist without a domain. The port
//! keeps that split: [`ProductRegistry`] reads one map, [`super::domain`] reads the other.
//!
//! The lifecycle is a small machine:
//!
//! ```text
//! explicit: (none) -> Pending -> Active -> Suspended -> Active
//!                              └-> Expired (reject, or an expiry sweep)
//! implicit: (none) -> Active   (on register, or lazily on first gate miss)
//! ```
//!
//! Every transition is guarded by the state's own `can*()` predicate and produces one
//! [`ProductActivationStateChanged`] — PHP does the same in `transition()`, so the wrong
//! transition is a `403` on both sides and not a silent write.

use std::collections::BTreeMap;

/// `ProductActivationType`: whether a product needs a provisioning step before it is usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductActivationType {
    /// Auto-active on register; no approval.
    Implicit,
    /// Starts `Pending`; an admin approves, rejects or suspends it.
    Explicit,
}

impl ProductActivationType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Implicit => "implicit",
            Self::Explicit => "explicit",
        }
    }

    /// `ProductActivationType::from()`; `None` is PHP's `ValueError` for a config typo.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "implicit" => Some(Self::Implicit),
            "explicit" => Some(Self::Explicit),
            _ => None,
        }
    }
}

/// `ProductActivationState`: the four states a row can hold, and the rules between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductActivationState {
    Pending,
    Active,
    Suspended,
    Expired,
}

impl ProductActivationState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::Expired => "expired",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "active" => Some(Self::Active),
            "suspended" => Some(Self::Suspended),
            "expired" => Some(Self::Expired),
            _ => None,
        }
    }

    /// `isUsable()`: only `Active` opens a gated route.
    pub fn is_usable(self) -> bool {
        self == Self::Active
    }

    pub fn can_suspend(self) -> bool {
        self == Self::Active
    }

    pub fn can_reactivate(self) -> bool {
        self == Self::Suspended
    }

    pub fn can_approve(self) -> bool {
        self == Self::Pending
    }

    pub fn can_expire(self) -> bool {
        matches!(self, Self::Pending | Self::Active | Self::Suspended)
    }
}

/// One `config/products.php` entry, with its optional keys kept so a round trip loses nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProductConfig {
    pub activation_type: Option<ProductActivationType>,
    pub fulfillment_target: Option<String>,
    /// Named menu routes hidden while the activation is not `Active`.
    pub menu_routes: Vec<String>,
}

/// `ProductRegistry`, over the catalog the host hands it.
///
/// PHP reads `config('products')` on every call; the port takes the map once, because a
/// catalog that changes at runtime is a deploy, not a request. The map is ordered so
/// `implicitProductKeys()` and `productKeyByFulfillmentTarget()` answer in PHP's order — the
/// first key that matches wins, and an unordered map would win at random.
#[derive(Debug, Clone, Default)]
pub struct ProductRegistry {
    products: BTreeMap<String, ProductConfig>,
}

/// Why a registry call failed — PHP's two exceptions by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProductError {
    /// `RuntimeException("Unknown product key [$key].")` from `activationType()`.
    Unknown(String),
    /// `ValueError` from `ProductActivationType::from()` when config names another type.
    UnknownType(String),
}

impl std::fmt::Display for ProductError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown(product) => write!(formatter, "Unknown product key [{product}]."),
            Self::UnknownType(value) => write!(formatter, "Unknown activation type [{value}]."),
        }
    }
}

impl std::error::Error for ProductError {}

impl ProductRegistry {
    pub fn new(products: BTreeMap<String, ProductConfig>) -> Self {
        Self { products }
    }

    pub fn all(&self) -> &BTreeMap<String, ProductConfig> {
        &self.products
    }

    pub fn has(&self, product_key: &str) -> bool {
        self.products.contains_key(product_key)
    }

    pub fn activation_type(&self, product_key: &str) -> Result<ProductActivationType, ProductError> {
        let config = self
            .products
            .get(product_key)
            .ok_or_else(|| ProductError::Unknown(product_key.to_owned()))?;

        config
            .activation_type
            .ok_or_else(|| ProductError::UnknownType(product_key.to_owned()))
    }

    pub fn is_implicit(&self, product_key: &str) -> bool {
        matches!(self.activation_type(product_key), Ok(ProductActivationType::Implicit))
    }

    pub fn is_explicit(&self, product_key: &str) -> bool {
        matches!(self.activation_type(product_key), Ok(ProductActivationType::Explicit))
    }

    pub fn fulfillment_target(&self, product_key: &str) -> Option<String> {
        self.products
            .get(product_key)
            .and_then(|config| config.fulfillment_target.clone())
    }

    /// The first product whose `fulfillment_target` is `target`, in catalog order.
    pub fn product_key_by_fulfillment_target(&self, target: &str) -> Option<String> {
        self.products
            .iter()
            .find(|(_, config)| config.fulfillment_target.as_deref() == Some(target))
            .map(|(key, _)| key.clone())
    }

    pub fn implicit_product_keys(&self) -> Vec<String> {
        self.keys_with_type(ProductActivationType::Implicit)
    }

    pub fn explicit_product_keys(&self) -> Vec<String> {
        self.keys_with_type(ProductActivationType::Explicit)
    }

    /// `menuRoutesFor()`: the routes hidden while the activation is not `Active`.
    pub fn menu_routes_for(&self, product_key: &str) -> Vec<String> {
        self.products
            .get(product_key)
            .map(|config| config.menu_routes.clone())
            .unwrap_or_default()
    }

    /// The product a named menu route belongs to, in catalog order.
    pub fn product_key_by_menu_route(&self, route: &str) -> Option<String> {
        self.products
            .iter()
            .find(|(_, config)| config.menu_routes.iter().any(|candidate| candidate == route))
            .map(|(key, _)| key.clone())
    }

    fn keys_with_type(&self, kind: ProductActivationType) -> Vec<String> {
        self.products
            .iter()
            .filter(|(_, config)| config.activation_type == Some(kind))
            .map(|(key, _)| key.clone())
            .collect()
    }
}

/// One `product_activations` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductActivation {
    pub id: String,
    pub user_id: String,
    pub product_key: String,
    pub activation_type: ProductActivationType,
    pub state: ProductActivationState,
    /// `provisioning_payload` as the JSON column stores it.
    pub provisioning_payload: Option<serde_json::Value>,
    pub source: String,
}

/// `ProductActivationStateChanged`: what the audit listener and the realtime ping read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductActivationStateChanged {
    pub activation_id: String,
    pub user_id: String,
    pub product_key: String,
    pub previous_state: ProductActivationState,
    pub state: ProductActivationState,
    pub source: String,
}

/// `ProductActivated`: dispatched when a row becomes `Active` (approve, or the first implicit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductActivated {
    pub activation_id: String,
    pub user_id: String,
    pub product_key: String,
}

/// Why a transition refused, spelled as PHP spells it before the middleware turns it into an
/// error envelope: `ProductActivationException` is `403`, `ProductNotFoundException` `404`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivationError {
    UnknownProduct(String),
    TypeMismatch {
        product: String,
        expected: ProductActivationType,
        actual: ProductActivationType,
    },
    AlreadyActive,
    Cannot {
        state: ProductActivationState,
        /// The verb that refused (`approve`, `reject`, …), so the sentence names it.
        verb: &'static str,
    },
    NotFound(String),
}

impl std::fmt::Display for ActivationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownProduct(product) => write!(formatter, "unknown product [{product}]"),
            Self::TypeMismatch {
                product,
                expected,
                actual,
            } => {
                write!(
                    formatter,
                    "[{product}] is {}, not {}",
                    actual.as_str(),
                    expected.as_str()
                )
            }
            Self::AlreadyActive => formatter.write_str("already active"),
            Self::Cannot { state, verb } => write!(formatter, "cannot {verb} from [{}]", state.as_str()),
            Self::NotFound(product) => write!(formatter, "no activation for [{product}]"),
        }
    }
}

impl std::error::Error for ActivationError {}

impl ProductActivation {
    /// The one guard every transition runs: the target state's own predicate.
    pub fn can_transition_to(&self, target: ProductActivationState) -> bool {
        match target {
            ProductActivationState::Active => self.state.can_approve() || self.state.can_reactivate(),
            ProductActivationState::Suspended => self.state.can_suspend(),
            ProductActivationState::Expired => self.state.can_expire(),
            ProductActivationState::Pending => self.state == ProductActivationState::Expired,
        }
    }

    /// The gate's answer for this row, in PHP's spelling of the two refusals.
    pub fn gate_refusal(&self) -> Option<&'static str> {
        if self.state == ProductActivationState::Active {
            return None;
        }

        if self.activation_type == ProductActivationType::Explicit {
            Some("product-activations.not_provisioned")
        } else {
            Some("product-activations.inactive")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> ProductRegistry {
        let mut products = BTreeMap::new();
        products.insert(
            "Media".to_owned(),
            ProductConfig {
                activation_type: Some(ProductActivationType::Implicit),
                fulfillment_target: Some("files".to_owned()),
                menu_routes: vec!["media.index".to_owned(), "media.library".to_owned()],
            },
        );
        products.insert(
            "Archivd".to_owned(),
            ProductConfig {
                activation_type: Some(ProductActivationType::Explicit),
                fulfillment_target: None,
                menu_routes: Vec::new(),
            },
        );

        ProductRegistry::new(products)
    }

    fn row(state: ProductActivationState, kind: ProductActivationType) -> ProductActivation {
        ProductActivation {
            id: "0190".to_owned(),
            user_id: "u1".to_owned(),
            product_key: "Archivd".to_owned(),
            activation_type: kind,
            state,
            provisioning_payload: None,
            source: "test".to_owned(),
        }
    }

    #[test]
    fn the_catalog_answers_the_questions_the_gates_ask() {
        let products = registry();

        assert!(products.has("Media"));
        assert!(products.is_implicit("Media"));
        assert!(products.is_explicit("Archivd"));
        assert_eq!(products.implicit_product_keys(), vec!["Media".to_owned()]);
        assert_eq!(products.explicit_product_keys(), vec!["Archivd".to_owned()]);
        assert_eq!(products.fulfillment_target("Media").as_deref(), Some("files"));
        assert_eq!(
            products.product_key_by_fulfillment_target("files").as_deref(),
            Some("Media")
        );
        assert_eq!(products.product_key_by_fulfillment_target("nothing"), None);
    }

    #[test]
    fn an_unknown_key_is_php_named() {
        assert_eq!(
            registry().activation_type("Nope"),
            Err(ProductError::Unknown("Nope".to_owned()))
        );
        assert_eq!(
            ProductError::Unknown("Nope".to_owned()).to_string(),
            "Unknown product key [Nope]."
        );

        let mut products = BTreeMap::new();
        products.insert("Broken".to_owned(), ProductConfig::default());
        assert!(
            !ProductRegistry::new(products).is_implicit("Broken"),
            "an absent type is not implicit"
        );
    }

    #[test]
    fn menu_routes_hide_a_domain_and_reverse_map_to_it() {
        let products = registry();

        assert_eq!(
            products.menu_routes_for("Media"),
            vec!["media.index".to_owned(), "media.library".to_owned()]
        );
        assert_eq!(products.menu_routes_for("Nope"), Vec::<String>::new());
        assert_eq!(
            products.product_key_by_menu_route("media.library").as_deref(),
            Some("Media")
        );
        assert_eq!(products.product_key_by_menu_route("other.route"), None);
    }

    #[test]
    fn the_state_predicates_are_php_s() {
        assert!(ProductActivationState::Active.is_usable());
        assert!(!ProductActivationState::Suspended.is_usable());
        assert!(ProductActivationState::Active.can_suspend());
        assert!(ProductActivationState::Suspended.can_reactivate());
        assert!(ProductActivationState::Pending.can_approve());
        assert!(ProductActivationState::Active.can_expire());
        assert!(!ProductActivationState::Expired.can_expire());
    }

    #[test]
    fn a_transition_is_refused_when_the_state_does_not_allow_it() {
        let pending = row(ProductActivationState::Pending, ProductActivationType::Explicit);
        assert!(pending.can_transition_to(ProductActivationState::Active));
        assert!(!pending.can_transition_to(ProductActivationState::Suspended));

        let active = row(ProductActivationState::Active, ProductActivationType::Explicit);
        assert!(active.can_transition_to(ProductActivationState::Suspended));
        assert!(
            !active.can_transition_to(ProductActivationState::Active),
            "approving an active row is a 403"
        );
    }

    #[test]
    fn the_gate_names_the_refusal_the_middleware_renders() {
        assert_eq!(
            row(ProductActivationState::Active, ProductActivationType::Explicit).gate_refusal(),
            None
        );
        assert_eq!(
            row(ProductActivationState::Pending, ProductActivationType::Explicit).gate_refusal(),
            Some("product-activations.not_provisioned")
        );
        assert_eq!(
            row(ProductActivationState::Suspended, ProductActivationType::Implicit).gate_refusal(),
            Some("product-activations.inactive")
        );
    }

    #[test]
    fn the_type_and_state_spellings_round_trip() {
        for kind in [ProductActivationType::Implicit, ProductActivationType::Explicit] {
            assert_eq!(ProductActivationType::parse(kind.as_str()), Some(kind));
        }
        for state in [
            ProductActivationState::Pending,
            ProductActivationState::Active,
            ProductActivationState::Suspended,
            ProductActivationState::Expired,
        ] {
            assert_eq!(ProductActivationState::parse(state.as_str()), Some(state));
        }
        assert_eq!(ProductActivationState::parse("Active"), None, "PHP's enum is exact");
    }

    #[test]
    fn the_error_sentence_reads_like_a_log_line() {
        assert_eq!(
            ActivationError::TypeMismatch {
                product: "Media".to_owned(),
                expected: ProductActivationType::Explicit,
                actual: ProductActivationType::Implicit,
            }
            .to_string(),
            "[Media] is implicit, not explicit"
        );
    }
}
