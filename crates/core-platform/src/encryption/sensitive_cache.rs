//! `App\Support\Encryption\Cache\SensitiveCacheValue`: a cache entry that may hold a
//! credential, sealed before it lands and opened only under its own context.
//!
//! Only the prefixes `encryption.sensitive_cache_prefixes` names are sealed; every other key
//! is stored as it was given, so the wrapper is safe to route all reads through. A stored value
//! that is not an envelope is read as plain JSON — that is what a row cached before the
//! column was sealed looks like, and refusing it would log every live 2FA challenge out.

use serde_json::Value;

use super::audit::DecryptionContext;
use super::envelope::EncryptedEnvelope;
use super::kms::DekClient;
use super::service::EnvelopeEncryptionService;

/// The two prefixes PHP ships: the 2FA challenge is the only credential the cache holds.
pub const DEFAULT_SENSITIVE_PREFIXES: [&str; 1] = ["2fa_token:"];

/// `SensitiveCacheValue`.
pub struct SensitiveCacheValue<'a, K: DekClient> {
    pub encryption: &'a EnvelopeEncryptionService<K>,
    pub prefixes: Vec<String>,
}

impl<'a, K: DekClient> SensitiveCacheValue<'a, K> {
    pub fn new(encryption: &'a EnvelopeEncryptionService<K>, prefixes: Vec<String>) -> Self {
        Self { encryption, prefixes }
    }

    /// `isSensitiveKey($key)`: does any configured prefix open the key?
    pub fn is_sensitive_key(&self, key: &str) -> bool {
        self.prefixes.iter().any(|prefix| key.starts_with(prefix))
    }

    /// `wrap($key, $value)`: the envelope for a sensitive array, the value itself otherwise.
    ///
    /// # Errors
    ///
    /// The seal's own sentence, or the serialization that never fails for a JSON value.
    pub fn wrap(&self, key: &str, value: &Value) -> Result<Value, String> {
        if !self.is_sensitive_key(key) || !value.is_array() && !value.is_object() {
            return Ok(value.clone());
        }

        let json = serde_json::to_string(value).map_err(|error| error.to_string())?;
        let sealed = self.encryption.encrypt(&json, Some(&self.context(key)))?;

        Ok(Value::String(sealed))
    }

    /// `unwrap($key, $value)`: the envelope opened as a JSON value, plain JSON passed through,
    /// and `null` for a sealed string that opens to something that is not an array.
    ///
    /// # Errors
    ///
    /// The open's own sentence, which the caller surfaces as the envelope's `500`:
    /// a challenge nobody can read must not be answered as a valid one.
    pub fn unwrap(&self, key: &str, value: &Value) -> Result<Value, String> {
        if !self.is_sensitive_key(key) {
            return Ok(value.clone());
        }

        let Some(stored) = value.as_str() else {
            return Ok(value.clone());
        };

        if !EncryptedEnvelope::is_envelope_json(stored) {
            return Ok(serde_json::from_str(stored).unwrap_or(Value::Null));
        }

        let plaintext = self.encryption.decrypt(stored, &self.context(key), "sensitive_cache")?;

        match serde_json::from_str::<Value>(&plaintext) {
            Ok(decoded) if decoded.is_array() || decoded.is_object() => Ok(decoded),
            _ => Ok(Value::Null),
        }
    }

    /// `context($key)`: `cache.{key}.value` with the `sensitive_cache` purpose.
    pub fn context(&self, key: &str) -> DecryptionContext {
        DecryptionContext::new("cache", Some(key.to_owned()), "value").with_purpose("sensitive_cache")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefixes() -> Vec<String> {
        DEFAULT_SENSITIVE_PREFIXES
            .iter()
            .map(|prefix| (*prefix).to_owned())
            .collect()
    }

    #[test]
    fn only_a_configured_prefix_is_sensitive() {
        let kms = super::super::kms::LocalDekClient::new([0u8; 32]);
        let service = EnvelopeEncryptionService::new(
            kms,
            super::super::cache::DecryptedValueCache::new("test"),
            super::super::service::EncryptionRules::default(),
        );
        let cache = SensitiveCacheValue::new(&service, prefixes());

        assert!(cache.is_sensitive_key("2fa_token:abc"));
        assert!(!cache.is_sensitive_key("navigation.tree.1"));
    }

    #[test]
    fn the_context_names_the_cache_resource() {
        let kms = super::super::kms::LocalDekClient::new([0u8; 32]);
        let service = EnvelopeEncryptionService::new(
            kms,
            super::super::cache::DecryptedValueCache::new("test"),
            super::super::service::EncryptionRules::default(),
        );
        let cache = SensitiveCacheValue::new(&service, prefixes());
        let context = cache.context("2fa_token:x");

        assert_eq!(context.resource_type, "cache");
        assert_eq!(context.field, "value");
        assert_eq!(context.resource_id.as_deref(), Some("2fa_token:x"));
        assert_eq!(context.purpose.as_deref(), Some("sensitive_cache"));
    }
}
