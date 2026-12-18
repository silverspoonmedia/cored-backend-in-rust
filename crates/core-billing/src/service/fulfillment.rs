//! `App\Support\Billing`: the kernel seam between the billing package and a product domain,
//! plus the clock that decides where a period ends.
//!
//! A host with no product installed is legal: an empty registry makes every hook a no-op and
//! every target keep the catalog's calendar interval.
//!
//! | Rust | PHP |
//! | --- | --- |
//! | [`FulfillmentContext`] | `Support\Billing\FulfillmentContext` |
//! | [`FulfillmentHandler`] | `Support\Billing\Contracts\FulfillmentHandler` |
//! | [`FulfillmentRegistry`] | `Support\Billing\FulfillmentRegistry` |
//! | [`TierObserver`] | `Support\Billing\Contracts\TierObserver` |
//! | [`BillingClock`] | `Support\Billing\BillingClock` |

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, RwLock};

use core_platform::support::Instant;

use crate::service::enums::BillingInterval;

/// `FulfillmentContext::PHASE_*`.
pub mod phase {
    pub const ACTIVATED: &str = "activated";
    pub const EXTENDED: &str = "extended";
    pub const EXPIRED: &str = "expired";
}

/// The data-only shape a product handler receives: ids and scalars, never a ledger row, so a
/// handler cannot mutate billing state by accident.
#[derive(Debug, Clone, PartialEq)]
pub struct FulfillmentContext {
    pub user_id: String,
    pub purchase_id: Option<String>,
    pub entitlement_id: Option<String>,
    pub service_id: Option<String>,
    pub service_code: String,
    pub fulfillment_target: String,
    pub entitlement_code: Option<String>,
    pub quantity: i64,
    pub storage_bytes: i64,
    pub period_start: Option<Instant>,
    pub period_end: Option<Instant>,
    pub phase: String,
}

impl FulfillmentContext {
    /// `new FulfillmentContext(...)` with the defaults a checkout guard passes.
    pub fn combine(user_id: &str, service_id: &str, service_code: &str) -> Self {
        Self {
            user_id: user_id.to_owned(),
            purchase_id: None,
            entitlement_id: None,
            service_id: Some(service_id.to_owned()),
            service_code: service_code.to_owned(),
            fulfillment_target: String::new(),
            entitlement_code: None,
            quantity: 1,
            storage_bytes: 0,
            period_start: None,
            period_end: None,
            phase: phase::ACTIVATED.to_owned(),
        }
    }
}

/// The product's answer to a fresh entitlement: reject a checkout, react to an activation,
/// extension or expiry, and drop any memoized quota.
pub trait FulfillmentHandler: Send + Sync {
    /// `targets()`: the `service.fulfillment_target` values this handler answers to.
    fn targets(&self) -> Vec<String>;

    /// `freeCodes()`: a retired SKU that never counts as paid.
    fn free_codes(&self) -> Vec<String> {
        Vec::new()
    }

    /// `fixedPeriodDays()`: a fixed length, or `0` to keep the catalog's calendar interval.
    fn fixed_period_days(&self) -> i64 {
        0
    }

    /// `guardCheckout()`: the error escapes to the controller, so the product keeps its message.
    fn guard_checkout(&self, _context: &FulfillmentContext) -> laravel::Result<()> {
        Ok(())
    }

    /// `onActivated()`.
    fn on_activated(&self, _context: &FulfillmentContext) {}

    /// `onExtended()`.
    fn on_extended(&self, _context: &FulfillmentContext) {}

    /// `onEntitlementsMutated()`.
    fn on_entitlements_mutated(&self, _user_id: &str) {}
}

/// A derived tier transition (`paid`/`grace`/`free`) for one target's owner.
pub trait TierObserver: Send + Sync {
    fn targets(&self) -> Vec<String>;

    fn tier_changed(&self, user_id: &str, before: Option<&str>, after: &str);
}

/// `FulfillmentRegistry`: handlers stored per target, resolved once per call.
#[derive(Default)]
pub struct FulfillmentRegistry {
    handlers: BTreeMap<String, Arc<dyn FulfillmentHandler>>,
    observers: BTreeMap<String, Arc<dyn TierObserver>>,
}

impl FulfillmentRegistry {
    /// `register($handler, $target)`: one target, or every target the handler declares.
    pub fn register(&mut self, handler: Arc<dyn FulfillmentHandler>, target: Option<&str>) {
        let keys = match target {
            Some(target) => vec![target.to_owned()],
            None => declared_targets(&handler.targets()),
        };

        for key in keys {
            self.handlers.insert(key, handler.clone());
        }
    }

    /// `registerTierObserver()`.
    pub fn register_tier_observer(&mut self, observer: Arc<dyn TierObserver>) {
        for key in declared_targets(&observer.targets()) {
            self.observers.insert(key, observer.clone());
        }
    }

    /// `has($target)`.
    pub fn has(&self, target: &str) -> bool {
        self.handlers.contains_key(target)
    }

    /// `forTarget($target)`.
    pub fn for_target(&self, target: Option<&str>) -> Option<Arc<dyn FulfillmentHandler>> {
        self.handlers.get(target?).cloned()
    }

    /// `tierChanged()`: no observer, or an unchanged tier, records nothing.
    pub fn tier_changed(&self, target: Option<&str>, user_id: &str, before: Option<&str>, after: &str) {
        let Some(observer) = target.and_then(|target| self.observers.get(target)) else {
            return;
        };

        if before == Some(after) {
            return;
        }

        observer.tier_changed(user_id, before, after);
    }

    /// `all()`: every distinct registered handler.
    pub fn all(&self) -> Vec<Arc<dyn FulfillmentHandler>> {
        let mut seen = Vec::new();
        let mut handlers: Vec<Arc<dyn FulfillmentHandler>> = Vec::new();

        for handler in self.handlers.values() {
            let key = Arc::as_ptr(handler) as *const ();
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            handlers.push(handler.clone());
        }

        handlers
    }

    /// `freeCodes()`: every retired catalog code, deduplicated.
    pub fn free_codes(&self) -> Vec<String> {
        let mut codes: Vec<String> = Vec::new();

        for handler in self.all() {
            for code in handler.free_codes() {
                if !code.is_empty() && !codes.contains(&code) {
                    codes.push(code);
                }
            }
        }

        codes
    }

    /// `targets()`.
    pub fn targets(&self) -> Vec<String> {
        self.handlers.keys().cloned().collect()
    }

    /// `Fulfillment::entitlementsMutated()`: drop memoized product state after any mutation.
    pub fn entitlements_mutated(&self, user_id: &str) {
        for handler in self.all() {
            handler.on_entitlements_mutated(user_id);
        }
    }
}

fn declared_targets(targets: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();

    for target in targets {
        if !target.is_empty() && !keys.contains(target) {
            keys.push(target.clone());
        }
    }

    keys
}

static REGISTRY: OnceLock<RwLock<FulfillmentRegistry>> = OnceLock::new();

fn store() -> &'static RwLock<FulfillmentRegistry> {
    REGISTRY.get_or_init(|| RwLock::new(FulfillmentRegistry::default()))
}

/// `Fulfillment::registry()`.
pub fn registry() -> FulfillmentRegistryHandle {
    FulfillmentRegistryHandle
}

/// A thin handle the call sites read through; the process-wide registry is the container
/// binding PHP resolves, so a product provider registers once at boot.
pub struct FulfillmentRegistryHandle;

impl FulfillmentRegistryHandle {
    /// `handler($target)`.
    pub fn handler(&self, target: Option<&str>) -> Option<Arc<dyn FulfillmentHandler>> {
        store().read().ok()?.for_target(target)
    }

    /// `freeCodes()`.
    pub fn free_codes(&self) -> Vec<String> {
        store().read().map(|registry| registry.free_codes()).unwrap_or_default()
    }

    /// `tierChanged()`.
    pub fn tier_changed(&self, target: Option<&str>, user_id: &str, before: Option<&str>, after: &str) {
        if let Ok(registry) = store().read() {
            registry.tier_changed(target, user_id, before, after);
        }
    }

    /// `entitlementsMutated()`.
    pub fn entitlements_mutated(&self, user_id: &str) {
        if let Ok(registry) = store().read() {
            registry.entitlements_mutated(user_id);
        }
    }

    /// Register one handler, `register($handler, $target)`.
    pub fn register(&self, handler: Arc<dyn FulfillmentHandler>, target: Option<&str>) {
        if let Ok(mut registry) = store().write() {
            registry.register(handler, target);
        }
    }

    /// Register one tier observer.
    pub fn register_tier_observer(&self, observer: Arc<dyn TierObserver>) {
        if let Ok(mut registry) = store().write() {
            registry.register_tier_observer(observer);
        }
    }

    /// Drop every registration: the test seam for an empty registry.
    pub fn reset(&self) {
        if let Ok(mut registry) = store().write() {
            *registry = FulfillmentRegistry::default();
        }
    }
}

/// `BillingClock`: one place that answers "where does this period end".
pub struct BillingClock;

impl BillingClock {
    /// `FulfillmentHandler::PERIOD_DAYS`.
    pub const PERIOD_DAYS: i64 = 30;

    /// `addPeriod()`: a fixed-day target bills exactly that length, else the calendar interval.
    pub async fn add_period(target: Option<&str>, from: Instant, interval: BillingInterval) -> Instant {
        match Self::fixed_days(target).await {
            Some(days) => from + std::time::Duration::from_secs(days as u64 * 86_400),
            None => interval.add_period(from),
        }
    }

    /// `fixedDays()`: the handler's declared length when positive.
    pub async fn fixed_days(target: Option<&str>) -> Option<i64> {
        let days = registry().handler(target)?.fixed_period_days();

        (days > 0).then_some(days)
    }

    /// `creditDays()`: the fixed length, else the handler's nominal month.
    pub async fn credit_days(target: Option<&str>) -> i64 {
        Self::fixed_days(target).await.unwrap_or(Self::PERIOD_DAYS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixedTarget;

    impl FulfillmentHandler for FixedTarget {
        fn targets(&self) -> Vec<String> {
            vec!["archivd".to_owned()]
        }

        fn free_codes(&self) -> Vec<String> {
            vec!["free".to_owned(), String::new()]
        }

        fn fixed_period_days(&self) -> i64 {
            30
        }
    }

    #[test]
    fn an_empty_registry_answers_nothing() {
        let registry = FulfillmentRegistry::default();
        assert!(registry.free_codes().is_empty());
    }

    #[test]
    fn a_registered_handler_declares_its_own_targets_codes_and_period() {
        // A local registry: the process-wide one is shared with every parallel test.
        let mut registry = FulfillmentRegistry::default();
        registry.register(Arc::new(FixedTarget), None);

        assert_eq!(registry.free_codes(), vec!["free".to_owned()]);
        assert!(registry.for_target(Some("archivd")).is_some());
        assert!(registry.for_target(Some("microstock")).is_none());
    }
}
