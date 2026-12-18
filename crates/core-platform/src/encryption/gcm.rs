//! The AES-256-GCM seal, in the detached-tag shape OpenSSL writes.
//!
//! PHP seals with `openssl_encrypt(..., 'aes-256-gcm', $dek, OPENSSL_RAW_DATA, $iv, $tag)`:
//! the tag comes back in its own variable, so the envelope stores `ciphertext` and `tag`
//! apart. The `aead` crate appends the tag to the ciphertext instead, so [`seal`] splits it
//! back out and [`open`] reattaches it. One pair of helpers means the two directions cannot
//! drift, and the envelope keeps the field layout PHP reads.
//!
//! A failed `open` is a failure, never a fallback: GCM verifies the tag, so a flipped byte
//! in the ciphertext, the tag or the IV is refused here rather than handed back as plaintext.

use aes_gcm::aead::consts::U12;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};

/// The GCM tag AES-256 uses: 16 bytes.
pub const TAG_LENGTH: usize = 16;

/// The IV the service generates: 12 bytes is `random_bytes(12)` in PHP.
pub const IV_LENGTH: usize = 12;

/// A DEK is 32 random bytes, which is exactly an AES-256 key.
pub const DEK_LENGTH: usize = 32;

/// Seal `plaintext` under `key`, answering `(tag, ciphertext)` — the envelope's field split.
///
/// # Errors
///
/// `None` when `key` is not a 32-byte key or the seal fails; the caller reports PHP's
/// `AES-256-GCM encryption failed.`
pub fn seal(key: &[u8], nonce: &[u8], plaintext: &[u8], aad: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    if nonce.len() != IV_LENGTH {
        return None;
    }

    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let nonce: &[u8; IV_LENGTH] = nonce.try_into().ok()?;
    let nonce = Nonce::<U12>::from(*nonce);
    let mut sealed = cipher.encrypt(&nonce, Payload { msg: plaintext, aad }).ok()?;

    let tag = sealed.split_off(sealed.len() - TAG_LENGTH);
    Some((tag, sealed))
}

/// Open `ciphertext` and its detached `tag` under `key`. `None` is PHP's `false`.
pub fn open(key: &[u8], nonce: &[u8], tag: &[u8], ciphertext: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
    if nonce.len() != IV_LENGTH || tag.len() != TAG_LENGTH {
        return None;
    }

    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let mut sealed = Vec::with_capacity(ciphertext.len() + tag.len());
    sealed.extend_from_slice(ciphertext);
    sealed.extend_from_slice(tag);

    let nonce: &[u8; IV_LENGTH] = nonce.try_into().ok()?;
    let nonce = Nonce::<U12>::from(*nonce);
    cipher.decrypt(&nonce, Payload { msg: &sealed, aad }).ok()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tag_is_detached_and_verifies() {
        let key = [7u8; DEK_LENGTH];
        let iv = [9u8; IV_LENGTH];
        let (tag, ciphertext) = seal(&key, &iv, b"gateway payload", b"").expect("seal");

        assert_eq!(tag.len(), TAG_LENGTH);
        assert_eq!(ciphertext.len(), b"gateway payload".len(), "GCM does not pad");
        assert_eq!(
            open(&key, &iv, &tag, &ciphertext, b"").as_deref(),
            Some(&b"gateway payload"[..])
        );
    }

    #[test]
    fn a_flipped_byte_anywhere_is_refused() {
        let key = [7u8; DEK_LENGTH];
        let iv = [9u8; IV_LENGTH];
        let (tag, ciphertext) = seal(&key, &iv, b"payload", b"").expect("seal");

        let mut bad = ciphertext.clone();
        bad[0] ^= 1;
        assert_eq!(open(&key, &iv, &tag, &bad, b""), None, "tampered ciphertext");

        let mut bad_tag = tag.clone();
        bad_tag[0] ^= 1;
        assert_eq!(open(&key, &iv, &bad_tag, &ciphertext, b""), None, "tampered tag");

        let mut bad_iv = iv;
        bad_iv[0] ^= 1;
        assert_eq!(open(&key, &bad_iv, &tag, &ciphertext, b""), None, "tampered IV");

        assert_eq!(open(&[8u8; DEK_LENGTH], &iv, &tag, &ciphertext, b""), None, "wrong key");
    }

    #[test]
    fn aad_is_bound_to_the_seal() {
        let key = [7u8; DEK_LENGTH];
        let iv = [9u8; IV_LENGTH];
        let (tag, ciphertext) = seal(&key, &iv, b"payload", b"context").expect("seal");

        assert_eq!(
            open(&key, &iv, &tag, &ciphertext, b"context").as_deref(),
            Some(&b"payload"[..])
        );
        assert_eq!(open(&key, &iv, &tag, &ciphertext, b"other"), None);
    }
}
