use std::sync::Mutex;

use core_platform::encryption::{
    AuditDecrypts, DecryptedFieldAudit, DecryptedValueCache, DecryptionAuditRecorder, DecryptionContext, DekClient,
    EncryptionRules, EnvelopeEncryptionService, LocalDekClient, clear_audit_recorder, set_audit_recorder,
};
use serde_json::Value;

/// A recorder that keeps what it was told, so the frequency rule is observable.
#[derive(Default)]
struct CollectingRecorder {
    seen: Mutex<Vec<DecryptedFieldAudit>>,
}

impl DecryptionAuditRecorder for &'static CollectingRecorder {
    fn record_field_decrypted(&self, audit: DecryptedFieldAudit) {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(audit);
    }
}

impl CollectingRecorder {
    fn rows(&self) -> Vec<DecryptedFieldAudit> {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// The service shares one audit slot per process, and the suite runs in parallel, so tests
/// that assert the trail take this lock first.
static SLOT: Mutex<()> = Mutex::new(());

fn service(rules: EncryptionRules) -> EnvelopeEncryptionService<LocalDekClient> {
    EnvelopeEncryptionService::new(LocalDekClient::new([5u8; 32]), DecryptedValueCache::default(), rules)
}

fn invoice_context() -> DecryptionContext {
    DecryptionContext::new("invoices", Some("9f1c".to_owned()), "gateway_request_payload")
}

#[test]
fn a_value_seals_and_opens_through_the_envelope() {
    let _slot = SLOT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let service = service(EncryptionRules::default());
    let context = invoice_context();

    let stored = service.encrypt(r#"{"order_id":"A-1"}"#, Some(&context)).expect("seal");
    let envelope: Value = serde_json::from_str(&stored).expect("envelope json");

    assert_eq!(envelope["v"], 1);
    assert_eq!(envelope["alg"], "AES-256-GCM");
    assert_eq!(envelope["kms_key_id"], "local", "the default key id");
    assert!(
        envelope["dek_ciphertext"]
            .as_str()
            .is_some_and(|dek| dek.starts_with("local-dek:")),
        "the local client's marker"
    );
    assert!(envelope["iv"].as_str().is_some_and(|iv| !iv.is_empty()));
    assert_ne!(
        envelope["ciphertext"],
        Value::String(r#"{"order_id":"A-1"}"#.to_owned()),
        "never plaintext"
    );

    assert_eq!(
        service.decrypt(&stored, &context, "read").expect("open"),
        r#"{"order_id":"A-1"}"#
    );
}

#[test]
fn every_seal_uses_a_fresh_dek_and_iv() {
    let service = service(EncryptionRules::default());

    let first: Value = serde_json::from_str(&service.encrypt("same", None).expect("seal")).expect("json");
    let second: Value = serde_json::from_str(&service.encrypt("same", None).expect("seal")).expect("json");

    assert_ne!(
        first["dek_ciphertext"], second["dek_ciphertext"],
        "a fresh DEK per value"
    );
    assert_ne!(first["iv"], second["iv"], "a fresh IV per value");
    assert_ne!(
        first["ciphertext"], second["ciphertext"],
        "so the same plaintext seals differently"
    );
}

#[test]
fn a_tampered_envelope_is_refused_not_answered_as_plaintext() {
    let _slot = SLOT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let service = service(EncryptionRules::default());
    let context = invoice_context();
    let stored = service.encrypt("secret", Some(&context)).expect("seal");

    let mut envelope: Value = serde_json::from_str(&stored).expect("json");
    let ciphertext = envelope["ciphertext"].as_str().expect("ciphertext").to_owned();
    // Flip the last base64 character of the sealed body.
    let mut flipped = ciphertext.clone().into_bytes();
    let last = flipped.len() - 1;
    flipped[last] = if flipped[last] == b'A' { b'B' } else { b'A' };
    envelope["ciphertext"] = Value::String(String::from_utf8(flipped).expect("utf-8"));

    let error = service
        .decrypt(&envelope.to_string(), &context, "read")
        .expect_err("a tampered row is a failure");

    assert_eq!(error, "AES-256-GCM decryption failed.");
}

#[test]
fn the_wrong_dek_is_refused() {
    let _slot = SLOT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let sealer = EnvelopeEncryptionService::new(
        LocalDekClient::new([1u8; 32]),
        DecryptedValueCache::default(),
        EncryptionRules::default(),
    );
    let opener = EnvelopeEncryptionService::new(
        LocalDekClient::new([2u8; 32]),
        DecryptedValueCache::default(),
        EncryptionRules::default(),
    );
    let context = invoice_context();

    // The opener's key did not wrap this DEK, so PHP's local client refuses it by name and
    // the envelope never reaches the seal.
    let stored = sealer.encrypt("secret", Some(&context)).expect("seal");
    assert_eq!(
        opener.decrypt(&stored, &context, "read").expect_err("wrong key"),
        "Invalid wrapped DEK.",
        "PHP's local client names the failing unwrap, and the DEK is never handed back"
    );
}

#[test]
fn a_missing_key_and_a_bad_version_are_named_as_php_names_them() {
    let _slot = SLOT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let service = service(EncryptionRules::default());
    let context = invoice_context();
    let stored = service.encrypt("secret", Some(&context)).expect("seal");

    let mut missing: Value = serde_json::from_str(&stored).expect("json");
    missing.as_object_mut().expect("object").remove("iv");
    assert_eq!(
        service
            .decrypt(&missing.to_string(), &context, "read")
            .expect_err("missing key"),
        "Envelope JSON is missing key [iv]."
    );

    let mut newer: Value = serde_json::from_str(&stored).expect("json");
    newer["v"] = Value::from(2);
    assert_eq!(
        service
            .decrypt(&newer.to_string(), &context, "read")
            .expect_err("version"),
        "Unsupported envelope version."
    );

    // A JSON object that names the wrong key is refused with that key, as PHP's fromJson does.
    let missing_tag: Value = serde_json::from_str(&{
        let mut value: Value = serde_json::from_str(&stored).expect("json");
        value.as_object_mut().expect("object").remove("tag");
        value.to_string()
    })
    .expect("json");

    let error = service
        .decrypt(&missing_tag.to_string(), &context, "read")
        .expect_err("missing tag");
    assert_eq!(error, "Envelope JSON is missing key [tag].");
}

#[test]
fn a_legacy_value_opens_and_migrates() {
    let _slot = SLOT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let service = service(EncryptionRules::default());
    let context = invoice_context();

    assert_eq!(
        service
            .decrypt("plaintext-from-before", &context, "read")
            .expect("open"),
        "plaintext-from-before",
        "a column that was never encrypted reads as it is"
    );

    let migrated = service.migrate_legacy_value("plaintext-from-before").expect("migrate");
    assert!(migrated.starts_with("{\"v\":1"), "{migrated}");
    assert_eq!(
        service.decrypt(&migrated, &context, "read").expect("open"),
        "plaintext-from-before"
    );
    assert_eq!(
        service.migrate_legacy_value(&migrated).expect("already an envelope"),
        migrated,
        "an envelope is returned untouched"
    );
}

#[test]
fn an_unchanged_plaintext_keeps_its_stored_ciphertext() {
    let _slot = SLOT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let service = service(EncryptionRules::default());
    let context = invoice_context();
    let stored = service.encrypt("same", Some(&context)).expect("seal");

    assert!(service.stored_envelope_matches_plaintext(&stored, &context, "same"));
    assert!(!service.stored_envelope_matches_plaintext(&stored, &context, "changed"));
    assert!(
        !service.stored_envelope_matches_plaintext("plaintext", &context, "plaintext"),
        "a plaintext column is never a match"
    );
}

#[test]
fn the_cache_serves_the_second_read_and_the_trail_follows_the_frequency_rule() {
    let slot = SLOT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let recorder: &'static CollectingRecorder = Box::leak(Box::new(CollectingRecorder::default()));
    set_audit_recorder(Box::new(recorder));

    let service = service(EncryptionRules {
        audit_decrypts: AuditDecrypts::CacheMiss,
        ..EncryptionRules::default()
    });
    let context = invoice_context();
    let stored = service.encrypt("secret", Some(&context)).expect("seal");

    service.decrypt(&stored, &context, "read").expect("first");
    service.decrypt(&stored, &context, "read").expect("second");

    let rows = recorder.rows();
    assert_eq!(rows.len(), 1, "cache_miss records only the first decrypt");
    assert_eq!(rows[0].resource_type, "invoices");
    assert_eq!(rows[0].resource_id.as_deref(), Some("9f1c"));
    assert_eq!(rows[0].field, "gateway_request_payload");
    assert_eq!(rows[0].kms_key_id.as_deref(), Some("local"));
    assert_eq!(rows[0].envelope_version, Some(1));
    assert!(!rows[0].cache_hit);
    assert!(!rows[0].legacy_ciphertext);

    // A write drops the cached plaintext, so the next read resolves again — and records again.
    let rewritten = service.encrypt("changed", Some(&context)).expect("seal");
    service.decrypt(&rewritten, &context, "read").expect("third");
    assert_eq!(recorder.rows().len(), 2);

    clear_audit_recorder();
    drop(slot);
}

#[test]
fn always_records_every_decrypt_and_an_excluded_type_records_none() {
    let slot = SLOT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let recorder: &'static CollectingRecorder = Box::leak(Box::new(CollectingRecorder::default()));
    set_audit_recorder(Box::new(recorder));

    let service = service(EncryptionRules {
        audit_decrypts: AuditDecrypts::Always,
        ..EncryptionRules::default()
    });
    let excluded = DecryptionContext::new("activity_log", Some("1".to_owned()), "properties");
    let stored = service.encrypt("{}", Some(&excluded)).expect("seal");
    service.decrypt(&stored, &excluded, "read").expect("read");
    assert_eq!(
        recorder.rows().len(),
        0,
        "no row for an excluded type, so a read of the trail never appends to it"
    );

    let context = invoice_context();
    let stored = service.encrypt("secret", Some(&context)).expect("seal");
    service.decrypt(&stored, &context, "read").expect("first");
    service.decrypt(&stored, &context, "read").expect("second");

    let rows = recorder.rows();
    assert_eq!(rows.len(), 2, "always records the cache hit too");
    assert!(rows.last().expect("row").cache_hit);

    clear_audit_recorder();
    drop(slot);
}

#[test]
fn the_ttl_prefers_the_resource_types_own_cap() {
    let service = service(EncryptionRules::default());

    assert_eq!(
        service.resolve_decrypt_cache_ttl(&invoice_context()),
        0,
        "the global default is forever"
    );
    assert_eq!(
        service.resolve_decrypt_cache_ttl(&DecryptionContext::new("activity_log", None, "properties")),
        900,
        "the audit trail's plaintext is bounded"
    );
}

#[test]
fn minting_a_dek_answers_of_the_right_length() {
    let minted = LocalDekClient::new([0u8; 32]).generate_dek();

    assert!(minted.successful);
    assert_eq!(minted.plaintext_dek.as_ref().map(Vec::len), Some(32));
    assert!(minted.wrapped_dek.is_some());
}
