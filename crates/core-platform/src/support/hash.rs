//! The one-way hashes PHP writes into a cache key or a token claim.

/// `sha1()` as lowercase hex.
pub fn sha1_hex(value: &str) -> String {
    use sha1::{Digest, Sha1};

    let digest = Sha1::digest(value.as_bytes());

    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_is_the_digest_php_writes() {
        assert_eq!(sha1_hex("abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }
}
