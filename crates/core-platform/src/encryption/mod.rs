//! Tier C: envelope encryption — `App\Support\Encryption` in `silverspoonmedia/platform`.
//!
//! The stored value is the one thing this module exists to guarantee, so its shape is the
//! contract:
//!
//! | Tier | What the column holds | Who opens it |
//! | --- | --- | --- |
//! | C (today) | [`EncryptedEnvelope`] JSON — a fresh DEK per value, sealed by AES-256-GCM | the KMS unwraps the DEK, then GCM opens it |
//! | Legacy | a framework `Crypt` string (`{"iv":…,"value":…,"mac":…}`) | the app key |
//! | Plaintext | whatever an operator typed before the column was encrypted | nobody |
//!
//! Reading walks all three, so a row written before the column was encrypted still opens;
//! writing only ever produces the first, so a new plaintext cannot appear. A decrypt that
//! fails does not fall back to the raw column — a tampered envelope is a failure, not a
//! plaintext, and answering the ciphertext would hide it.

mod audit;
mod blind_index;
mod cache;
mod envelope;
mod gcm;
mod kms;
mod logger;
mod sensitive_cache;
mod service;

pub use audit::{
    DecryptSourceContext, DecryptedFieldAudit, DecryptionAuditRecorder, DecryptionContext, clear_audit_recorder,
    set_audit_recorder,
};
pub use blind_index::BlindIndex;
pub use cache::{DecryptedValueCache, ciphertext_fingerprint};
pub use envelope::{EncryptedEnvelope, EnvelopeError};
pub use kms::{DekClient, DekResult, KmsFailure, LocalDekClient};
pub use logger::InvoicePayloadDecryptLogger;
pub use sensitive_cache::{DEFAULT_SENSITIVE_PREFIXES, SensitiveCacheValue};
pub use service::{AuditDecrypts, EncryptionRules, EnvelopeEncryptionService};
