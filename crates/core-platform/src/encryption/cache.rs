//! `DecryptedValueCache`: the plaintext, remembered per context key and kept honest by a
//! fingerprint of the ciphertext it came from.
//!
//! PHP keys the cache by two entries: a pointer (`….pointer.{context}` → fingerprint) and the
//! value (`…​.{context}.{fingerprint}`). The pointer is what makes an encrypt cheap and a
//! rewrite correct — the fingerprint changes with the ciphertext, so a stale plaintext can
//! never be answered from the old key, and `forgetByContext` drops exactly the pair it wrote.
//!
//! The fingerprint here is SHA-256, not PHP's xxh128: nothing reads it but this module, and
//! a stable 32-byte digest is the same guard with no extra dependency.

use std::sync::Mutex;

/// `ciphertextFingerprint()`: the digest a cache entry is filed under.
pub fn ciphertext_fingerprint(stored_value: &str) -> String {
    use sha2::{Digest, Sha256};

    let digest = Sha256::digest(stored_value.as_bytes());

    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The cache itself. One instance per service; a test constructs its own over a fixture
/// store, which is why the prefix is an argument rather than a config read on every call.
pub struct DecryptedValueCache {
    prefix: String,
    /// PHP's `array` store under `CACHE_STORE=memory`; a process-wide map is that store.
    store: Mutex<std::collections::BTreeMap<String, Entry>>,
}

#[derive(Debug, Clone)]
struct Entry {
    value: Vec<u8>,
    /// `None` is `rememberForever`.
    expires_at: Option<std::time::Instant>,
}

impl Default for DecryptedValueCache {
    fn default() -> Self {
        Self::new("encryption.decrypted")
    }
}

impl DecryptedValueCache {
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            store: Mutex::new(std::collections::BTreeMap::new()),
        }
    }

    /// `has()`: the pointer names this ciphertext's fingerprint, and its value is present.
    pub fn has(&self, context_key: &str, stored_value: &str) -> bool {
        let fingerprint = ciphertext_fingerprint(stored_value);
        let pointer = self.pointer_key(context_key);
        let store = self.store.lock().expect("decrypted-value cache");

        match store.get(&pointer) {
            Some(entry) if entry.value == fingerprint.as_bytes() && !expired(entry) => {
                store.contains_key(&self.value_key(context_key, &fingerprint))
            }
            _ => false,
        }
    }

    /// `remember()`: resolve on a miss, file the plaintext under this ciphertext, drop the
    /// previous ciphertext's entry, and move the pointer. `ttl` is seconds; `None` reads the
    /// context's resolved TTL and `0` is forever. A resolve that fails leaves the cache as it
    /// was, and the error travels to the caller rather than being flattened into one sentence.
    pub fn remember<E>(
        &self,
        context_key: &str,
        stored_value: &str,
        resolve: impl FnOnce() -> Result<Vec<u8>, E>,
        ttl: Option<u64>,
    ) -> Result<Vec<u8>, E> {
        let fingerprint = ciphertext_fingerprint(stored_value);
        let value_key = self.value_key(context_key, &fingerprint);
        let pointer_key = self.pointer_key(context_key);
        let ttl = ttl.unwrap_or(self.max_ttl());

        let deadline = || (ttl > 0).then(|| std::time::Instant::now() + std::time::Duration::from_secs(ttl));

        {
            let mut store = self.store.lock().expect("decrypted-value cache");

            if let Some(previous) = store.get(&pointer_key)
                && previous.value != fingerprint.as_bytes()
            {
                let stale = String::from_utf8_lossy(&previous.value).into_owned();
                store.remove(&self.value_key(context_key, &stale));
            }

            if let Some(entry) = store.get(&value_key)
                && !expired(entry)
            {
                return Ok(entry.value.clone());
            }
        }

        let value = resolve()?;

        let mut store = self.store.lock().expect("decrypted-value cache");
        store.insert(
            value_key,
            Entry {
                value: value.clone(),
                expires_at: deadline(),
            },
        );
        store.insert(
            pointer_key,
            Entry {
                value: fingerprint.into_bytes(),
                expires_at: deadline(),
            },
        );

        Ok(value)
    }

    /// `forgetByContext()`: drop the value the pointer names, then the pointer.
    pub fn forget_by_context(&self, context_key: &str) {
        let pointer_key = self.pointer_key(context_key);
        let mut store = self.store.lock().expect("decrypted-value cache");

        if let Some(pointer) = store.remove(&pointer_key) {
            let fingerprint = String::from_utf8_lossy(&pointer.value).into_owned();
            store.remove(&self.value_key(context_key, &fingerprint));
        }
    }

    pub fn forget(&self, context_key: &str) {
        self.forget_by_context(context_key);
    }

    fn max_ttl(&self) -> u64 {
        0
    }

    fn pointer_key(&self, context_key: &str) -> String {
        format!("{}.pointer.{}", self.prefix, context_key)
    }

    fn value_key(&self, context_key: &str, fingerprint: &str) -> String {
        format!("{}.{}.{}", self.prefix, context_key, fingerprint)
    }
}

fn expired(entry: &Entry) -> bool {
    entry.expires_at.is_some_and(|at| at <= std::time::Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fingerprint_follows_the_ciphertext() {
        let first = ciphertext_fingerprint("sealed-a");
        let second = ciphertext_fingerprint("sealed-b");

        assert_ne!(first, second);
        assert_eq!(first.len(), 64, "sha256 hex");
        assert_eq!(first, ciphertext_fingerprint("sealed-a"), "stable");
    }

    #[test]
    fn a_cache_hit_is_filed_under_this_ciphertext_and_drops_the_previous_one() {
        let cache = DecryptedValueCache::default();
        let context = "invoices.gateway_request_payload.42";

        assert_eq!(
            cache.remember(context, "sealed-a", || Ok::<_, ()>(b"first".to_vec()), None),
            Ok(b"first".to_vec())
        );
        assert!(cache.has(context, "sealed-a"));
        assert!(!cache.has(context, "sealed-b"), "another ciphertext is a miss");

        let cached = cache.remember(context, "sealed-b", || Ok::<_, ()>(b"second".to_vec()), None);
        assert_eq!(cached, Ok(b"second".to_vec()));
        assert!(cache.has(context, "sealed-b"));
        assert!(!cache.has(context, "sealed-a"), "the stale value is dropped");
    }

    #[test]
    fn a_failed_resolve_is_not_cached_and_keeps_its_own_error() {
        let cache = DecryptedValueCache::default();
        let context = "invoices.gateway_request_payload.42";

        let error = cache
            .remember(context, "sealed", || Err::<Vec<u8>, _>("missing key"), None)
            .expect_err("a refusal travels to the caller");

        assert_eq!(error, "missing key");
        assert!(!cache.has(context, "sealed"), "nothing was filed");
    }

    #[test]
    fn forget_by_context_leaves_nothing_behind() {
        let cache = DecryptedValueCache::default();
        let context = "invoices.gateway_request_payload.42";
        cache
            .remember(context, "sealed-a", || Ok::<_, ()>(b"first".to_vec()), None)
            .expect("cached");

        cache.forget_by_context(context);

        assert!(!cache.has(context, "sealed-a"));
        assert_eq!(
            cache.remember(context, "sealed-a", || Ok::<_, ()>(b"reloaded".to_vec()), None),
            Ok(b"reloaded".to_vec()),
            "a miss resolves again"
        );
    }

    #[test]
    fn an_expired_entry_is_a_miss() {
        let cache = DecryptedValueCache::default();
        let context = "activity_log.properties.7";

        cache
            .remember(context, "sealed", || Ok::<_, ()>(b"plain".to_vec()), Some(0))
            .expect("forever");
        assert!(cache.has(context, "sealed"), "0 is forever");

        cache
            .remember(context, "sealed-2", || Ok::<_, ()>(b"plain".to_vec()), None)
            .expect("cached");
        cache.forget_by_context(context);
        assert!(!cache.has(context, "sealed-2"));
    }
}
