//! `App\Domain\Identity\Enums\OAuthProvider` and `App\Domain\Identity\Models\IdentityOAuthAccount`.
//!
//! An OAuth account is the only Identity row whose secrets are stored encrypted: the access
//! and refresh tokens are Tier C columns, sealed with the field's own decryption context, so
//! a later reader must prove which resource, id, field and purpose the ciphertext belongs to.
//! Everything else on the row — provider, provider user id, scopes, the connections snapshot — is
//! ordinary data.

use laravel::time::Timestamp;

use crate::encryption::DecryptionContext;

/// `OAuthProvider`: the providers the SPA can connect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OAuthProvider {
    Discord,
}

impl OAuthProvider {
    /// `OAuthProvider::values()`.
    pub const fn values() -> [Self; 1] {
        [Self::Discord]
    }

    /// `$provider->value`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discord => "discord",
        }
    }

    /// `OAuthProvider::from()`; an unknown provider is refused rather than guessed.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "discord" => Some(Self::Discord),
            _ => None,
        }
    }

    /// `$provider->supportsSync()`.
    pub const fn supports_sync(self) -> bool {
        match self {
            Self::Discord => true,
        }
    }
}

impl std::fmt::Display for OAuthProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The encryption constants `IdentityOAuthAccount` declares beside its casts.
pub const ENCRYPTION_RESOURCE_TYPE: &str = "identity_oauth_accounts";
pub const ENCRYPTION_FIELD_ACCESS: &str = "access_token";
pub const ENCRYPTION_FIELD_REFRESH: &str = "refresh_token";
pub const ENCRYPTION_PURPOSE: &str = "identity";

/// One `identity_oauth_accounts` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthAccountRow {
    pub id: String,
    pub user_id: String,
    pub provider: OAuthProvider,
    pub provider_user_id: String,
    /// The sealed access token. Hidden from every presentation; only a caller holding the
    /// decryption context may open it.
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub token_expires_at: Option<Timestamp>,
    /// `connections_snapshot` is a JSON array cast to `array` in PHP, kept raw here.
    pub connections_snapshot: Option<serde_json::Value>,
    pub connections_synced_at: Option<Timestamp>,
}

impl OAuthAccountRow {
    /// `accessTokenDecryptionContext()`.
    pub fn access_token_context(&self) -> DecryptionContext {
        DecryptionContext::new(ENCRYPTION_RESOURCE_TYPE, Some(self.id.clone()), ENCRYPTION_FIELD_ACCESS)
            .with_purpose(ENCRYPTION_PURPOSE)
    }

    /// `refreshTokenDecryptionContext()`.
    pub fn refresh_token_context(&self) -> DecryptionContext {
        DecryptionContext::new(
            ENCRYPTION_RESOURCE_TYPE,
            Some(self.id.clone()),
            ENCRYPTION_FIELD_REFRESH,
        )
        .with_purpose(ENCRYPTION_PURPOSE)
    }

    /// `isTokenExpired()`: a row with no expiry never expires, and one inside the last minute
    /// counts as expired so a caller refreshes before the token dies mid-request.
    pub fn is_token_expired(&self, now: Timestamp) -> bool {
        let Some(expires_at) = self.token_expires_at else {
            return false;
        };

        // `token_expires_at->lte(now()->addMinute())`.
        let deadline = now
            .checked_add(laravel::time::SignedDuration::from_mins(1))
            .unwrap_or(now);

        expires_at <= deadline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(expires_at: Option<&str>) -> OAuthAccountRow {
        OAuthAccountRow {
            id: "acct-1".to_owned(),
            user_id: "user-1".to_owned(),
            provider: OAuthProvider::Discord,
            provider_user_id: "discord-9".to_owned(),
            access_token: Some("sealed".to_owned()),
            refresh_token: None,
            token_expires_at: expires_at.map(|at| at.parse().expect("instant")),
            connections_snapshot: None,
            connections_synced_at: None,
        }
    }

    #[test]
    fn the_provider_spelling_round_trips() {
        assert_eq!(OAuthProvider::parse("discord"), Some(OAuthProvider::Discord));
        assert_eq!(OAuthProvider::parse("github"), None);
        assert_eq!(OAuthProvider::values(), [OAuthProvider::Discord]);
        assert!(OAuthProvider::Discord.supports_sync());
        assert_eq!(OAuthProvider::Discord.to_string(), "discord");
    }

    #[test]
    fn a_token_expires_only_when_it_has_an_expiry() {
        let now: Timestamp = "2026-03-01T10:00:00Z".parse().expect("instant");

        assert!(!account(None).is_token_expired(now), "no expiry never expires");
        assert!(
            account(Some("2026-03-01T10:00:30Z")).is_token_expired(now),
            "inside the minute"
        );
        assert!(!account(Some("2026-03-01T10:05:00Z")).is_token_expired(now));
    }

    #[test]
    fn each_field_opens_with_its_own_context() {
        let row = account(None);
        let access = row.access_token_context();
        let refresh = row.refresh_token_context();

        assert_eq!(access.resource_type, ENCRYPTION_RESOURCE_TYPE);
        assert_eq!(access.field, ENCRYPTION_FIELD_ACCESS);
        assert_ne!(
            access.field, refresh.field,
            "a token cannot be opened as the other field"
        );
    }
}
