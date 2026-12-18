use laravel::config::Section;

/// Tier C's knobs, read from `config/encryption.php`.
#[derive(Debug, Clone, Section)]
pub struct Encryption {
    /// `oci.kms_key_id`, stamped into every envelope this install writes.
    #[env("OCI_KMS_KEY_ID", default = "local")]
    pub kms_key_id: String,

    /// `ENCRYPTION_DECRYPTED_CACHE_MAX_TTL`; `0` is forever until a rewrite.
    #[env("ENCRYPTION_DECRYPTED_CACHE_MAX_TTL", default = 0)]
    pub decrypted_cache_max_ttl: u64,

    /// `always` logs every decrypt, `cache_miss` only the first per ciphertext.
    #[env("ENCRYPTION_AUDIT_DECRYPTS", default = "cache_miss")]
    pub audit_decrypts: String,

    /// `ENCRYPTION_LOG_INVOICE_PAYLOAD_DECRYPTS`.
    #[env("ENCRYPTION_LOG_INVOICE_PAYLOAD_DECRYPTS", default = false)]
    pub log_invoice_payload_decrypts: bool,

    /// `ENCRYPTION_BLIND_INDEX_PEPPER`; must stay stable per environment.
    #[env("ENCRYPTION_BLIND_INDEX_PEPPER", default = "")]
    pub blind_index_pepper: String,

    /// `APP_KEY`: the bytes `local-dek:` wraps under when no KMS is bound.
    #[env("APP_KEY", default = "")]
    pub app_key: String,
}
