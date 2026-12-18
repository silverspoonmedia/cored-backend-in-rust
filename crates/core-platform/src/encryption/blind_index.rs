/// `BlindIndex`: the HMAC a lookup column stores so a secret is findable, not readable.
///
/// PHP's `hash_hmac('sha256', mb_strtolower(trim($value)), $pepper)`. The normalization is
/// part of the contract — an index and its lookup must agree — so it lives here, beside the
/// digest, and the pepper is an argument rather than a read, because a caller with no pepper
/// must fail loudly instead of indexing every install the same way.
pub struct BlindIndex;

impl BlindIndex {
    /// # Errors
    ///
    /// `ENCRYPTION_BLIND_INDEX_PEPPER is not configured.` when the pepper is empty.
    pub fn make(value: &str, pepper: &str) -> Result<String, String> {
        if pepper.is_empty() {
            return Err("ENCRYPTION_BLIND_INDEX_PEPPER is not configured.".to_owned());
        }

        use hmac::{Hmac, KeyInit, Mac};
        use sha2::Sha256;

        let mut mac = Hmac::<Sha256>::new_from_slice(pepper.as_bytes()).expect("HMAC accepts any key length");
        mac.update(value.trim().to_lowercase().as_bytes());

        Ok(mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_is_case_and_space_insensitive_by_design() {
        let pepper = "pepper";

        assert_eq!(
            BlindIndex::make("  Buyer@Example.COM  ", pepper).expect("index"),
            BlindIndex::make("buyer@example.com", pepper).expect("index")
        );
    }

    #[test]
    fn another_pepper_indexes_differently() {
        assert_ne!(
            BlindIndex::make("token", "a").expect("index"),
            BlindIndex::make("token", "b").expect("index")
        );
    }

    #[test]
    fn an_unconfigured_pepper_is_refused() {
        assert_eq!(
            BlindIndex::make("token", ""),
            Err("ENCRYPTION_BLIND_INDEX_PEPPER is not configured.".to_owned())
        );
    }
}
