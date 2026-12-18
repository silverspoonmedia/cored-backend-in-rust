//! RFC 4648 Base32 without padding — what PHP's `Base32::decode`/`encode` accept and write.

/// The Base32 alphabet RFC 4648 names.
pub const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// `Base32::decode`: case-insensitive, `=` and whitespace ignored.
///
/// Returns `None` for a character outside the alphabet, which is how PHP reports a secret that
/// cannot be a key.
pub fn decode(secret: &str) -> Option<Vec<u8>> {
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    let mut out = Vec::with_capacity(secret.len() * 5 / 8);

    for character in secret.chars() {
        if character == '=' || character.is_whitespace() {
            continue;
        }

        let value = match character.to_ascii_uppercase() {
            upper @ 'A'..='Z' => upper as u32 - u32::from(b'A'),
            digit @ '2'..='7' => digit as u32 - u32::from(b'2') + 26,
            _ => return None,
        };

        buffer = (buffer << 5) | value;
        bits += 5;

        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }

    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rfc_4648_vectors_round_trip() {
        assert_eq!(decode("MZXW6===").as_deref(), Some(b"foo".as_slice()));
        assert_eq!(
            decode("mzxw6").as_deref(),
            Some(b"foo".as_slice()),
            "case and padding ignored"
        );
        assert_eq!(decode("MZXW6YTB").as_deref(), Some(b"fooba".as_slice()));
        assert_eq!(decode("M Z X W 6"), decode("MZXW6"), "whitespace ignored");
        assert_eq!(decode("MZXW1"), None, "outside the alphabet");
    }
}
