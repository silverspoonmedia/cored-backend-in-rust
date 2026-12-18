//! RFC 6238 TOTP, as `pragmarx/google2fa` computes it, and the setup payload the SPA renders.
//!
//! The algorithm is Google Authenticator's: a Base32 secret, a counter of
//! `unix_timestamp / 30`, HMAC-SHA1 over the counter as a big-endian word, dynamic truncation
//! from the low nibble of the last byte, and the result modulo 10⁶ printed with six digits.
//! Verification walks `auth.two_factor.window` steps either side of the counter, so a phone
//! whose clock drifts one step still logs in.
//!
//! The QR code is the piece that has to match: PHP renders it with chillerlan's `QRMarkup`
//! (the bacon backend is not installed), which emits one `<path>` per module type, combining
//! each row's consecutive modules into a single `h{length}` command. The port reproduces that
//! walk exactly — same view box (matrix + 4 module quiet zone), same row compression, same
//! CRLF line ends, same `data:image/svg+xml;base64,` wrapper.

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

use crate::support::base32;

/// The Base32 alphabet RFC 4648 names.
const ALPHABET: &[u8; 32] = base32::ALPHABET;

/// The quiet zone chillerlan draws around the matrix.
const QUIET_ZONE: usize = 4;

/// `generateSecretKey()`: 16 random Base32 characters, 80 bits.
pub fn generate_secret() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the OS random source");

    bytes
        .iter()
        .map(|byte| ALPHABET[(byte & 0x1F) as usize] as char)
        .collect()
}

/// `getQRCodeUrl($company, $holder, $secret)`: the `otpauth://` URI Google Authenticator scans.
///
/// PHP writes it with `rawurlencode` per segment, which is curl's "everything but the
/// unreserved set" rule; the query's separators (`=`, `&`) stay literal.
pub fn otpauth_url(issuer: &str, account: &str, secret: &str) -> String {
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits=6&period=30",
        rawurlencode(issuer),
        rawurlencode(account),
        secret,
        rawurlencode(issuer),
    )
}

/// `verifyKey($secret, $code, $window)`: is `code` the code of a step within `window`?
pub fn verify(secret: &str, code: &str, window: u32, timestamp: i64) -> bool {
    let code = code.trim();
    if code.len() != 6 || !code.chars().all(|character| character.is_ascii_digit()) {
        return false;
    }

    let Ok(code) = code.parse::<u32>() else {
        return false;
    };

    let counter = timestamp / 30;
    for offset in 0..=i64::from(window) {
        if code_of(secret, counter - offset) == Some(code) {
            return true;
        }
        if offset > 0 && code_of(secret, counter + offset) == Some(code) {
            return true;
        }
    }

    false
}

/// `oathHotp($secret, $counter)`: the six-digit code of one step.
fn code_of(secret: &str, counter: i64) -> Option<u32> {
    let key = base32::decode(secret)?;

    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(&key).ok()?;
    mac.update(&(counter as u64).to_be_bytes());
    let digest = mac.finalize().into_bytes();

    let offset = (digest[19] & 0x0F) as usize;
    let binary = (u32::from(digest[offset] & 0x7F) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);

    Some(binary % 1_000_000)
}

/// `rawurlencode`: unreserved characters stay, everything else becomes `%XX`.
fn rawurlencode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }

    out
}

/// `setupPayload($user, $secret)`: `secret`, `qr_code_url`, and the SVG data URL.
pub fn setup_payload(issuer: &str, account: &str, secret: &str) -> serde_json::Value {
    let url = otpauth_url(issuer, account, secret);

    serde_json::json!({
        "secret": secret,
        "qr_code_url": url,
        "qr_code_svg": render_svg(&url),
    })
}

/// chillerlan `QRMarkup::svg()` for this URL: ECC L, automatic version, blank CSS class.
pub fn render_svg(data: &str) -> String {
    const CRLF: &str = "\r\n";

    let code = qrcode::QrCode::with_error_correction_level(data.as_bytes(), qrcode::EcLevel::L)
        .expect("a QR code fits any OTP URI this install mints");
    let matrix = code.to_colors();
    let width = code.width();
    let view = width + QUIET_ZONE * 2;

    // chillerlan's default module values: every light type is `#fff`, every dark type `#000`,
    // and its renderer emits them in type order — light first, then dark.
    let dark: Vec<bool> = matrix.iter().map(|color| *color == qrcode::Color::Dark).collect();

    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" class="qr-svg " style="width: 100%; height: auto;" viewBox="0 0 {view} {view}">{CRLF}<defs></defs>{CRLF}"#
    );

    for module in 0..2 {
        let mut path = String::new();
        for y in 0..view {
            let mut start: Option<usize> = None;
            let mut count = 0usize;
            for x in 0..view {
                let inside = x >= QUIET_ZONE && x < width + QUIET_ZONE && y >= QUIET_ZONE && y < width + QUIET_ZONE;
                let is_dark = inside && dark[(y - QUIET_ZONE) * width + (x - QUIET_ZONE)] == (module == 1);

                if is_dark {
                    count += 1;
                    if start.is_none() {
                        start = Some(x);
                    }
                    if x + 1 < view {
                        continue;
                    }
                }

                if count > 0 {
                    let begin = start.unwrap_or(0);
                    path.push_str(&format!("M{begin} {y} h{count} v1 h-{count}Z "));
                    count = 0;
                    start = None;
                }
            }
        }

        if !path.is_empty() {
            let fill = if module == 1 { "#000" } else { "#fff" };
            svg.push_str(&format!(
                r#"<path class="qr-{module} " stroke="transparent" fill="{fill}" fill-opacity="1" d="{path}" />"#
            ));
        }
    }

    svg.push_str("</svg>");
    svg.push_str(CRLF);

    format!("data:image/svg+xml;base64,{}", base64_of(&svg))
}

fn base64_of(value: &str) -> String {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;

    STANDARD.encode(value.as_bytes())
}

/// `getQRCodeInline($company, $holder, $secret)`: `render_png($url, $secret)`.
pub fn render_png(data: &str, secret: &str) -> String {
    let encoded = base64_of_bytes(&png_bytes(data));

    format!("data:image/png;base64,{encoded}{secret}")
}

fn base64_of_bytes(bytes: &[u8]) -> String {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;

    STANDARD.encode(bytes)
}

/// A PNG of the matrix: `phpqrcode`'s own default — 8-pixel modules, a 4-module quiet zone,
/// black on white, zlib-compressed scanlines.
fn png_bytes(data: &str) -> Vec<u8> {
    const SCALE: usize = 8;

    let code = qrcode::QrCode::with_error_correction_level(data.as_bytes(), qrcode::EcLevel::L)
        .expect("a QR code fits any OTP URI this install mints");
    let matrix = code.to_colors();
    let width = code.width();
    let side = (width + QUIET_ZONE * 2) * SCALE;

    let mut rows = Vec::with_capacity(side * (side * 3 + 1));
    for y in 0..side {
        rows.push(0u8);
        for x in 0..side {
            let module_x = x / SCALE;
            let module_y = y / SCALE;
            let dark = module_x >= QUIET_ZONE
                && module_x < width + QUIET_ZONE
                && module_y >= QUIET_ZONE
                && module_y < width + QUIET_ZONE
                && matrix[(module_y - QUIET_ZONE) * width + (module_x - QUIET_ZONE)] == qrcode::Color::Dark;
            let value = if dark { 0u8 } else { 255 };
            rows.extend_from_slice(&[value, value, value]);
        }
    }

    let mut png = Vec::new();
    png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(side as u32).to_be_bytes());
    ihdr.extend_from_slice(&(side as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    write_chunk(&mut png, b"IHDR", &ihdr);
    write_chunk(&mut png, b"IDAT", &zlib_stored(&rows));
    write_chunk(&mut png, b"IEND", &[]);

    png
}

fn write_chunk(png: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    png.extend_from_slice(&(body.len() as u32).to_be_bytes());
    png.extend_from_slice(kind);
    png.extend_from_slice(body);

    let mut crc = 0xFFFF_FFFFu32;
    for byte in kind.iter().chain(body) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    png.extend_from_slice(&(crc ^ 0xFFFF_FFFF).to_be_bytes());
}

/// A zlib stream in stored blocks: no compressor, so the bytes are the pixels.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut chunks = data.chunks(65_535).peekable();

    if chunks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }

    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        out.push(u8::from(last));
        let length = chunk.len() as u16;
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&(!length).to_le_bytes());
        out.extend_from_slice(chunk);
    }

    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rfc_6238_vectors_land_on_their_counters() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

        assert_eq!(code_of(secret, 0), Some(755_224), "RFC 6238 SHA-1, T = 59");
        assert_eq!(code_of(secret, 1), Some(287_082), "T = 1111111109");
        assert_eq!(code_of(secret, 37_000_000_000 / 30), Some(870_744), "T = 20000000000");
    }

    #[test]
    fn a_code_verifies_inside_the_window_and_not_outside_it() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

        assert!(verify(secret, "287082", 0, 30), "counter 1 at t=30");
        assert!(
            verify(secret, "287082", 1, 60),
            "one step late is still inside the window"
        );
        assert!(!verify(secret, "287082", 0, 90), "and outside it is not");
        assert!(!verify(secret, "12345", 1, 60), "a five-digit code is not a code");
        assert!(!verify(secret, "abcdef", 1, 60));
    }

    #[test]
    fn a_generated_secret_is_sixteen_base32_characters() {
        let secret = generate_secret();

        assert_eq!(secret.len(), 16);
        assert!(secret.chars().all(|character| ALPHABET.contains(&(character as u8))));
        assert_ne!(secret, generate_secret(), "random, not constant");
    }

    #[test]
    fn the_otpauth_url_encodes_the_issuer_and_account_like_rawurlencode() {
        assert_eq!(
            otpauth_url("Cored", "ayu@example.com", "JBSWY3DPEHPK3PXP"),
            "otpauth://totp/Cored:ayu%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=Cored&algorithm=SHA1&digits=6&period=30"
        );
        assert_eq!(rawurlencode("a b+c/d"), "a%20b%2Bc%2Fd");
        assert_eq!(rawurlencode("Ayu Budi"), "Ayu%20Budi");
    }

    #[test]
    fn the_svg_is_the_data_url_chillerlan_writes() {
        let svg = render_svg(&otpauth_url("Cored", "ayu@example.com", "JBSWY3DPEHPK3PXP"));
        let encoded = svg.strip_prefix("data:image/svg+xml;base64,").expect("data url");
        let body = String::from_utf8(
            base64::Engine::decode(&base64::engine::general_purpose::STANDARD, encoded).expect("base64"),
        )
        .expect("utf8");

        assert!(body.starts_with(
            r#"<svg xmlns="http://www.w3.org/2000/svg" class="qr-svg " style="width: 100%; height: auto;" viewBox="0 0 49 49">"#
        ));
        assert!(body.contains("\r\n<defs></defs>\r\n"), "chillerlan's CRLF");
        assert!(body.contains(r##"fill="#fff""##), "the light layer comes first");
        assert!(body.contains(r##"fill="#000""##), "then the dark layer");
        assert!(
            body.ends_with("</svg>\r\n"),
            "and closes with the renderer's own newline"
        );
        assert_eq!(
            body.matches("<path").count(),
            2,
            "this version fits one light and one dark path"
        );
    }

    #[test]
    fn the_setup_payload_carries_the_three_keys_the_spa_reads() {
        let payload = setup_payload("Cored", "ayu@example.com", "JBSWY3DPEHPK3PXP");

        assert_eq!(payload["secret"], "JBSWY3DPEHPK3PXP");
        assert_eq!(
            payload["qr_code_url"],
            otpauth_url("Cored", "ayu@example.com", "JBSWY3DPEHPK3PXP")
        );
        assert!(
            payload["qr_code_svg"]
                .as_str()
                .expect("svg")
                .starts_with("data:image/svg+xml;base64,")
        );
    }
}
