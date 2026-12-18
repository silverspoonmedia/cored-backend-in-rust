//! `DomainAccessService` and `ProductDomainVisibility`.
//!
//! The gate is one question with three answers, in PHP's order: Public passes everyone, a
//! privileged role (`Root`, `Admin`) or the product's beta role passes a signed-in user, and
//! the `access {product} product` permission passes everyone else. A `None` user on a
//! Private domain is `false`, which the middleware answers as `401` rather than `403` — a
//! guest is told to sign in, not refused.
//!
//! The store is a trait, so the service never imports Identity: the host supplies rows and a
//! user's roles/permissions, and a test supplies its own. That is the same shape PHP's
//! `canAccess(?User $user, ...)` takes through `hasAnyRole`/`can`.

use std::collections::BTreeMap;

use super::names::ProductNames;
use super::registry::DomainManager;

/// `DomainVisibility`: the global per-domain flag an operator flips from the admin list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomainVisibility {
    Public,
    Private,
}

impl DomainVisibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
        }
    }

    /// `DomainVisibility::from()` for a stored or submitted string; `None` is PHP's
    /// `ValueError` before it is turned into a 422 by the request's enum rule.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "public" => Some(Self::Public),
            "private" => Some(Self::Private),
            _ => None,
        }
    }

    pub fn is_public(self) -> bool {
        self == Self::Public
    }

    pub fn is_private(self) -> bool {
        self == Self::Private
    }
}

/// One `product_domain_visibilities` row, as the store reads and writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibilityRow {
    pub product_key: String,
    pub visibility: DomainVisibility,
}

/// `product_domain_visibilities`: the table the service caches for one request.
///
/// `async_trait` because a host implementation talks to the database, which makes the two
/// methods await; the port keeps the trait async so a test fake and the real store are
/// interchangeable without a second sync API.
#[async_trait::async_trait]
pub trait VisibilityTable: Send + Sync {
    /// `get(['product_key','visibility'])`: every stored row, key order irrelevant to the map.
    async fn rows(&self) -> laravel::Result<Vec<VisibilityRow>>;

    /// `updateOrCreate(['product_key' => …], ['visibility' => …])`.
    async fn upsert(&self, row: &VisibilityRow) -> laravel::Result<()>;
}

/// The two facts the gate needs about a signed-in user. PHP asks the `User` model; the port
/// asks this, so the kernel never names Identity's model.
#[async_trait::async_trait]
pub trait AccessStore: Send + Sync {
    /// Every stored row, as [`VisibilityTable`] answers them.
    async fn visibilities(&self) -> laravel::Result<Vec<VisibilityRow>>;

    async fn save_visibility(&self, row: &VisibilityRow) -> laravel::Result<()>;

    /// `$user->hasAnyRole($roles)`.
    async fn has_any_role(&self, user_id: &str, roles: &[&str]) -> laravel::Result<bool>;

    /// `$user->hasRole($role)`.
    async fn has_role(&self, user_id: &str, role: &str) -> laravel::Result<bool>;

    /// `$user->can($permission)`.
    async fn can(&self, user_id: &str, permission: &str) -> laravel::Result<bool>;
}

/// `DomainAccessService::PRIVILEGED_ROLES`, in PHP's order.
pub const PRIVILEGED_ROLES: [&str; 2] = ["Root", "Admin"];

/// `DomainAccessService`: visibility read/write, and the gate.
#[derive(Debug, Clone)]
pub struct DomainAccessService {
    domains: DomainManager,
}

impl DomainAccessService {
    pub fn new(domains: DomainManager) -> Self {
        Self { domains }
    }

    pub fn domains(&self) -> &DomainManager {
        &self.domains
    }

    /// `visibilityFor()`: a domain without a row is Public, which is what keeps a domain
    /// added before the feature reachable.
    pub async fn visibility_for(store: &dyn AccessStore, product_key: &str) -> laravel::Result<DomainVisibility> {
        let rows = store.visibilities().await?;

        Ok(Self::from_rows(&rows)
            .get(product_key)
            .copied()
            .unwrap_or(DomainVisibility::Public))
    }

    /// `setVisibility()`: refuse a key that is not a registered product, then upsert and
    /// forget this request's cache.
    pub async fn set_visibility(
        &self,
        store: &dyn AccessStore,
        product_key: &str,
        visibility: DomainVisibility,
    ) -> Result<(), SetVisibilityError> {
        if !self.domains.is_registered(product_key) || !self.domains.is_product(product_key) {
            return Err(SetVisibilityError::NotAProduct(product_key.to_owned()));
        }

        store
            .save_visibility(&VisibilityRow {
                product_key: product_key.to_owned(),
                visibility,
            })
            .await
            .map_err(SetVisibilityError::Store)?;

        Ok(())
    }

    /// `canAccess()`: Public → true, a signed-in user → roles, then the permission.
    pub async fn can_access(
        store: &dyn AccessStore,
        user_id: Option<&str>,
        product_key: &str,
    ) -> laravel::Result<bool> {
        if Self::visibility_for(store, product_key).await?.is_public() {
            return Ok(true);
        }

        let Some(user_id) = user_id else {
            return Ok(false);
        };

        if store.has_any_role(user_id, &PRIVILEGED_ROLES).await? {
            return Ok(true);
        }

        if store.has_role(user_id, &ProductNames::beta_role(product_key)).await? {
            return Ok(true);
        }

        store.can(user_id, &ProductNames::access_permission(product_key)).await
    }

    /// `all()`: every stored row keyed by product, in key order.
    pub async fn all(store: &dyn AccessStore) -> laravel::Result<BTreeMap<String, DomainVisibility>> {
        Ok(Self::from_rows(&store.visibilities().await?))
    }

    fn from_rows(rows: &[VisibilityRow]) -> BTreeMap<String, DomainVisibility> {
        rows.iter()
            .map(|row| (row.product_key.clone(), row.visibility))
            .collect()
    }
}

/// Why `setVisibility()` refused: PHP throws `InvalidArgumentException` for the first and
/// lets the store's exception out for the second.
#[derive(Debug, Clone)]
pub enum SetVisibilityError {
    NotAProduct(String),
    Store(laravel::Error),
}

impl PartialEq for SetVisibilityError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::NotAProduct(left), Self::NotAProduct(right)) => left == right,
            (Self::Store(left), Self::Store(right)) => left.to_string() == right.to_string(),
            _ => false,
        }
    }
}

impl std::fmt::Display for SetVisibilityError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAProduct(product) => write!(formatter, "[{product}] is not a registered product domain."),
            Self::Store(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for SetVisibilityError {}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::domain::registry::DomainMeta;

    /// A store that answers from memory: visibility rows plus a user's roles/permissions.
    #[derive(Default)]
    struct FakeStore {
        rows: Mutex<Vec<VisibilityRow>>,
        roles: Mutex<BTreeMap<String, Vec<String>>>,
        permissions: Mutex<BTreeMap<String, Vec<String>>>,
    }

    impl FakeStore {
        fn with_private(product_key: &str) -> Self {
            let rows = vec![VisibilityRow {
                product_key: product_key.to_owned(),
                visibility: DomainVisibility::Private,
            }];
            Self {
                rows: Mutex::new(rows),
                ..Self::default()
            }
        }

        fn grant_role(&self, user_id: &str, role: &str) {
            self.roles
                .lock()
                .expect("roles")
                .entry(user_id.to_owned())
                .or_default()
                .push(role.to_owned());
        }

        fn grant_permission(&self, user_id: &str, permission: &str) {
            self.permissions
                .lock()
                .expect("permissions")
                .entry(user_id.to_owned())
                .or_default()
                .push(permission.to_owned());
        }
    }

    #[async_trait::async_trait]
    impl AccessStore for FakeStore {
        async fn visibilities(&self) -> laravel::Result<Vec<VisibilityRow>> {
            Ok(self.rows.lock().expect("rows").clone())
        }

        async fn save_visibility(&self, row: &VisibilityRow) -> laravel::Result<()> {
            let mut rows = self.rows.lock().expect("rows");
            match rows.iter_mut().find(|existing| existing.product_key == row.product_key) {
                Some(existing) => *existing = row.clone(),
                None => rows.push(row.clone()),
            }
            Ok(())
        }

        async fn has_any_role(&self, user_id: &str, roles: &[&str]) -> laravel::Result<bool> {
            let held = self.roles.lock().expect("roles");
            let held = held.get(user_id).cloned().unwrap_or_default();
            Ok(roles.iter().any(|role| held.iter().any(|held| held == role)))
        }

        async fn has_role(&self, user_id: &str, role: &str) -> laravel::Result<bool> {
            Ok(self
                .roles
                .lock()
                .expect("roles")
                .get(user_id)
                .is_some_and(|roles| roles.iter().any(|held| held == role)))
        }

        async fn can(&self, user_id: &str, permission: &str) -> laravel::Result<bool> {
            Ok(self
                .permissions
                .lock()
                .expect("permissions")
                .get(user_id)
                .is_some_and(|permissions| permissions.iter().any(|held| held == permission)))
        }
    }

    fn service() -> DomainAccessService {
        let mut raw = std::collections::BTreeMap::new();
        raw.insert(
            "Archivd".to_owned(),
            [("kind".to_owned(), "product".to_owned())]
                .into_iter()
                .collect::<DomainMeta>(),
        );
        raw.insert(
            "Identity".to_owned(),
            [("kind".to_owned(), "core".to_owned())]
                .into_iter()
                .collect::<DomainMeta>(),
        );

        DomainAccessService::new(DomainManager::from_config(&raw))
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
    }

    #[test]
    fn a_domain_without_a_row_is_public() {
        runtime().block_on(async {
            let store = FakeStore::default();

            assert_eq!(
                DomainAccessService::visibility_for(&store, "Archivd").await.unwrap(),
                DomainVisibility::Public
            );
        });
    }

    #[test]
    fn a_public_domain_passes_a_guest_and_a_private_one_does_not() {
        runtime().block_on(async {
            let store = FakeStore::with_private("Archivd");

            assert!(DomainAccessService::can_access(&store, None, "Other").await.unwrap());
            assert!(!DomainAccessService::can_access(&store, None, "Archivd").await.unwrap());
        });
    }

    #[test]
    fn a_privileged_role_or_the_beta_role_or_the_permission_passes_a_private_domain() {
        runtime().block_on(async {
            let store = FakeStore::with_private("Archivd");
            assert!(
                !DomainAccessService::can_access(&store, Some("u1"), "Archivd")
                    .await
                    .unwrap()
            );

            store.grant_role("root", "Root");
            assert!(
                DomainAccessService::can_access(&store, Some("root"), "Archivd")
                    .await
                    .unwrap()
            );

            store.grant_role("admin", "Admin");
            assert!(
                DomainAccessService::can_access(&store, Some("admin"), "Archivd")
                    .await
                    .unwrap()
            );

            store.grant_role("beta", "Beta tester Archivd");
            assert!(
                DomainAccessService::can_access(&store, Some("beta"), "Archivd")
                    .await
                    .unwrap()
            );

            store.grant_permission("paying", "access archivd product");
            assert!(
                DomainAccessService::can_access(&store, Some("paying"), "Archivd")
                    .await
                    .unwrap()
            );
        });
    }

    #[test]
    fn a_non_product_key_cannot_have_a_visibility() {
        runtime().block_on(async {
            let store = FakeStore::default();

            assert_eq!(
                service()
                    .set_visibility(&store, "Identity", DomainVisibility::Private)
                    .await,
                Err(SetVisibilityError::NotAProduct("Identity".to_owned()))
            );
            assert_eq!(
                service()
                    .set_visibility(&store, "Unknown", DomainVisibility::Private)
                    .await,
                Err(SetVisibilityError::NotAProduct("Unknown".to_owned()))
            );
            assert!(
                service()
                    .set_visibility(&store, "Archivd", DomainVisibility::Private)
                    .await
                    .is_ok()
            );
            assert_eq!(
                DomainAccessService::visibility_for(&store, "Archivd").await.unwrap(),
                DomainVisibility::Private
            );
        });
    }

    #[test]
    fn the_stored_value_round_trips_through_php_spelling() {
        assert_eq!(DomainVisibility::parse("public"), Some(DomainVisibility::Public));
        assert_eq!(DomainVisibility::parse("private"), Some(DomainVisibility::Private));
        assert_eq!(DomainVisibility::parse("Private"), None, "PHP's enum is exact");
        assert_eq!(DomainVisibility::Private.as_str(), "private");
    }
}
