//! `ProductActivationService`: the per-user runtime row behind `product.active:{key}`.
//!
//! The registry answers *what a product is*; this answers *whether this user may use it
//! right now*. Three callers share it — the middleware gate, the self-service list, and the
//! admin transitions — so the state machine lives in one place and every surface agrees
//! about when `approve` is a `403`.
//!
//! A missing row is not an error: an explicit product answers "not provisioned", an
//! implicit one is created on the first gate miss, which is what keeps a domain that
//! shipped before activations existed reachable for its existing users.

use async_trait::async_trait;

use crate::product::{
    ActivationError, ProductActivated, ProductActivation, ProductActivationState, ProductActivationStateChanged,
    ProductActivationType, ProductRegistry,
};

/// `product_activations`: the storage the service writes through.
#[async_trait]
pub trait ActivationStore: Send + Sync {
    async fn find(&self, user_id: &str, product_key: &str) -> laravel::Result<Option<ProductActivation>>;

    async fn find_by_id(&self, activation_id: &str) -> laravel::Result<Option<ProductActivation>>;

    /// `create()`: the store assigns the PK and hands the row back, as Eloquent does.
    async fn create(&self, activation: ProductActivation) -> laravel::Result<ProductActivation>;

    async fn save(&self, activation: &ProductActivation) -> laravel::Result<()>;

    /// `where user_id = ? order by product_key, id`, every column the self-service shows.
    async fn for_user(&self, user_id: &str) -> laravel::Result<Vec<ProductActivation>>;
}

/// `ProductActivationService`: the state machine, over the store the host binds.
#[derive(Debug, Clone)]
pub struct ProductActivationService<S> {
    registry: ProductRegistry,
    store: S,
}

impl<S> ProductActivationService<S>
where
    S: ActivationStore,
{
    pub fn new(registry: ProductRegistry, store: S) -> Self {
        Self { registry, store }
    }

    pub fn registry(&self) -> &ProductRegistry {
        &self.registry
    }

    /// `find($userId, $productKey)`: one row, or `None` when the user has none yet.
    pub async fn find(&self, user_id: &str, product_key: &str) -> laravel::Result<Option<ProductActivation>> {
        self.store.find(user_id, product_key).await
    }

    /// `ensureImplicitActive($user, $productKey)`: create the `Active` row an implicit
    /// product is owed, or return the one already there.
    pub async fn ensure_implicit_active(&self, user_id: &str, product_key: &str) -> laravel::Result<ProductActivation> {
        if let Some(existing) = self.find(user_id, product_key).await? {
            return Ok(existing);
        }

        let activation = fresh(user_id, product_key, ProductActivationType::Implicit, "implicit");
        let active = ProductActivation {
            state: ProductActivationState::Active,
            ..activation
        };

        self.store.create(active).await
    }

    /// `provision($user, $productKey, $source)`: the explicit counterpart, always `Pending`.
    pub async fn provision(
        &self,
        user_id: &str,
        product_key: &str,
        source: &str,
    ) -> laravel::Result<ProductActivation> {
        if let Some(existing) = self.find(user_id, product_key).await? {
            return Ok(existing);
        }

        self.store
            .create(fresh(user_id, product_key, ProductActivationType::Explicit, source))
            .await
    }

    /// `approve($id)`: `Pending` → `Active`.
    pub async fn approve(&self, activation_id: &str) -> Result<Outcome, ActivationError> {
        self.transition(activation_id, ProductActivationState::Active, "approve")
            .await
    }

    /// `reject($id)`: `Pending` → `Expired`.
    pub async fn reject(&self, activation_id: &str) -> Result<Outcome, ActivationError> {
        self.transition(activation_id, ProductActivationState::Expired, "reject")
            .await
    }

    /// `suspend($id)`: `Active` → `Suspended`.
    pub async fn suspend(&self, activation_id: &str) -> Result<Outcome, ActivationError> {
        self.transition(activation_id, ProductActivationState::Suspended, "suspend")
            .await
    }

    /// `reactivate($id)`: `Suspended` → `Active`.
    pub async fn reactivate(&self, activation_id: &str) -> Result<Outcome, ActivationError> {
        self.transition(activation_id, ProductActivationState::Active, "reactivate")
            .await
    }

    /// The one transition body every verb calls: load, guard, save, describe the event.
    ///
    /// `verb` is the refusal's own word, because PHP has four sentences
    /// (`cannot_approve` … `cannot_reactivate`) and one generic message would read wrong on
    /// three of them.
    pub async fn transition(
        &self,
        activation_id: &str,
        target: ProductActivationState,
        verb: &'static str,
    ) -> Result<Outcome, ActivationError> {
        let mut activation = self
            .store
            .find_by_id(activation_id)
            .await
            .map_err(|_| ActivationError::NotFound(activation_id.to_owned()))?
            .ok_or_else(|| ActivationError::NotFound(activation_id.to_owned()))?;

        if !activation.can_transition_to(target) {
            if target == ProductActivationState::Active && activation.state == ProductActivationState::Active {
                return Err(ActivationError::AlreadyActive);
            }

            return Err(ActivationError::Cannot {
                state: activation.state,
                verb,
            });
        }

        let previous = activation.state;
        activation.state = target;

        self.store
            .save(&activation)
            .await
            .map_err(|_| ActivationError::NotFound(activation_id.to_owned()))?;

        Ok(Outcome {
            activation,
            event: ProductActivationStateChanged {
                activation_id: activation_id.to_owned(),
                user_id: String::new(),
                product_key: String::new(),
                previous_state: previous,
                state: target,
                source: String::new(),
            },
            activated: (target == ProductActivationState::Active).then(|| ProductActivated {
                activation_id: activation_id.to_owned(),
                user_id: String::new(),
                product_key: String::new(),
            }),
        })
    }
}

/// What a transition produced: the row after the write, the state-change event, and the
/// `ProductActivated` when the target was `Active`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub activation: ProductActivation,
    pub event: ProductActivationStateChanged,
    pub activated: Option<ProductActivated>,
}

/// The explicit counterpart's entry point, `provision($user, $productKey, $source)`, always
/// `Pending` — an explicit product is activated by an admin, never by showing up.
fn fresh(user_id: &str, product_key: &str, kind: ProductActivationType, source: &str) -> ProductActivation {
    ProductActivation {
        id: String::new(),
        user_id: user_id.to_owned(),
        product_key: product_key.to_owned(),
        activation_type: kind,
        state: ProductActivationState::Pending,
        provisioning_payload: None,
        source: source.to_owned(),
    }
}

#[cfg(test)]
pub(crate) mod tests_support {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    pub struct MemoryStore(Mutex<Vec<ProductActivation>>);

    #[async_trait]
    impl ActivationStore for MemoryStore {
        async fn find(&self, user_id: &str, product_key: &str) -> laravel::Result<Option<ProductActivation>> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .iter()
                .find(|row| row.user_id == user_id && row.product_key == product_key)
                .cloned())
        }

        async fn find_by_id(&self, activation_id: &str) -> laravel::Result<Option<ProductActivation>> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .iter()
                .find(|row| row.id == activation_id)
                .cloned())
        }

        async fn create(&self, mut activation: ProductActivation) -> laravel::Result<ProductActivation> {
            let mut rows = self.0.lock().unwrap();
            activation.id = format!("id-{}", rows.len() + 1);
            rows.push(activation.clone());
            Ok(activation)
        }

        async fn save(&self, activation: &ProductActivation) -> laravel::Result<()> {
            let mut rows = self.0.lock().unwrap();
            if let Some(row) = rows.iter_mut().find(|row| row.id == activation.id) {
                *row = activation.clone();
            }
            Ok(())
        }

        async fn for_user(&self, user_id: &str) -> laravel::Result<Vec<ProductActivation>> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|row| row.user_id == user_id)
                .cloned()
                .collect())
        }
    }

    fn catalog() -> std::collections::BTreeMap<String, crate::product::ProductConfig> {
        use crate::product::ProductConfig;

        let mut products = std::collections::BTreeMap::new();
        products.insert(
            "Media".to_owned(),
            ProductConfig {
                activation_type: Some(ProductActivationType::Implicit),
                ..ProductConfig::default()
            },
        );
        products.insert(
            "Archivd".to_owned(),
            ProductConfig {
                activation_type: Some(ProductActivationType::Explicit),
                ..ProductConfig::default()
            },
        );

        products
    }

    fn service() -> ProductActivationService<tests_support::MemoryStore> {
        ProductActivationService::new(ProductRegistry::new(catalog()), tests_support::MemoryStore::default())
    }

    #[tokio::test]
    async fn an_implicit_product_is_created_active_once() {
        let service = service();

        let first = service.ensure_implicit_active("u1", "Media").await.expect("created");
        let second = service.ensure_implicit_active("u1", "Media").await.expect("found");

        assert_eq!(first.id, second.id, "the second gate miss reuses the row");
        assert_eq!(first.state, ProductActivationState::Active);
        assert_eq!(first.source, "implicit");
    }

    #[tokio::test]
    async fn an_explicit_product_provisions_pending_and_only_approves_once() {
        let service = service();

        let pending = service.provision("u1", "Archivd", "checkout").await.expect("created");
        assert_eq!(pending.state, ProductActivationState::Pending);

        let approved = service.approve(&pending.id).await.expect("approved");
        assert_eq!(approved.activation.state, ProductActivationState::Active);
        assert!(approved.activated.is_some(), "activate dispatches ProductActivated");

        assert_eq!(service.approve(&pending.id).await, Err(ActivationError::AlreadyActive));
    }

    #[tokio::test]
    async fn a_refused_transition_names_the_verb() {
        let service = service();
        let pending = service.provision("u1", "Archivd", "checkout").await.expect("created");

        assert_eq!(
            service.suspend(&pending.id).await,
            Err(ActivationError::Cannot {
                state: ProductActivationState::Pending,
                verb: "suspend",
            })
        );
    }

    #[tokio::test]
    async fn a_missing_row_is_not_found() {
        let service = service();

        assert_eq!(
            service.approve("nope").await,
            Err(ActivationError::NotFound("nope".to_owned()))
        );
    }

    #[tokio::test]
    async fn suspend_then_reactivate_round_trips_through_the_store() {
        let service = service();
        let pending = service.provision("u1", "Archivd", "checkout").await.expect("created");
        service.approve(&pending.id).await.expect("approved");

        let suspended = service.suspend(&pending.id).await.expect("suspended");
        assert_eq!(suspended.activation.state, ProductActivationState::Suspended);
        assert_eq!(suspended.event.previous_state, ProductActivationState::Active);

        let back = service.reactivate(&pending.id).await.expect("reactivated");
        assert_eq!(back.activation.state, ProductActivationState::Active);
    }
}
