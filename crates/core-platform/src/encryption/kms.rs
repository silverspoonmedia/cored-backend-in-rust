use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;

/// `OciKmsFailureCategory`: why a KMS call failed, kept so a caller can tell a misconfigured
/// client from a transient upstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KmsFailure {
    Configuration,
    Unknown,
}

/// `OciKmsDekResult`: one KMS answer — a plaintext DEK and the wrapped form to store, or a
/// failure with the sentence the caller rethrows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DekResult {
    pub successful: bool,
    pub plaintext_dek: Option<Vec<u8>>,
    pub wrapped_dek: Option<String>,
    pub message: Option<String>,
    pub category: Option<KmsFailure>,
}

impl DekResult {
    pub fn success(plaintext_dek: Vec<u8>, wrapped_dek: String) -> Self {
        Self {
            successful: true,
            plaintext_dek: Some(plaintext_dek),
            wrapped_dek: Some(wrapped_dek),
            message: None,
            category: None,
        }
    }

    pub fn failure(category: KmsFailure, message: impl Into<String>) -> Self {
        Self {
            successful: false,
            plaintext_dek: None,
            wrapped_dek: None,
            message: Some(message.into()),
            category: Some(category),
        }
    }
}

/// `KmsDekClientInterface`: mint a DEK and unwrap one, so a KMS-backed install swaps this
/// one object and the service never learns where the key lives.
pub trait DekClient: Send + Sync {
    fn generate_dek(&self) -> DekResult;

    fn decrypt_dek(&self, wrapped_dek: &str) -> DekResult;
}

/// `LocalKmsDekClient`: the stand-in an install without a KMS (and every test) uses.
///
/// PHP wraps with `Crypt::encryptString` under `APP_KEY`; the Rust host's `Crypt` renders a
/// different envelope, so the DEK is wrapped here instead — an HMAC-SHA256 seal under the
/// same key, over the DEK and a fixed label, so a wrapped DEK from another install cannot
/// open. The marker prefix stays PHP's `local-dek:`, which is what tells the two apart.
pub struct LocalDekClient {
    seal_key: Vec<u8>,
}

const WRAP_PREFIX: &str = "local-dek:";
const WRAP_LABEL: &[u8] = b"cored.local-dek.v1";

impl LocalDekClient {
    /// A client sealing with `key` — the app key, in production the same 32 bytes `APP_KEY`
    /// decodes to.
    pub fn new(key: impl AsRef<[u8]>) -> Self {
        Self {
            seal_key: key.as_ref().to_vec(),
        }
    }

    fn seal(&self, dek: &[u8]) -> String {
        use hmac::{Hmac, KeyInit, Mac};
        use sha2::Sha256;

        let mut mac = Hmac::<Sha256>::new_from_slice(&self.seal_key).expect("HMAC accepts any key length");
        mac.update(WRAP_LABEL);
        mac.update(dek);
        let tag = mac.finalize().into_bytes();

        BASE64.encode([tag.as_slice(), dek].concat())
    }

    fn unseal(&self, wrapped: &str) -> Option<Vec<u8>> {
        use hmac::{Hmac, KeyInit, Mac};
        use sha2::Sha256;

        let sealed = BASE64.decode(wrapped).ok()?;
        if sealed.len() <= 32 {
            return None;
        }

        let (tag, dek) = sealed.split_at(32);
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.seal_key).ok()?;
        mac.update(WRAP_LABEL);
        mac.update(dek);
        mac.verify_slice(tag).ok()?;

        Some(dek.to_vec())
    }
}

impl DekClient for LocalDekClient {
    fn generate_dek(&self) -> DekResult {
        let mut plaintext = vec![0u8; super::gcm::DEK_LENGTH];
        super::service::random_fill(&mut plaintext);
        let wrapped = format!("{WRAP_PREFIX}{}", self.seal(&plaintext));

        DekResult::success(plaintext, wrapped)
    }

    fn decrypt_dek(&self, wrapped_dek: &str) -> DekResult {
        let Some(sealed) = wrapped_dek.strip_prefix(WRAP_PREFIX) else {
            return DekResult::failure(KmsFailure::Configuration, "Wrapped DEK is not in local test format.");
        };

        match self.unseal(sealed) {
            Some(dek) if dek.len() == super::gcm::DEK_LENGTH => DekResult::success(dek, wrapped_dek.to_owned()),
            Some(_) => DekResult::failure(KmsFailure::Unknown, "Invalid plaintext DEK length."),
            None => DekResult::failure(KmsFailure::Unknown, "Invalid wrapped DEK."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_dek_round_trips_under_its_own_key() {
        let client = LocalDekClient::new([3u8; 32]);
        let minted = client.generate_dek();

        assert!(minted.successful);
        assert_eq!(minted.plaintext_dek.as_ref().map(Vec::len), Some(32));
        assert!(
            minted
                .wrapped_dek
                .as_deref()
                .is_some_and(|wrapped| wrapped.starts_with(WRAP_PREFIX))
        );

        let unwrapped = client.decrypt_dek(minted.wrapped_dek.as_deref().expect("wrapped"));
        assert_eq!(unwrapped.plaintext_dek, minted.plaintext_dek);
    }

    #[test]
    fn another_install_cannot_open_a_wrapped_dek() {
        let mine = LocalDekClient::new([3u8; 32]).generate_dek();
        let theirs = LocalDekClient::new([4u8; 32]).decrypt_dek(mine.wrapped_dek.as_deref().expect("wrapped"));

        assert!(!theirs.successful);
        assert_eq!(theirs.category, Some(KmsFailure::Unknown));
    }

    #[test]
    fn a_foreign_format_is_a_configuration_failure() {
        let answer = LocalDekClient::new([3u8; 32]).decrypt_dek("ocid1.wrapped");

        assert!(!answer.successful);
        assert_eq!(answer.category, Some(KmsFailure::Configuration));
        assert_eq!(
            answer.message.as_deref(),
            Some("Wrapped DEK is not in local test format.")
        );
    }
}
