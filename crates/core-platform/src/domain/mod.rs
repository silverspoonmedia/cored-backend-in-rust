//! Domain taxonomy and product access — `App\Support\Domain` + `App\Support\DomainAccess`.
//!
//! Two axes, never collapsed (PHP's own warning):
//!
//! | Axis | Means | Source |
//! | --- | --- | --- |
//! | `kind` (core | product) | module taxonomy — is this foundation or a product surface | `config/domains.php` |
//! | `locked` / `parent` (product only) | lifecycle and composition | `config/domains.php` |
//!
//! `PLATFORM_CORE` is hardcoded, so editing the config cannot make a kernel domain removable.
//! A registry key without a `kind` (PHP's `siblings`) is not a domain and is skipped.
//!
//! Visibility ([`visibility`]) answers a different question — may this user reach the domain
//! right now — and stores its answer in `product_domain_visibilities`. A missing row is
//! Public, so a domain added before the feature stays reachable, which is why the read
//! defaults rather than refusing.

mod activations;
mod names;
mod registry;
mod visibility;

pub use activations::{ActivationStore, Outcome, ProductActivationService};
pub use names::ProductNames;
pub use registry::{DomainEntry, DomainKind, DomainManager, DomainMeta, PLATFORM_CORE, RESERVED};
pub use visibility::{
    AccessStore, DomainAccessService, DomainVisibility, PRIVILEGED_ROLES, SetVisibilityError, VisibilityRow,
    VisibilityTable,
};

/// `DomainAccessService::canAccess()` in the `domain.access:{key}` middleware: Public passes
/// everyone, a Private domain answers the signed-in user's roles/permission, and a guest is
/// told to sign in.
///
/// Returns `Ok(())` to continue, or the envelope the middleware renders —
/// `401 domain-access.auth_required` for a guest, `403 domain-access.forbidden` when the
/// user may not enter. PHP resolves those two keys through `__()`; this returns the key and
/// lets the host's envelope resolve it, so the router never depends on the translation layer.
pub async fn domain_gate(
    domains: &DomainManager,
    store: &dyn AccessStore,
    user_id: Option<&str>,
    product_key: &str,
) -> Result<(), DomainGateRefusal> {
    if !domains.is_registered(product_key) || !domains.is_product(product_key) {
        return Err(DomainGateRefusal::UnknownProduct(product_key.to_owned()));
    }

    if DomainAccessService::can_access(store, user_id, product_key)
        .await
        .map_err(DomainGateRefusal::Store)?
    {
        return Ok(());
    }

    Err(match user_id {
        None => DomainGateRefusal::AuthRequired,
        Some(_) => DomainGateRefusal::Forbidden,
    })
}

/// How a `domain.access:{key}` gate refused — the two keys, the `404` message, or the store.
#[derive(Debug)]
pub enum DomainGateRefusal {
    AuthRequired,
    Forbidden,
    UnknownProduct(String),
    Store(laravel::Error),
}

/// What `product.active:{key}` decided: the door opens, or the refusal PHP spells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProductGate {
    /// Continue to the handler; `created` is the implicit row made on a first miss.
    Allowed,
    /// `401 product-activations.auth_required` — the gate runs before the guard.
    AuthRequired,
    /// `403 product-activations.not_provisioned` — an explicit product with no row.
    NotProvisioned { product: String },
    /// `403 product-activations.unknown_product` — the config names no such product.
    UnknownProduct { product: String },
    /// `403 product-activations.inactive` — a row that is not `Active`.
    Inactive {
        product: String,
        state: crate::product::ProductActivationState,
    },
}

/// `ProductActive::handle()` without the HTTP surface: resolve the row, lazily create an
/// implicit one, and answer the gate.
pub async fn product_gate<S: ActivationStore>(
    activations: &ProductActivationService<S>,
    user_id: Option<&str>,
    product_key: &str,
) -> Result<ProductGate, laravel::Error> {
    let Some(user_id) = user_id else {
        return Ok(ProductGate::AuthRequired);
    };

    let registry = activations.registry();
    if !registry.has(product_key) {
        return Ok(ProductGate::UnknownProduct {
            product: product_key.to_owned(),
        });
    }

    let Some(activation) = activations.find(user_id, product_key).await? else {
        if registry.is_implicit(product_key) {
            activations.ensure_implicit_active(user_id, product_key).await?;

            return Ok(ProductGate::Allowed);
        }

        return Ok(ProductGate::NotProvisioned {
            product: product_key.to_owned(),
        });
    };

    if activation.state.is_usable() {
        return Ok(ProductGate::Allowed);
    }

    Ok(ProductGate::Inactive {
        product: product_key.to_owned(),
        state: activation.state,
    })
}

#[cfg(test)]
mod gate_tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use super::*;
    use crate::domain::activations::tests_support::MemoryStore;
    use crate::product::ProductConfig;
    fn domains() -> DomainManager {
        let mut raw = BTreeMap::new();
        raw.insert(
            "Archivd".to_owned(),
            BTreeMap::from([("kind".to_owned(), "product".to_owned())]),
        );
        DomainManager::from_config(&raw)
    }

    struct Guest;

    #[derive(Default)]
    struct SignedIn {
        rows: Mutex<Vec<VisibilityRow>>,
        roles: Vec<String>,
    }

    #[async_trait::async_trait]
    impl AccessStore for Guest {
        async fn visibilities(&self) -> laravel::Result<Vec<VisibilityRow>> {
            Ok(vec![VisibilityRow {
                product_key: "Archivd".to_owned(),
                visibility: DomainVisibility::Private,
            }])
        }

        async fn save_visibility(&self, _row: &VisibilityRow) -> laravel::Result<()> {
            Ok(())
        }

        async fn has_any_role(&self, _user_id: &str, _roles: &[&str]) -> laravel::Result<bool> {
            Ok(false)
        }

        async fn has_role(&self, _user_id: &str, _role: &str) -> laravel::Result<bool> {
            Ok(false)
        }

        async fn can(&self, _user_id: &str, _permission: &str) -> laravel::Result<bool> {
            Ok(false)
        }
    }

    #[async_trait::async_trait]
    impl AccessStore for SignedIn {
        async fn visibilities(&self) -> laravel::Result<Vec<VisibilityRow>> {
            Ok(self.rows.lock().unwrap().clone())
        }

        async fn save_visibility(&self, row: &VisibilityRow) -> laravel::Result<()> {
            self.rows.lock().unwrap().push(row.clone());
            Ok(())
        }

        async fn has_any_role(&self, _user_id: &str, roles: &[&str]) -> laravel::Result<bool> {
            Ok(roles.iter().any(|role| self.roles.iter().any(|held| held == role)))
        }

        async fn has_role(&self, _user_id: &str, role: &str) -> laravel::Result<bool> {
            Ok(self.roles.iter().any(|held| held == role))
        }

        async fn can(&self, _user_id: &str, _permission: &str) -> laravel::Result<bool> {
            Ok(false)
        }
    }

    #[tokio::test]
    async fn a_guest_is_told_to_sign_in_on_a_private_domain() {
        assert!(matches!(
            domain_gate(&domains(), &Guest, None, "Archivd").await,
            Err(DomainGateRefusal::AuthRequired)
        ));
    }

    #[tokio::test]
    async fn an_unknown_domain_is_named_before_anything_is_asked() {
        assert!(matches!(
            domain_gate(&domains(), &Guest, Some("u1"), "Nope").await,
            Err(DomainGateRefusal::UnknownProduct(product)) if product == "Nope"
        ));
    }

    #[tokio::test]
    async fn a_privileged_role_bypasses_the_private_gate() {
        let admin_rows = Mutex::new(vec![VisibilityRow {
            product_key: "Archivd".to_owned(),
            visibility: DomainVisibility::Private,
        }]);
        let admin = SignedIn {
            rows: admin_rows,
            roles: vec!["Admin".to_owned()],
        };

        assert!(domain_gate(&domains(), &admin, Some("u1"), "Archivd").await.is_ok());
    }

    #[tokio::test]
    async fn a_signed_in_stranger_is_forbidden() {
        let stranger = SignedIn {
            rows: Mutex::new(vec![VisibilityRow {
                product_key: "Archivd".to_owned(),
                visibility: DomainVisibility::Private,
            }]),
            ..SignedIn::default()
        };

        assert!(matches!(
            domain_gate(&domains(), &stranger, Some("u1"), "Archivd").await,
            Err(DomainGateRefusal::Forbidden)
        ));
    }

    fn products() -> BTreeMap<String, ProductConfig> {
        BTreeMap::from([
            (
                "Media".to_owned(),
                ProductConfig {
                    activation_type: Some(crate::product::ProductActivationType::Implicit),
                    ..ProductConfig::default()
                },
            ),
            (
                "Archivd".to_owned(),
                ProductConfig {
                    activation_type: Some(crate::product::ProductActivationType::Explicit),
                    ..ProductConfig::default()
                },
            ),
        ])
    }

    fn activations(store: MemoryStore) -> ProductActivationService<MemoryStore> {
        ProductActivationService::new(crate::product::ProductRegistry::new(products()), store)
    }

    #[tokio::test]
    async fn a_guest_on_the_product_gate_is_unauthorized() {
        assert_eq!(
            product_gate(&activations(MemoryStore::default()), None, "Media")
                .await
                .unwrap(),
            ProductGate::AuthRequired
        );
    }

    #[tokio::test]
    async fn an_implicit_product_opens_on_the_first_miss_and_creates_the_row() {
        let service = activations(MemoryStore::default());

        assert_eq!(
            product_gate(&service, Some("u1"), "Media").await.unwrap(),
            ProductGate::Allowed
        );

        let row = service.find("u1", "Media").await.unwrap().expect("created");
        assert_eq!(row.state, crate::product::ProductActivationState::Active);
    }

    #[tokio::test]
    async fn an_explicit_product_without_a_row_is_not_provisioned() {
        assert_eq!(
            product_gate(&activations(MemoryStore::default()), Some("u1"), "Archivd")
                .await
                .unwrap(),
            ProductGate::NotProvisioned {
                product: "Archivd".to_owned()
            }
        );
    }

    #[tokio::test]
    async fn a_pending_row_is_inactive_and_a_suspended_row_too() {
        let store = MemoryStore::default();
        let service = activations(store);
        let pending = service.provision("u1", "Archivd", "checkout").await.unwrap();

        assert_eq!(
            product_gate(&service, Some("u1"), "Archivd").await.unwrap(),
            ProductGate::Inactive {
                product: "Archivd".to_owned(),
                state: crate::product::ProductActivationState::Pending
            }
        );

        service.approve(&pending.id).await.unwrap();
        assert_eq!(
            product_gate(&service, Some("u1"), "Archivd").await.unwrap(),
            ProductGate::Allowed
        );
    }

    #[tokio::test]
    async fn an_unknown_product_key_is_named() {
        assert_eq!(
            product_gate(&activations(MemoryStore::default()), Some("u1"), "Nope")
                .await
                .unwrap(),
            ProductGate::UnknownProduct {
                product: "Nope".to_owned()
            }
        );
    }
}
