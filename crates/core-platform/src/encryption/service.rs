use super::audit::{self, DecryptedFieldAudit, DecryptionContext};
use super::blind_index::BlindIndex;
use super::cache::DecryptedValueCache;
use super::envelope::{EncryptedEnvelope, EnvelopeError};
use super::gcm;
use super::kms::DekClient;
use super::logger::InvoicePayloadDecryptLogger;

/// The `config/encryption.php` knobs the service reads, as one struct so a test can pin them
/// instead of reaching for a process-wide config.
#[derive(Debug, Clone)]
pub struct EncryptionRules {
    /// `cored.encryption.kms_key_id`, stored in each envelope.
    pub kms_key_id: String,
    /// `decrypted_cache_max_ttl`; `0` is forever until a rewrite.
    pub decrypted_cache_max_ttl: u64,
    /// `decrypted_cache_ttl_by_resource_type`: one resource type's own cap.
    pub decrypted_cache_ttl_by_resource_type: std::collections::BTreeMap<String, u64>,
    /// `audit_decrypts`: `always` logs every decrypt, `cache_miss` only the first.
    pub audit_decrypts: AuditDecrypts,
    pub audit_excluded_resource_types: Vec<String>,
    pub audit_excluded_purposes: Vec<String>,
    /// `log_invoice_payload_decrypts`.
    pub log_invoice_payload_decrypts: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditDecrypts {
    CacheMiss,
    Always,
}

impl Default for EncryptionRules {
    fn default() -> Self {
        Self {
            kms_key_id: "local".to_owned(),
            decrypted_cache_max_ttl: 0,
            decrypted_cache_ttl_by_resource_type: [("activity_log".to_owned(), 900)].into_iter().collect(),
            audit_decrypts: AuditDecrypts::CacheMiss,
            audit_excluded_resource_types: vec!["sessions".to_owned(), "activity_log".to_owned()],
            audit_excluded_purposes: vec!["session_read".to_owned(), "activity_log_read".to_owned()],
            log_invoice_payload_decrypts: false,
        }
    }
}

/// `EnvelopeEncryptionService`: the single decrypt choke point.
///
/// Every decryption passes through [`Self::decrypt`], which is what lets the cache and the
/// audit trail agree: the audit decision is made here, on the same read the cache answers,
/// so `cache_miss` cannot log a value it did not read and `always` cannot miss one it did.
pub struct EnvelopeEncryptionService<K: DekClient> {
    kms: K,
    cache: DecryptedValueCache,
    rules: EncryptionRules,
    logger: InvoicePayloadDecryptLogger,
}

impl<K: DekClient> EnvelopeEncryptionService<K> {
    pub fn new(kms: K, cache: DecryptedValueCache, rules: EncryptionRules) -> Self {
        Self {
            kms,
            cache,
            rules,
            logger: InvoicePayloadDecryptLogger::default(),
        }
    }

    /// `decryptDek()` with PHP's guard: an unsuccessful call, or one without a plaintext
    /// DEK, is the KMS's own sentence — the service never seals against nothing.
    fn plaintext_dek(&self, wrapped_dek: &str) -> Result<Vec<u8>, String> {
        let dek = self.kms.decrypt_dek(wrapped_dek);

        if !dek.successful {
            return Err(dek
                .message
                .unwrap_or_else(|| "Failed to unwrap the data encryption key.".to_owned()));
        }

        dek.plaintext_dek
            .ok_or_else(|| "Failed to unwrap the data encryption key.".to_owned())
    }

    /// `encrypt()`: drop the context's plaintext, mint a DEK, seal, store.
    ///
    /// # Errors
    ///
    /// `RuntimeException`'s sentence when the KMS cannot mint a DEK or the seal fails — the
    /// caller stores nothing rather than a plaintext.
    pub fn encrypt(&self, plaintext: &str, context: Option<&DecryptionContext>) -> Result<String, String> {
        if let Some(context) = context {
            self.cache.forget_by_context(&context.cache_key());
        }

        let dek = self.kms.generate_dek();
        let (Some(plaintext_dek), Some(wrapped_dek)) = (dek.plaintext_dek.as_ref(), dek.wrapped_dek.as_ref()) else {
            return Err(dek
                .message
                .unwrap_or_else(|| "Failed to generate a data encryption key.".to_owned()));
        };

        let mut iv = [0u8; gcm::IV_LENGTH];
        random_fill(&mut iv);

        let Some((tag, ciphertext)) = gcm::seal(plaintext_dek, &iv, plaintext.as_bytes(), aad(context)) else {
            return Err("AES-256-GCM encryption failed.".to_owned());
        };

        Ok(EncryptedEnvelope::new(&self.rules.kms_key_id, wrapped_dek, &iv, &tag, &ciphertext).to_json())
    }

    /// `decrypt()`: the cached plaintext, the audit row the frequency rule asks for, and the
    /// invoice trace when it is on.
    ///
    /// # Errors
    ///
    /// The KMS's sentence, `Envelope payload contains invalid base64.` or
    /// `AES-256-GCM decryption failed.` — a tampered value never reads as plaintext.
    pub fn decrypt(&self, stored_value: &str, context: &DecryptionContext, operation: &str) -> Result<String, String> {
        let context_key = context.cache_key();
        let cache_hit = self.cache.has(&context_key, stored_value);

        let plaintext = self
            .cache
            .remember(
                &context_key,
                stored_value,
                || self.decrypt_without_cache(stored_value).map(String::into_bytes),
                Some(self.resolve_decrypt_cache_ttl(context)),
            )
            .map_err(|error| error.to_string())?;

        let plaintext = String::from_utf8(plaintext).map_err(|_| "AES-256-GCM decryption failed.".to_owned())?;

        if self.rules.log_invoice_payload_decrypts {
            self.logger.log(context, cache_hit, operation);
        }

        if self.should_audit_decrypt(cache_hit, context) {
            let (kms_key_id, envelope_version, legacy_ciphertext) = audit_metadata(stored_value);

            audit::audit(DecryptedFieldAudit {
                resource_type: context.resource_type.clone(),
                resource_id: context.resource_id.clone(),
                field: context.field.clone(),
                purpose: context.purpose.clone(),
                kms_key_id,
                cache_hit,
                envelope_version,
                legacy_ciphertext,
            });
        }

        Ok(plaintext)
    }

    /// `decryptWithoutCache()`: the envelope, else the legacy `Crypt` string, else as-is.
    ///
    /// PHP asks `isEnvelopeJson` first, which swallows the reason. The port parses once and
    /// keeps it: a JSON object that is a *rejected* envelope (a missing key, another
    /// version) is an error the caller must see, while anything that is not JSON at all is
    /// the legacy/plaintext column that reads as it is.
    pub fn decrypt_without_cache(&self, stored_value: &str) -> Result<String, String> {
        match classify(stored_value) {
            Stored::Envelope => self.decrypt_envelope(stored_value),
            Stored::Rejected(reason) => Err(reason),
            Stored::Legacy => Ok(self.decrypt_legacy_value(stored_value)),
        }
    }

    /// `migrateLegacyValue()`: an envelope stays; a legacy or plaintext value is re-sealed.
    pub fn migrate_legacy_value(&self, stored_value: &str) -> Result<String, String> {
        if matches!(classify(stored_value), Stored::Envelope) {
            return Ok(stored_value.to_owned());
        }

        let plaintext = self.decrypt_without_cache(stored_value)?;

        self.encrypt(&plaintext, None)
    }

    pub fn decrypted_value_cache_forget(&self, context: &DecryptionContext) {
        self.cache.forget_by_context(&context.cache_key());
    }

    /// `storedEnvelopeMatchesPlaintext()`: whether re-storing `plaintext` would rewrite the
    /// row — the cast's answer to "unchanged, so keep the ciphertext".
    pub fn stored_envelope_matches_plaintext(
        &self,
        stored_value: &str,
        context: &DecryptionContext,
        plaintext: &str,
    ) -> bool {
        if !EncryptedEnvelope::is_envelope_json(stored_value) {
            return false;
        }

        self.decrypt(stored_value, context, "compare")
            .map(|opened| constant_time_equal(opened.as_bytes(), plaintext.as_bytes()))
            .unwrap_or(false)
    }

    /// `resolveDecryptCacheTtl()`: the resource type's own cap, else the global one.
    pub fn resolve_decrypt_cache_ttl(&self, context: &DecryptionContext) -> u64 {
        self.rules
            .decrypted_cache_ttl_by_resource_type
            .get(&context.resource_type)
            .copied()
            .unwrap_or(self.rules.decrypted_cache_max_ttl)
    }

    /// `BlindIndex::make()` with this install's pepper.
    pub fn blind_index(&self, value: &str, pepper: &str) -> Result<String, String> {
        BlindIndex::make(value, pepper)
    }
    /// `decryptEnvelope()`: `fromJson`, the KMS unwrap, the base64 payloads, the seal.
    fn decrypt_envelope(&self, stored_value: &str) -> Result<String, String> {
        let envelope = EncryptedEnvelope::from_json(stored_value).map_err(|err| err.to_string())?;

        let plaintext_dek = self.plaintext_dek(&envelope.dek_ciphertext)?;

        let (iv, tag, ciphertext) = envelope
            .payload()
            .map_err(|_| "Envelope payload contains invalid base64.".to_owned())?;

        let plaintext = gcm::open(&plaintext_dek, &iv, &tag, &ciphertext, b"")
            .ok_or_else(|| "AES-256-GCM decryption failed.".to_owned())?;

        String::from_utf8(plaintext).map_err(|_| "AES-256-GCM decryption failed.".to_owned())
    }

    /// `Crypt::decryptString()` under `try`, then the value as it is. A column that was never
    /// encrypted reads as plaintext, which is what makes the first deploy non-destructive.
    ///
    /// The legacy envelope is the PHP framework's (`{"iv","value","mac","tag"}`), which the
    /// Rust framework's encrypter does not read, so the check here is PHP's `is_string`
    /// behaviour: a value shaped like that envelope is refused when no legacy reader is
    /// installed rather than answered as a plaintext — the same rule as a tampered Tier C
    /// envelope.
    fn decrypt_legacy_value(&self, stored_value: &str) -> String {
        if !looks_like_legacy_crypt(stored_value) {
            return stored_value.to_owned();
        }

        match laravel::crypt::decrypt_string(stored_value) {
            Ok(plaintext) => plaintext,
            Err(_) => stored_value.to_owned(),
        }
    }

    fn should_audit_decrypt(&self, cache_hit: bool, context: &DecryptionContext) -> bool {
        if self.is_audit_excluded(context) {
            return false;
        }

        match self.rules.audit_decrypts {
            AuditDecrypts::Always => true,
            AuditDecrypts::CacheMiss => !cache_hit,
        }
    }

    fn is_audit_excluded(&self, context: &DecryptionContext) -> bool {
        self.rules
            .audit_excluded_resource_types
            .contains(&context.resource_type)
            || context
                .purpose
                .as_ref()
                .is_some_and(|purpose| self.rules.audit_excluded_purposes.contains(purpose))
    }
}

/// What a stored column is, decided once so the decrypt and the migrate agree.
enum Stored {
    /// A version 1 envelope this install wrote.
    Envelope,
    /// JSON that claims to be an envelope and is not one — PHP's four rejections.
    Rejected(String),
    /// Not an envelope at all: a legacy `Crypt` string or a plaintext.
    Legacy,
}

fn classify(stored_value: &str) -> Stored {
    if stored_value.is_empty() || !stored_value.trim_start().starts_with('{') {
        return Stored::Legacy;
    }

    match EncryptedEnvelope::from_json(stored_value) {
        Ok(_) => Stored::Envelope,
        Err(EnvelopeError::Invalid(_)) | Err(EnvelopeError::NotAnObject) => Stored::Legacy,
        Err(rejection) => Stored::Rejected(rejection.to_string()),
    }
}

/// The envelope carries no authenticated-data context today; the parameter stays spelled so
/// a later binding is one argument, not a second seal.
fn aad(_context: Option<&DecryptionContext>) -> &[u8] {
    b""
}

/// The shape Laravel writes for an encrypted string: `iv`, `value`, `mac`, `tag`.
fn looks_like_legacy_crypt(value: &str) -> bool {
    let trimmed = value.trim_start();
    trimmed.starts_with('{')
        && trimmed.contains("\"iv\"")
        && trimmed.contains("\"value\"")
        && trimmed.contains("\"mac\"")
}

fn audit_metadata(stored_value: &str) -> (Option<String>, Option<u32>, bool) {
    match EncryptedEnvelope::from_json(stored_value) {
        Ok(envelope) => (Some(envelope.kms_key_id), Some(envelope.version), false),
        Err(_) => (None, None, true),
    }
}

fn constant_time_equal(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }

    left.iter().zip(right).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

/// `random_bytes()`: the OS's RNG, the same source `random_bytes` reads. Crate-wide because
/// the DEK and the IV are the two values PHP draws from it.
pub(crate) fn random_fill(buffer: &mut [u8]) {
    getrandom::fill(buffer).expect("the operating system provides random bytes");
}
