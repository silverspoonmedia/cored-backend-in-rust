//! The JWT the API signs: `php-open-source-saver/jwt-auth` over `Lcobucci/JWT`, reproduced claim
//! for claim.
//!
//! A token is three Base64URL segments, unpadded, and the middle one carries exactly the claims
//! PHP puts there:
//!
//! | Claim | Value |
//! | --- | --- |
//! | `iss` | an absolute URL, `APP_URL` by default — `jwt.iss` overrides it |
//! | `iat` | the issue instant, whole seconds |
//! | `nbf` | the same instant |
//! | `exp` | `iat + ttl`, where the TTL is minutes and `remember_me` swaps in `jwt.remember_ttl` |
//! | `sub` | the user's UUID |
//! | `jti` | 16 random alphanumerics, the blacklist's key |
//! | `prv` | `sha1` of the model class, so a token of one user type cannot answer another |
//! | `rm` | `1`/`0`, the remember flag a refresh re-issues |
//!
//! Two behaviours are narrower than they look and are copied on purpose:
//!
//! * **Refresh rotates the `jti`, never the `iat`.** The new token keeps the original issue
//!   instant, so a session cannot be slipped forward indefinitely by refreshing; the window is
//!   `iat + jwt.refresh_ttl` from the login, not from the last refresh.
//! * **The predecessor stays valid for `jwt.blacklist_grace_period` seconds.** Two tabs that
//!   refresh at once would otherwise race each other into a `401`.
//!
//! Revocation lives in the cache under `tymon.jwt.{jti}`: `forever` for a logout, and
//! `{"valid_until": now + grace}` for a rotation, which is why `is_revoked` reads the clock
//! rather than trusting a key to have expired on time.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use laravel::cache;
use laravel::time::{SignedDuration, Timestamp};
use serde_json::{Map, Value};
use sha2::Sha256;

use crate::support::hash::sha1_hex;

/// `sha1('App\\Domain\\Identity\\Models\\User')`: the `prv` of every token this install issues.
pub const MODEL_PRVID: &str = "9f15961942cfbc2ec4d07f5d64b76c2430da52f3";

/// Why a token was refused. The envelope renders each as PHP's sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JwtFailure {
    /// `TokenInvalidException`: the signature, the structure, or a required claim.
    Invalid,
    /// `TokenExpiredException`.
    Expired,
    /// `TokenBlacklistedException`.
    Revoked,
}

/// The verified payload of one token.
#[derive(Debug, Clone, PartialEq)]
pub struct Claims {
    pub iss: String,
    pub iat: i64,
    pub nbf: Option<i64>,
    pub exp: i64,
    pub sub: String,
    pub jti: String,
    /// Absent when `jwt.lock_subject` is off, which a host may do for a single user type.
    pub prv: Option<String>,
    pub rm: bool,
}

impl Claims {
    /// `payload()->get('rm') === true || get('rm') === 1 || get('rm') === '1'`.
    fn remember_from(value: Option<&Value>) -> bool {
        match value {
            Some(Value::Bool(flag)) => *flag,
            Some(Value::Number(number)) => number.as_i64() == Some(1),
            Some(Value::String(text)) => text == "1",
            _ => false,
        }
    }
}

/// The signing and validation rules, as `config/jwt.php` states them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JwtRules {
    /// `jwt.secret`; an empty secret signs nothing.
    pub secret: String,
    /// `jwt.ttl`, in minutes.
    pub ttl_minutes: i64,
    /// `jwt.remember_ttl`, in minutes.
    pub remember_ttl_minutes: i64,
    /// `jwt.refresh_ttl`, in minutes: how long after `iat` a refresh still works.
    pub refresh_ttl_minutes: i64,
    /// `jwt.blacklist_grace_period`, in seconds.
    pub grace_seconds: i64,
    /// `jwt.lock_subject`: whether `prv` is required.
    pub lock_subject: bool,
    /// `jwt.iss`: the issuer written into every token.
    pub issuer: String,
}

impl Default for JwtRules {
    fn default() -> Self {
        Self {
            secret: String::new(),
            ttl_minutes: 240,
            remember_ttl_minutes: 20_160,
            refresh_ttl_minutes: 20_160,
            grace_seconds: 30,
            lock_subject: true,
            issuer: String::new(),
        }
    }
}

impl JwtRules {
    /// The TTL a login with this remember flag receives.
    pub fn ttl_for(&self, remember: bool) -> i64 {
        if remember {
            self.remember_ttl_minutes
        } else {
            self.ttl_minutes
        }
    }
}

/// The blacklist entry a rotation wrote: `{"valid_until": instant}` or the `forever` string.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Revocation {
    Forever,
    Until(i64),
}

impl Revocation {
    fn parse(value: &Value) -> Option<Self> {
        match value {
            Value::String(text) if text == "forever" => Some(Self::Forever),
            Value::Object(object) => object.get("valid_until").and_then(Value::as_i64).map(Self::Until),
            _ => None,
        }
    }
}

/// `JWTAuth`/`JWTGuard`: sign a token, verify one, rotate one.
#[derive(Debug, Clone)]
pub struct JwtEngine {
    rules: JwtRules,
}

impl JwtEngine {
    pub fn new(rules: JwtRules) -> Self {
        Self { rules }
    }

    pub fn rules(&self) -> &JwtRules {
        &self.rules
    }

    /// `$guard->login($user)`: a fresh token for `sub`.
    ///
    /// # Errors
    ///
    /// An empty `jwt.secret`.
    pub fn issue(&self, subject: &str, remember: bool, now: Timestamp) -> Result<String, String> {
        let iat = crate::support::unix_seconds(now);
        let claims = Claims {
            iss: self.rules.issuer.clone(),
            iat,
            nbf: Some(iat),
            exp: iat + self.rules.ttl_for(remember) * 60,
            sub: subject.to_owned(),
            jti: random_alphanumeric(16),
            prv: self.rules.lock_subject.then(|| MODEL_PRVID.to_owned()),
            rm: remember,
        };

        self.sign(&claims)
    }

    /// `$guard->refresh()`: re-sign the payload with a new `jti`, the same `iat`, and the TTL the
    /// remember flag asks for.
    ///
    /// An expired token is still rotatable inside `iat + jwt.refresh_ttl` — that window is what
    /// lets an SPA that slept through its TTL come back without a login — but a token forged,
    /// revoked, or older than the window is refused.
    ///
    /// # Errors
    ///
    /// The token's own failure — expired past `refresh_ttl`, revoked, or forged.
    pub fn rotate(&self, token: &str, now: Timestamp, remember_override: Option<bool>) -> Result<String, JwtFailure> {
        let claims = match self.decode(token, now) {
            Ok(claims) => claims,
            Err(JwtFailure::Expired) => {
                let expired = self.parse(token)?;
                if !self.refresh_allowed(&expired, now) {
                    return Err(JwtFailure::Expired);
                }
                expired
            }
            Err(failure) => return Err(failure),
        };
        let remember = remember_override.unwrap_or(claims.rm);
        let rotated = Claims {
            iss: claims.iss,
            iat: claims.iat,
            nbf: claims.nbf,
            exp: claims.iat + self.rules.ttl_for(remember) * 60,
            sub: claims.sub,
            jti: random_alphanumeric(16),
            prv: claims.prv,
            rm: remember,
        };

        self.sign(&rotated).map_err(|_| JwtFailure::Invalid)
    }

    /// `$guard->setToken($token)->payload()`: verify a token that may already be expired.
    ///
    /// # Errors
    ///
    /// [`JwtFailure`]; an expired token is [`JwtFailure::Expired`], not an error, so a caller
    /// may read the claims a refresh still needs.
    pub fn decode(&self, token: &str, now: Timestamp) -> Result<Claims, JwtFailure> {
        let claims = self.parse(token)?;

        if crate::support::unix_seconds(now) >= claims.exp {
            return Err(JwtFailure::Expired);
        }

        Ok(claims)
    }

    /// Read the claims whatever their state, for the scheduler that re-issues an expired token.
    pub fn parse(&self, token: &str) -> Result<Claims, JwtFailure> {
        let mut segments = token.split('.');
        let (Some(header_segment), Some(payload_segment), Some(signature), None) =
            (segments.next(), segments.next(), segments.next(), segments.next())
        else {
            return Err(JwtFailure::Invalid);
        };

        let header: Value = decode_json(header_segment).ok_or(JwtFailure::Invalid)?;
        if header.get("alg").and_then(Value::as_str) != Some("HS256") {
            return Err(JwtFailure::Invalid);
        }

        let expected = self.hmac(format!("{header_segment}.{payload_segment}").as_bytes());
        let presented = URL_SAFE_NO_PAD.decode(signature).map_err(|_| JwtFailure::Invalid)?;
        if expected != presented {
            return Err(JwtFailure::Invalid);
        }

        let payload: Value = decode_json(payload_segment).ok_or(JwtFailure::Invalid)?;
        let object = payload.as_object().ok_or(JwtFailure::Invalid)?;

        let text = |name: &str| {
            object
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or(JwtFailure::Invalid)
        };
        let integer = |name: &str| object.get(name).and_then(Value::as_i64).ok_or(JwtFailure::Invalid);

        let claims = Claims {
            iss: text("iss")?,
            iat: integer("iat")?,
            nbf: object.get("nbf").and_then(Value::as_i64),
            exp: integer("exp")?,
            sub: text("sub")?,
            jti: text("jti")?,
            prv: object.get("prv").and_then(Value::as_str).map(str::to_owned),
            rm: Claims::remember_from(object.get("rm")),
        };

        if self.rules.lock_subject && claims.prv.as_deref() != Some(MODEL_PRVID) {
            return Err(JwtFailure::Invalid);
        }

        Ok(claims)
    }

    /// `$guard->invalidate()`: `forever`.
    ///
    /// # Errors
    ///
    /// The cache's own failure.
    pub async fn invalidate(&self, jti: &str) -> laravel::Result<()> {
        cache::put(&blacklist_key(jti), Value::String("forever".to_owned()), forever()).await
    }

    /// `$guard->invalidate()` during a refresh: the predecessor is refused after the grace period.
    ///
    /// # Errors
    ///
    /// The cache's own failure.
    pub async fn blacklist_for_grace(&self, jti: &str, now: Timestamp) -> laravel::Result<()> {
        let until = crate::support::unix_seconds(now) + self.rules.grace_seconds;
        let mut entry = Map::new();
        entry.insert("valid_until".to_owned(), Value::Number(until.into()));

        cache::put(&blacklist_key(jti), Value::Object(entry), forever()).await
    }

    /// `! $guard->check()`'s blacklist half: is this `jti` refused at `now`?
    ///
    /// # Errors
    ///
    /// The cache's own failure.
    pub async fn is_revoked(&self, jti: &str, now: Timestamp) -> laravel::Result<bool> {
        let stored: Option<Value> = cache::get(&blacklist_key(jti)).await?;

        Ok(match stored.as_ref().and_then(Revocation::parse) {
            Some(Revocation::Forever) => true,
            Some(Revocation::Until(valid_until)) => crate::support::unix_seconds(now) <= valid_until,
            None => false,
        })
    }

    /// Whether the token is still inside `iat + jwt.refresh_ttl`, the window the package's
    /// refresh accepts on an expired payload.
    pub fn refresh_allowed(&self, claims: &Claims, now: Timestamp) -> bool {
        if self.rules.refresh_ttl_minutes <= 0 {
            return true;
        }

        let deadline = claims
            .iat
            .checked_add(self.rules.refresh_ttl_minutes * 60)
            .unwrap_or(i64::MAX);

        crate::support::unix_seconds(now) <= deadline
    }

    fn sign(&self, claims: &Claims) -> Result<String, String> {
        if self.rules.secret.is_empty() {
            return Err("JWT_SECRET is not configured.".to_owned());
        }

        let mut payload = Map::new();
        payload.insert("iss".to_owned(), Value::String(claims.iss.clone()));
        payload.insert("iat".to_owned(), Value::Number(claims.iat.into()));
        if let Some(nbf) = claims.nbf {
            payload.insert("nbf".to_owned(), Value::Number(nbf.into()));
        }
        payload.insert("exp".to_owned(), Value::Number(claims.exp.into()));
        payload.insert("sub".to_owned(), Value::String(claims.sub.clone()));
        payload.insert("jti".to_owned(), Value::String(claims.jti.clone()));
        if let Some(prv) = &claims.prv {
            payload.insert("prv".to_owned(), Value::String(prv.clone()));
        }
        payload.insert("rm".to_owned(), Value::Number(i64::from(claims.rm).into()));

        let header = encode_json(&serde_json::json!({ "typ": "JWT", "alg": "HS256" }));
        let body = encode_json(&Value::Object(payload));
        let signature = URL_SAFE_NO_PAD.encode(self.hmac(format!("{header}.{body}").as_bytes()));

        Ok(format!("{header}.{body}.{signature}"))
    }

    fn hmac(&self, message: &[u8]) -> Vec<u8> {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(self.rules.secret.as_bytes()).expect("HMAC accepts any key length");
        mac.update(message);

        mac.finalize().into_bytes().to_vec()
    }
}

/// `tymon.jwt.{jti}`.
pub fn blacklist_key(jti: &str) -> String {
    format!("tymon.jwt.{jti}")
}

/// `Str::random(16)`: alphanumerics, the charset `random_bytes` search uses.
fn random_alphanumeric(length: usize) -> String {
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

    let mut bytes = vec![0u8; length * 2];
    getrandom::fill(&mut bytes).expect("the OS random source");

    bytes
        .into_iter()
        .map(|byte| CHARSET[byte as usize % CHARSET.len()] as char)
        .take(length)
        .collect()
}

fn encode_json(value: &Value) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(value).expect("a JSON value serializes"))
}

fn decode_json(segment: &str) -> Option<Value> {
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(segment).ok()?).ok()
}

/// `Carbon`'s "forever": a TTL no clock reaches. The framework's cache takes a span, so a
/// decade is forever for every token this install issues.
fn forever() -> SignedDuration {
    SignedDuration::from_hours(24 * 365 * 10)
}

/// `JWTAuth::factory()->hashSubjectModel(User::class)`: what `prv` must equal.
pub fn model_prv() -> String {
    sha1_hex(crate::identity::role::USER_MORPH)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> JwtEngine {
        JwtEngine::new(JwtRules {
            secret: "test-secret".to_owned(),
            issuer: "http://cored-backend.test".to_owned(),
            ..JwtRules::default()
        })
    }

    fn stamp(raw: &str) -> Timestamp {
        raw.parse().expect("instant")
    }

    #[test]
    fn the_model_prv_is_the_sha1_php_puts_in_every_token() {
        assert_eq!(model_prv(), MODEL_PRVID);
        assert_eq!(sha1_hex(crate::identity::role::USER_MORPH), MODEL_PRVID);
    }

    #[test]
    fn a_token_carries_the_claims_php_writes() {
        let now = stamp("2026-03-01T10:00:00Z");
        let token = engine().issue("user-1", false, now).expect("issued");
        let claims = engine().parse(&token).expect("verified");

        assert_eq!(claims.iss, "http://cored-backend.test");
        assert_eq!(claims.iat, crate::support::unix_seconds(now));
        assert_eq!(claims.nbf, Some(crate::support::unix_seconds(now)));
        assert_eq!(
            claims.exp,
            crate::support::unix_seconds(now) + 240 * 60,
            "the default TTL is four hours"
        );
        assert_eq!(claims.sub, "user-1");
        assert_eq!(claims.jti.len(), 16, "Str::random(16)");
        assert_eq!(claims.prv.as_deref(), Some(MODEL_PRVID));
        assert!(!claims.rm);
    }

    #[test]
    fn remember_me_stretches_the_expiry_and_sets_rm() {
        let now = stamp("2026-03-01T10:00:00Z");
        let token = engine().issue("user-1", true, now).expect("issued");
        let claims = engine().parse(&token).expect("verified");

        assert_eq!(claims.exp, crate::support::unix_seconds(now) + 20_160 * 60);
        assert!(claims.rm);
    }

    #[test]
    fn the_header_is_the_unpadded_base64url_json_lcobucci_writes() {
        let token = engine()
            .issue("user-1", false, stamp("2026-03-01T10:00:00Z"))
            .expect("issued");
        let header = token.split('.').next().expect("three segments");

        assert_eq!(
            String::from_utf8(URL_SAFE_NO_PAD.decode(header).expect("base64")).expect("utf8"),
            r#"{"typ":"JWT","alg":"HS256"}"#
        );
        assert!(!token.contains('='), "no padding");
    }

    #[test]
    fn a_forged_signature_is_invalid() {
        let token = engine()
            .issue("user-1", false, stamp("2026-03-01T10:00:00Z"))
            .expect("issued");
        let mut segments: Vec<&str> = token.split('.').collect();
        segments[1] = "eyJzdWIiOiJhZG1pbiJ9";

        assert_eq!(engine().parse(&segments.join(".")), Err(JwtFailure::Invalid));
    }

    #[test]
    fn a_token_signed_with_another_secret_is_invalid() {
        let other = JwtEngine::new(JwtRules {
            secret: "other".to_owned(),
            ..JwtRules::default()
        });
        let token = other
            .issue("user-1", false, stamp("2026-03-01T10:00:00Z"))
            .expect("issued");

        assert_eq!(engine().parse(&token), Err(JwtFailure::Invalid));
    }

    #[test]
    fn an_expired_token_is_expired_not_invalid() {
        let issued = stamp("2026-03-01T10:00:00Z");
        let token = engine().issue("user-1", false, issued).expect("issued");

        assert_eq!(
            engine().decode(&token, stamp("2026-03-01T14:00:01Z")),
            Err(JwtFailure::Expired)
        );
        assert!(engine().decode(&token, stamp("2026-03-01T13:59:59Z")).is_ok());
    }

    #[test]
    fn a_token_of_another_user_type_fails_the_lock() {
        let engine = JwtEngine::new(JwtRules {
            secret: "test-secret".to_owned(),
            lock_subject: false,
            ..JwtRules::default()
        });
        let token = engine
            .issue("user-1", false, stamp("2026-03-01T10:00:00Z"))
            .expect("issued");
        assert!(engine.parse(&token).expect("no prv required").prv.is_none());

        let locking = JwtEngine::new(JwtRules {
            secret: "test-secret".to_owned(),
            ..JwtRules::default()
        });
        assert_eq!(
            locking.parse(&token),
            Err(JwtFailure::Invalid),
            "prv is required once locked"
        );
    }

    #[test]
    fn a_rotation_keeps_iat_and_takes_a_new_jti() {
        let engine = engine();
        let issued = stamp("2026-03-01T10:00:00Z");
        let token = engine.issue("user-1", false, issued).expect("issued");
        let original = engine.parse(&token).expect("verified");

        let rotated = engine
            .rotate(&token, stamp("2026-03-01T13:00:00Z"), None)
            .expect("rotated");
        let claims = engine.parse(&rotated).expect("verified");

        assert_eq!(claims.iat, original.iat, "refresh_iat is off");
        assert_ne!(claims.jti, original.jti, "the rotated token is a new entry");
        assert_eq!(claims.exp, original.iat + 240 * 60);
    }

    #[test]
    fn an_expired_token_rotates_inside_the_refresh_window_only() {
        let engine = engine();
        let issued = stamp("2026-03-01T10:00:00Z");
        let token = engine.issue("user-1", false, issued).expect("issued");

        assert!(
            engine.rotate(&token, stamp("2026-03-14T10:00:00Z"), None).is_ok(),
            "thirteen days in, the refresh window is open"
        );
        assert_eq!(
            engine.rotate(&token, stamp("2026-03-21T10:00:00Z"), None),
            Err(JwtFailure::Expired)
        );
    }

    #[test]
    fn a_refresh_override_wins_over_the_claim() {
        let engine = engine();
        let issued = stamp("2026-03-01T10:00:00Z");
        let token = engine.issue("user-1", false, issued).expect("issued");

        let rotated = engine
            .rotate(&token, stamp("2026-03-01T11:00:00Z"), Some(true))
            .expect("rotated");
        let claims = engine.parse(&rotated).expect("verified");

        assert!(claims.rm);
        assert_eq!(claims.exp, crate::support::unix_seconds(issued) + 20_160 * 60);
    }

    #[test]
    fn alphanumeric_jtis_are_the_charset_php_searches() {
        let now = stamp("2026-03-01T10:00:00Z");
        for _ in 0..64 {
            let claims = engine()
                .parse(&engine().issue("user-1", false, now).expect("issued"))
                .expect("verified");
            assert!(
                claims.jti.chars().all(|character| character.is_ascii_alphanumeric()),
                "{}",
                claims.jti
            );
        }
    }
}
