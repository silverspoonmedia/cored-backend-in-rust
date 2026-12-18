use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Map, Value, json};

/// `EncryptedEnvelope`: what a Tier C column stores, and the only thing that may open it.
///
/// The field names are the stored JSON's keys — `v`, `alg`, `kms_key_id`, `dek_ciphertext`,
/// `iv`, `tag`, `ciphertext` — because a row written by PHP is read by the port and back.
/// `iv`, `tag` and `ciphertext` are one base64 string each, not arrays: a `serde_json` byte
/// array would render as `[1,2,…]` and break that round trip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptedEnvelope {
    pub version: u32,
    pub algorithm: String,
    pub kms_key_id: String,
    pub dek_ciphertext: String,
    pub iv: String,
    pub tag: String,
    pub ciphertext: String,
}

/// `Envelope JSON is invalid: …` / `Envelope JSON must decode to an object.` / the missing
/// key's name / `Unsupported envelope version.` — PHP's four rejections, in its order.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnvelopeError {
    #[error("Envelope JSON is invalid: {0}")]
    Invalid(String),
    #[error("Envelope JSON must decode to an object.")]
    NotAnObject,
    #[error("Envelope JSON is missing key [{0}].")]
    MissingKey(String),
    #[error("Unsupported envelope version.")]
    UnsupportedVersion,
}

/// What `payload()` answers: the three decoded parts, in the order the seal reads them.
pub type EnvelopePayload = (Vec<u8>, Vec<u8>, Vec<u8>);

const KEYS: [&str; 7] = ["v", "alg", "kms_key_id", "dek_ciphertext", "iv", "tag", "ciphertext"];

impl EncryptedEnvelope {
    /// The one version this install writes and reads.
    pub const VERSION: u32 = 1;

    /// `AES-256-GCM`, spelled as OpenSSL spells it, so PHP and Rust name the same algorithm.
    pub const ALGORITHM: &'static str = "AES-256-GCM";

    /// The version 1 envelope: a fresh DEK, one 12-byte IV, the GCM tag and the sealed body.
    pub fn new(kms_key_id: &str, dek_ciphertext: &str, iv: &[u8], tag: &[u8], ciphertext: &[u8]) -> Self {
        Self {
            version: Self::VERSION,
            algorithm: Self::ALGORITHM.to_owned(),
            kms_key_id: kms_key_id.to_owned(),
            dek_ciphertext: dek_ciphertext.to_owned(),
            iv: BASE64.encode(iv),
            tag: BASE64.encode(tag),
            ciphertext: BASE64.encode(ciphertext),
        }
    }

    /// `toArray()`: the stored keys in PHP's order, so a byte comparison reads the same.
    pub fn to_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("v".to_owned(), json!(self.version));
        object.insert("alg".to_owned(), Value::String(self.algorithm.clone()));
        object.insert("kms_key_id".to_owned(), Value::String(self.kms_key_id.clone()));
        object.insert("dek_ciphertext".to_owned(), Value::String(self.dek_ciphertext.clone()));
        object.insert("iv".to_owned(), Value::String(self.iv.clone()));
        object.insert("tag".to_owned(), Value::String(self.tag.clone()));
        object.insert("ciphertext".to_owned(), Value::String(self.ciphertext.clone()));

        Value::Object(object)
    }

    /// `toJson()`: compact, keys in the order above.
    pub fn to_json(&self) -> String {
        self.to_value().to_string()
    }

    /// `fromJson()`: the object, every key present, the version this install reads.
    pub fn from_json(json: &str) -> Result<Self, EnvelopeError> {
        let value: Value = serde_json::from_str(json).map_err(|err| EnvelopeError::Invalid(err.to_string()))?;
        let object = value.as_object().ok_or(EnvelopeError::NotAnObject)?;

        for key in KEYS {
            if !object.contains_key(key) {
                return Err(EnvelopeError::MissingKey(key.to_owned()));
            }
        }

        // `(int) $data['v'] !== 1`: a float or a numeric string is the version PHP reads.
        let version = object.get("v").and_then(Value::as_u64).unwrap_or_default() as u32;
        if version != Self::VERSION {
            return Err(EnvelopeError::UnsupportedVersion);
        }

        let text = |key: &str| object.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();

        Ok(Self {
            version,
            algorithm: text("alg"),
            kms_key_id: text("kms_key_id"),
            dek_ciphertext: text("dek_ciphertext"),
            iv: text("iv"),
            tag: text("tag"),
            ciphertext: text("ciphertext"),
        })
    }

    /// `isEnvelopeJson()`: `false` for absent and empty, and `false` for any rejection —
    /// which is how a legacy or plaintext column is told apart from a sealed one.
    pub fn is_envelope_json(value: &str) -> bool {
        !value.is_empty() && Self::from_json(value).is_ok()
    }

    /// The three base64 payloads, decoded: IV, tag, ciphertext. `strict` on purpose: PHP passes
    /// `true` to `base64_decode`, so a `-` or a space is an error, not a value.
    pub fn payload(&self) -> Result<EnvelopePayload, EnvelopeError> {
        let decode = |text: &str| {
            BASE64
                .decode(text)
                .map_err(|err| EnvelopeError::Invalid(err.to_string()))
        };

        Ok((decode(&self.iv)?, decode(&self.tag)?, decode(&self.ciphertext)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> EncryptedEnvelope {
        EncryptedEnvelope::new("ocid1.key.oc1", "local-dek:abc", &[1; 12], &[2; 16], b"secret")
    }

    #[test]
    fn the_stored_shape_round_trips_through_php_keys() {
        let envelope = sample();
        let stored = envelope.to_json();

        assert_eq!(
            stored,
            r#"{"v":1,"alg":"AES-256-GCM","kms_key_id":"ocid1.key.oc1","dek_ciphertext":"local-dek:abc","iv":"AQEBAQEBAQEBAQEB","tag":"AgICAgICAgICAgICAgICAg==","ciphertext":"c2VjcmV0"}"#
        );
        assert_eq!(EncryptedEnvelope::from_json(&stored), Ok(envelope));
    }

    #[test]
    fn every_php_rejection_answers_its_own_message() {
        assert!(matches!(
            EncryptedEnvelope::from_json("not json"),
            Err(EnvelopeError::Invalid(_))
        ));
        assert_eq!(EncryptedEnvelope::from_json("[]"), Err(EnvelopeError::NotAnObject));

        let mut value = sample().to_value();
        value.as_object_mut().expect("object").remove("tag");
        assert_eq!(
            EncryptedEnvelope::from_json(&value.to_string()),
            Err(EnvelopeError::MissingKey("tag".to_owned())),
            "the key PHP names in its message"
        );

        let mut older = sample().to_value();
        older["v"] = json!(2);
        assert_eq!(
            EncryptedEnvelope::from_json(&older.to_string()),
            Err(EnvelopeError::UnsupportedVersion)
        );
    }

    #[test]
    fn an_empty_column_is_not_an_envelope() {
        assert!(!EncryptedEnvelope::is_envelope_json(""));
        assert!(EncryptedEnvelope::is_envelope_json(&sample().to_json()));
    }

    #[test]
    fn a_strict_decoder_refuses_what_php_refuses() {
        let mut envelope = sample();
        envelope.iv = "not base64!".to_owned();

        assert!(envelope.payload().is_err());
    }
}
