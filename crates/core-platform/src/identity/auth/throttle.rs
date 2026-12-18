//! `App\Domain\Identity\Support\AuthLoginThrottle`: the credential endpoints' own counter.
//!
//! PHP moved off `throttle:5,1` because that middleware keys on `domain|ip` for every guest
//! — one user typing their password wrong on an office NAT locked out the whole office, and
//! a request rejected before the credential check still burned quota. This throttle counts
//! only real credential failures, keyed by `email + IP`, with a coarser per-IP backstop so
//! cross-email brute force stays bounded.
//!
//! Two rules PHP's own class states and the port keeps:
//!
//! * `ensureNotLocked` runs before the credentials and consumes nothing.
//! * `clear` drops the identity key on success, but the IP backstop survives — it tracks the
//!   address, not the credentials, so a recovered account cannot launder an attacker's
//!   address.
//!
//! The error PHP throws is `ThrottleRequestsException`, whose `429` carries `Retry-After`,
//! `X-RateLimit-Limit`, `X-RateLimit-Remaining` and `X-RateLimit-Reset`; the framework's own
//! [`TooManyAttempts`] renders exactly those headers, so the port reuses it and only swaps
//! the sentence, which is PHP's `api/auth.login_throttled` and not the framework's
//! `Too Many Attempts.`

use std::time::Duration;

use laravel::rate_limit::{Limit, TooManyAttempts};

/// The three `config('auth.login_throttle')` knobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThrottleRules {
    /// `max_attempts`, default `5`.
    pub max_attempts: u32,
    /// `decay_seconds`, default `60`.
    pub decay_seconds: u64,
    /// `ip_backstop_max`, default `20`.
    pub ip_backstop_max: u32,
}

impl Default for ThrottleRules {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            decay_seconds: 60,
            ip_backstop_max: 20,
        }
    }
}

impl ThrottleRules {
    fn identity_limit(&self) -> Limit {
        Limit::per(self.max_attempts, Duration::from_secs(self.decay_seconds))
    }

    fn ip_limit(&self) -> Limit {
        Limit::per(self.ip_backstop_max, Duration::from_secs(self.decay_seconds))
    }
}

/// `AuthLoginThrottle`. The IP is an argument rather than a request read, because PHP's own
/// class resolves `request()->ip()` per call — an Octane worker reuses the instance across
/// requests, so a captured request would leak one client's address into another's counter.
pub struct AuthLoginThrottle {
    rules: ThrottleRules,
    ip: String,
}

impl AuthLoginThrottle {
    pub fn new(rules: ThrottleRules, ip: impl Into<String>) -> Self {
        Self { rules, ip: ip.into() }
    }

    /// `ensureNotLocked($scope)`: the `429` to render, or `None` to go on.
    ///
    /// # Errors
    ///
    /// The cache's own failure, which the caller surfaces as the envelope's `500` rather
    /// than telling a user to wait on a counter nobody could read.
    pub async fn ensure_not_locked(&self, scope: &str) -> laravel::Result<Option<TooManyAttempts>> {
        let identity = laravel::rate_limit::check(&self.identity_key(scope), self.rules.identity_limit()).await?;
        if let Err(locked) = identity {
            return Ok(Some(locked));
        }

        match laravel::rate_limit::check(&self.ip_key(), self.rules.ip_limit()).await? {
            Err(locked) => Ok(Some(locked)),
            Ok(_) => Ok(None),
        }
    }

    /// `recordFailure($scope)`: one attempt on each counter, after a real credential failure.
    ///
    /// # Errors
    ///
    /// The cache's own failure.
    pub async fn record_failure(&self, scope: &str) -> laravel::Result<()> {
        laravel::rate_limit::hit(&self.identity_key(scope), self.rules.identity_limit()).await?;
        laravel::rate_limit::hit(&self.ip_key(), self.rules.ip_limit()).await
    }

    /// `clear($scope)`: the identity counter only, on success.
    ///
    /// # Errors
    ///
    /// The cache's own failure.
    pub async fn clear(&self, scope: &str) -> laravel::Result<()> {
        laravel::rate_limit::clear(&self.identity_key(scope)).await
    }

    /// `identityKey($scope)`: `auth-login:sha1(lower(trim(scope))|ip)`, and a blank scope is
    /// PHP's `'guest'`.
    pub fn identity_key(&self, scope: &str) -> String {
        let scope = scope.trim().to_lowercase();
        let identity = format!("{}|{}", if scope.is_empty() { "guest" } else { &scope }, self.ip);

        format!("auth-login:{}", sha1_hex(&identity))
    }

    /// `ipKey()`.
    pub fn ip_key(&self) -> String {
        format!("auth-login-ip:{}", self.ip)
    }
}

/// `sha1()` as lowercase hex.
pub use crate::support::hash::sha1_hex;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identity_key_is_sha1_of_scope_and_ip() {
        let throttle = AuthLoginThrottle::new(ThrottleRules::default(), "203.0.113.7");

        assert_eq!(
            throttle.identity_key("  Ayu@Example.COM "),
            format!("auth-login:{}", sha1_hex("ayu@example.com|203.0.113.7"))
        );
        assert_eq!(
            throttle.identity_key(""),
            format!("auth-login:{}", sha1_hex("guest|203.0.113.7"))
        );
        assert_eq!(throttle.ip_key(), "auth-login-ip:203.0.113.7");
    }

    #[test]
    fn the_keys_carry_no_plaintext_identity() {
        let throttle = AuthLoginThrottle::new(ThrottleRules::default(), "10.0.0.1");
        let key = throttle.identity_key("someone@example.com");

        assert!(
            !key.contains("someone"),
            "the address is hashed, not filed in plaintext: {key}"
        );
        assert_eq!(key.len(), "auth-login:".len() + 40, "sha1 is 40 hex characters");
    }

    #[test]
    fn the_rules_default_to_php_s_own() {
        let rules = ThrottleRules::default();

        assert_eq!(rules.max_attempts, 5);
        assert_eq!(rules.decay_seconds, 60);
        assert_eq!(rules.ip_backstop_max, 20);
    }
}
