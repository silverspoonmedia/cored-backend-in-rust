//! `DecryptionContext`, `DecryptSourceContext`, and the audit recorder contract.
//!
//! A decrypt names the row it served — `resourceType`, `resourceId`, `field` — and that name
//! is two things at once: the cache key, and the label an audit row carries. The recorder
//! stays a trait because the kernel must not import the audit domain that stores the trail;
//! `silverspoonmedia/audit` binds it, and an install without that package resolves nothing
//! and records nothing.

use std::sync::Mutex;

/// `DecryptionContext`: which row, which field, and why it was decrypted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecryptionContext {
    pub resource_type: String,
    pub resource_id: Option<String>,
    pub field: String,
    pub purpose: Option<String>,
}

impl DecryptionContext {
    pub fn new(resource_type: impl Into<String>, resource_id: Option<String>, field: impl Into<String>) -> Self {
        Self {
            resource_type: resource_type.into(),
            resource_id,
            field: field.into(),
            purpose: None,
        }
    }

    pub fn with_purpose(mut self, purpose: impl Into<String>) -> Self {
        self.purpose = Some(purpose.into());
        self
    }

    /// `cacheKey()`: `{resource_type}.{field}.{resource_id}`, `anonymous` for a row without
    /// an ID, so a new row's plaintext never lands under a previous row's key.
    pub fn cache_key(&self) -> String {
        format!(
            "{}.{}.{}",
            self.resource_type,
            self.field,
            self.resource_id.as_deref().unwrap_or("anonymous")
        )
    }
}

/// One decryption that passed the `encryption.audit_decrypts` filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecryptedFieldAudit {
    pub resource_type: String,
    pub resource_id: Option<String>,
    pub field: String,
    pub purpose: Option<String>,
    pub kms_key_id: Option<String>,
    pub cache_hit: bool,
    pub envelope_version: Option<u32>,
    pub legacy_ciphertext: bool,
}

/// `DecryptionAuditRecorder`: what the audit domain implements, and the kernel calls.
pub trait DecryptionAuditRecorder: Send + Sync {
    fn record_field_decrypted(&self, audit: DecryptedFieldAudit);
}

static RECORDER: Mutex<Option<Box<dyn DecryptionAuditRecorder>>> = Mutex::new(None);

/// Bind the trail's implementation — `silverspoonmedia/audit` at boot, a collection in a
/// test. A second bind replaces the first, the way a container instance would. A booted app
/// owns it, so only a test that borrows the slot locally calls this.
#[allow(dead_code)]
pub fn set_audit_recorder(recorder: Box<dyn DecryptionAuditRecorder>) {
    if let Ok(mut slot) = RECORDER.lock() {
        *slot = Some(recorder);
    }
}

/// Unbind, so a test cannot leak its recorder into the next one.
#[allow(dead_code)]
pub fn clear_audit_recorder() {
    if let Ok(mut slot) = RECORDER.lock() {
        *slot = None;
    }
}

pub(super) fn audit(audit: DecryptedFieldAudit) {
    if let Ok(slot) = RECORDER.lock()
        && let Some(recorder) = slot.as_ref()
    {
        recorder.record_field_decrypted(audit);
    }
}

/// `DecryptSourceContext`: a request-scoped stack of labels naming why a decrypt ran —
/// `webhook`, `sync-status`, `checkout` — so the invoice trace can say who asked.
///
/// PHP pushes onto a container instance; the port keeps a thread-local stack, which is the
/// same scope for a request or a queued job and needs no container handle in a plain test.
#[derive(Default)]
pub struct DecryptSourceContext;

thread_local! {
    static SOURCES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl DecryptSourceContext {
    /// `run($source, $callback)`: push, run, pop — the label is visible only inside.
    pub fn run<T>(source: &str, callback: impl FnOnce() -> T) -> T {
        Self::push(source);
        let result = callback();
        Self::pop();
        result
    }

    pub fn push(source: &str) {
        SOURCES.with(|sources| sources.borrow_mut().push(source.to_owned()));
    }

    pub fn pop() {
        SOURCES.with(|sources| {
            sources.borrow_mut().pop();
        });
    }

    /// `labels()`: outermost first, the order a trace reads.
    pub fn labels() -> Vec<String> {
        SOURCES.with(|sources| sources.borrow().clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_key_names_the_row_and_never_collides_on_no_id() {
        assert_eq!(
            DecryptionContext::new("invoices", Some("42".to_owned()), "gateway_request_payload").cache_key(),
            "invoices.gateway_request_payload.42"
        );
        assert_eq!(
            DecryptionContext::new("invoices", None, "gateway_request_payload").cache_key(),
            "invoices.gateway_request_payload.anonymous"
        );
    }

    #[test]
    fn source_labels_stack_and_unwind_in_one_call() {
        assert!(DecryptSourceContext::labels().is_empty());

        let labels = DecryptSourceContext::run("webhook", || {
            DecryptSourceContext::run("sync-status", DecryptSourceContext::labels)
        });

        assert_eq!(labels, vec!["webhook".to_owned(), "sync-status".to_owned()]);
        assert!(DecryptSourceContext::labels().is_empty(), "both labels popped");
    }
}
