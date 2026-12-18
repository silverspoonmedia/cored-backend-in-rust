//! `PasswordResetService`, `EmailVerificationService`, `TwoFactorService`, and the Discord
//! OAuth pair, beside the login service.
//!
//! Each keeps PHP's failure sentences and statuses: a wrong current password is `422` with
//! `api/auth.current_password_incorrect`, a replayed reset token is `422` with
//! `api/auth.invalid_reset_token`, a mismatched verification hash is `403` with
//! `api/auth.invalid_verification_link`, and a code that does not verify is `401` with
//! `api/auth.invalid_two_factor_code`.

use serde_json::{Value, json};

use super::error::OAuthFailure;
use super::events::{PasswordChanged, TwoFactorDisabled, TwoFactorEnabled};
use super::oauth_return_url::OAuthReturnUrl;
use super::service::{AuthBroadcast, AuthFailure, AuthUserStore, localized, present_user};
use super::two_factor;
use laravel::time::Timestamp;

/// `auth.passwords.users.expire` / `throttle`, read from the settings chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasswordBrokerRules {
    pub expire_minutes: i64,
    pub throttle_seconds: i64,
}

impl Default for PasswordBrokerRules {
    fn default() -> Self {
        Self {
            expire_minutes: 60,
            throttle_seconds: 60,
        }
    }
}

/// `password_reset_tokens`: `hash('sha256', $token)` under the address, one row per address.
#[async_trait::async_trait]
pub trait PasswordResetTokens: Send + Sync {
    /// `DatabaseTokenRepository::recentlyCreatedToken()`: is the row younger than the throttle?
    async fn recently_created(&self, email: &str, throttle_seconds: i64, now: Timestamp) -> laravel::Result<bool>;

    /// `deleteExpired()`, then `exists($user, $token)`.
    async fn exists(
        &self,
        email: &str,
        plain_token: &str,
        expire_minutes: i64,
        now: Timestamp,
    ) -> laravel::Result<bool>;

    /// `create()`: upsert the hashed token, stamped now.
    async fn create(&self, email: &str, plain_token: &str, now: Timestamp) -> laravel::Result<()>;

    async fn delete(&self, email: &str) -> laravel::Result<()>;
}

/// The outbound message the broker would send. The host binds a transport; a test binds one
/// that records, so the link's shape is provable without SMTP.
#[async_trait::async_trait]
pub trait PasswordMailer: Send + Sync {
    /// `ResetPasswordNotification`: the signed reset link for `token`.
    async fn send_reset_link(&self, user: &super::service::AuthUser, token: &str) -> laravel::Result<()>;

    /// `VerifyEmailNotification`: the signed verification link, or `None` when the URL cannot
    /// be built (a host without routing, as in PHP's `URL::temporarySignedRoute` failure).
    async fn send_verification_link(&self, user: &super::service::AuthUser) -> laravel::Result<Option<String>>;
}

/// No mail transport: the broker reports sent and nothing leaves the process.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoMailer;

#[async_trait::async_trait]
impl PasswordMailer for NoMailer {
    async fn send_reset_link(&self, _user: &super::service::AuthUser, _token: &str) -> laravel::Result<()> {
        Ok(())
    }

    async fn send_verification_link(&self, _user: &super::service::AuthUser) -> laravel::Result<Option<String>> {
        Ok(None)
    }
}

/// `PasswordResetService`.
pub struct PasswordResetService<'a, S, T, M = NoMailer, B = super::service::NoBroadcast> {
    pub users: &'a S,
    pub tokens: &'a T,
    pub mailer: &'a M,
    pub broker: PasswordBrokerRules,
    pub broadcast: &'a B,
}

impl<'a, S, T, M, B> PasswordResetService<'a, S, T, M, B>
where
    S: AuthUserStore,
    T: PasswordResetTokens,
    M: PasswordMailer,
    B: AuthBroadcast,
{
    /// `Password::broker()->sendResetLink(['email' => …])`: always answers `PASSWORDS_RESET_LINK_SENT`
    /// so an unknown address cannot be told apart, and mails only a known one.
    ///
    /// # Errors
    ///
    /// The token store's or the mailer's own failure.
    pub async fn send_reset_link(&self, email: &str, now: Timestamp) -> laravel::Result<()> {
        if self
            .tokens
            .recently_created(email, self.broker.throttle_seconds, now)
            .await?
        {
            return Ok(());
        }

        let Some(user) = self.users.find_by_email(email).await? else {
            return Ok(());
        };

        let token = random_token(60);
        self.tokens.create(email, &token, now).await?;
        self.mailer.send_reset_link(&user, &token).await
    }

    /// `Password::broker()->reset(...)`, then the reset callback.
    ///
    /// # Errors
    ///
    /// The store's own failure; a refused token is `Ok(Err(…))` at `422`.
    pub async fn reset(
        &self,
        email: &str,
        plain_token: &str,
        password: &str,
        now: Timestamp,
        ip: &str,
    ) -> laravel::Result<Result<(), AuthFailure>> {
        if !self
            .tokens
            .exists(email, plain_token, self.broker.expire_minutes, now)
            .await?
        {
            return Ok(Err(AuthFailure::new(
                localized("en", "api/auth.invalid_reset_token"),
                422,
            )));
        }

        let Some(user) = self.users.find_by_email(email).await? else {
            return Ok(Err(AuthFailure::new(
                localized("en", "api/auth.invalid_reset_token"),
                422,
            )));
        };

        let hash = laravel::hash::make(password).await?.into_string();
        let remember_token = random_token(60);

        self.users
            .update(
                &user.id,
                super::service::AuthPatch {
                    password_hash: Some(&hash),
                    remember_token: Some(&remember_token),
                },
            )
            .await?;
        self.tokens.delete(email).await?;

        PasswordChanged {
            user_id: user.id.clone(),
            ip_address: ip.to_owned(),
            method: "reset".to_owned(),
        }
        .dispatch()
        .await?;

        if self.broadcast.enabled() {
            self.broadcast.security(&user.id, "password_changed", Some("reset"));
        }

        Ok(Ok(()))
    }

    /// `changePassword($userId, $data)`.
    ///
    /// # Errors
    ///
    /// The store's own failure; a wrong current password is `Ok(Err(…))` at `422`.
    pub async fn change_password(
        &self,
        user_id: &str,
        current_password: &str,
        password: &str,
        ip: &str,
    ) -> laravel::Result<Result<(), AuthFailure>> {
        let user = self.users.find_by_id(user_id).await?;
        let Some(user) = user else {
            return Ok(Err(AuthFailure::new(localized("en", "api/users.not_found"), 404)));
        };

        let Some(stored) = self.users.password_hash(&user.id).await? else {
            return Ok(Err(AuthFailure::new(
                localized("en", "api/auth.current_password_incorrect"),
                422,
            )));
        };

        if !laravel::hash::check(current_password, &stored).await {
            return Ok(Err(AuthFailure::new(
                localized("en", "api/auth.current_password_incorrect"),
                422,
            )));
        }

        let hash = laravel::hash::make(password).await?.into_string();
        let updated = self
            .users
            .update(
                user_id,
                super::service::AuthPatch {
                    password_hash: Some(&hash),
                    remember_token: None,
                },
            )
            .await?;

        PasswordChanged {
            user_id: user_id.to_owned(),
            ip_address: ip.to_owned(),
            method: "change".to_owned(),
        }
        .dispatch()
        .await?;

        if self.broadcast.enabled() {
            self.broadcast.security(&updated.id, "password_changed", Some("change"));
        }

        Ok(Ok(()))
    }
}

/// `EmailVerificationService`.
pub struct EmailVerificationService<'a, S, M = NoMailer> {
    pub users: &'a S,
    pub mailer: &'a M,
}

impl<'a, S, M> EmailVerificationService<'a, S, M>
where
    S: AuthUserStore,
    M: PasswordMailer,
{
    /// `sendNotification($user)`.
    ///
    /// # Errors
    ///
    /// The store's or the mailer's own failure; an already verified address is `Ok(Err(…))`
    /// at `422`.
    pub async fn send_notification(&self, user_id: &str) -> laravel::Result<Result<(), AuthFailure>> {
        let Some(user) = self.users.find_by_id(user_id).await? else {
            return Ok(Err(AuthFailure::new(localized("en", "api/users.not_found"), 404)));
        };

        if user.email_verified() {
            return Ok(Err(AuthFailure::new(
                localized("en", "api/auth.email_already_verified"),
                422,
            )));
        }

        self.mailer.send_verification_link(&user).await?;

        Ok(Ok(()))
    }

    /// `verify($userId, $hash)`: `hash_equals(sha1($email), $hash)`, then `markEmailAsVerified`.
    ///
    /// # Errors
    ///
    /// The store's own failure; a mismatched hash is `Ok(Err(…))` at `403`.
    pub async fn verify(&self, user_id: &str, hash: &str, locale: &str) -> laravel::Result<Result<Value, AuthFailure>> {
        let Some(user) = self.users.find_by_id(user_id).await? else {
            return Ok(Err(AuthFailure::new(localized(locale, "api/users.not_found"), 404)));
        };

        if !constant_time_equals(&super::throttle::sha1_hex(&user.email), hash) {
            return Ok(Err(AuthFailure::new(
                localized(locale, "api/auth.invalid_verification_link"),
                403,
            )));
        }

        if user.email_verified() {
            return Ok(Err(AuthFailure::new(
                localized(locale, "api/auth.email_already_verified"),
                422,
            )));
        }

        let verified = self.users.mark_email_verified(user_id).await?;
        let roles = self.users.role_names(&verified.id).await?;
        let permissions = self.users.permission_names(&verified.id).await?;

        Ok(Ok(present_user(&verified, &roles, &permissions, locale)))
    }
}

/// `TwoFactorService`: enrollment, confirmation, removal, and the login-code check.
pub struct TwoFactorService<'a, S, B = super::service::NoBroadcast> {
    pub users: &'a S,
    pub issuer: String,
    pub window: u32,
    pub broadcast: &'a B,
}

impl<'a, S, B> TwoFactorService<'a, S, B>
where
    S: AuthUserStore,
    B: AuthBroadcast,
{
    /// `startSetup($user)`: a fresh secret, unconfirmed, returned with its QR.
    ///
    /// # Errors
    ///
    /// The store's own failure; an already enrolled user is `Ok(Err(…))` at `422`.
    pub async fn start_setup(&self, user_id: &str) -> laravel::Result<Result<Value, AuthFailure>> {
        let Some(user) = self.users.find_by_id(user_id).await? else {
            return Ok(Err(AuthFailure::new(localized("en", "api/users.not_found"), 404)));
        };

        if user.two_factor_enabled() {
            return Ok(Err(AuthFailure::new(
                localized("en", "api/auth.two_factor_already_enabled"),
                422,
            )));
        }

        let secret = two_factor::generate_secret();
        self.users.store_two_factor(&user.id, Some(&secret), None).await?;

        Ok(Ok(json!({
            "secret": secret,
            "qr_code_url": two_factor::otpauth_url(&self.issuer, &user.email, &secret),
            "qr_code_svg": two_factor::render_svg(&two_factor::otpauth_url(&self.issuer, &user.email, &secret)),
        })))
    }

    /// `confirmSetup($user, $code)`: the code proves the phone holds the secret.
    ///
    /// # Errors
    ///
    /// The store's own failure; no secret is `422`, a wrong code `401`.
    pub async fn confirm_setup(
        &self,
        user_id: &str,
        code: &str,
        ip: &str,
        user_agent: Option<&str>,
        now: Timestamp,
    ) -> laravel::Result<Result<Value, AuthFailure>> {
        let Some(user) = self.users.find_by_id(user_id).await? else {
            return Ok(Err(AuthFailure::new(localized("en", "api/users.not_found"), 404)));
        };

        let Some(secret) = user
            .two_factor_secret
            .as_deref()
            .filter(|secret| !secret.trim().is_empty())
        else {
            return Ok(Err(AuthFailure::new(
                localized("en", "api/auth.two_factor_not_enabled"),
                422,
            )));
        };

        if !two_factor::verify(secret, code, self.window, crate::support::unix_seconds(now)) {
            return Ok(Err(AuthFailure::new(
                localized("en", "api/auth.invalid_two_factor_code"),
                401,
            )));
        }

        let confirmed = self.users.store_two_factor(&user.id, Some(secret), Some(now)).await?;

        TwoFactorEnabled {
            user_id: user.id.clone(),
            ip_address: ip.to_owned(),
            user_agent: user_agent.map(str::to_owned),
        }
        .dispatch()
        .await?;

        if self.broadcast.enabled() {
            self.broadcast.security(&user.id, "two_factor_enabled", None);
        }

        let confirmed_at = confirmed.two_factor_confirmed_at;
        let (iso, _, _) = crate::support::presentation::date::pack(confirmed_at, "en");

        Ok(Ok(json!({ "confirmed_at": iso })))
    }

    /// `disable($user, $code)`: both the secret and its confirmation are cleared.
    ///
    /// # Errors
    ///
    /// The store's own failure; no enrollment is `422`, a wrong code `401`.
    pub async fn disable(
        &self,
        user_id: &str,
        code: &str,
        ip: &str,
        user_agent: Option<&str>,
        now: Timestamp,
    ) -> laravel::Result<Result<(), AuthFailure>> {
        let Some(user) = self.users.find_by_id(user_id).await? else {
            return Ok(Err(AuthFailure::new(localized("en", "api/users.not_found"), 404)));
        };

        let secret = user
            .two_factor_secret
            .as_deref()
            .filter(|secret| !secret.trim().is_empty());
        if secret.is_none() || !user.two_factor_enabled() {
            return Ok(Err(AuthFailure::new(
                localized("en", "api/auth.two_factor_not_enabled"),
                422,
            )));
        }

        if !two_factor::verify(
            secret.unwrap_or_default(),
            code,
            self.window,
            crate::support::unix_seconds(now),
        ) {
            return Ok(Err(AuthFailure::new(
                localized("en", "api/auth.invalid_two_factor_code"),
                401,
            )));
        }

        self.users.store_two_factor(&user.id, None, None).await?;

        TwoFactorDisabled {
            user_id: user.id.clone(),
            ip_address: ip.to_owned(),
            user_agent: user_agent.map(str::to_owned),
        }
        .dispatch()
        .await?;

        if self.broadcast.enabled() {
            self.broadcast.security(&user.id, "two_factor_disabled", None);
        }

        Ok(Ok(()))
    }
}

/// `DiscordOAuthService::authorizeUrl($state)`: the authorize URL with this install's client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordOAuthConfig {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
}

impl DiscordOAuthConfig {
    pub const AUTHORIZE_URL: &'static str = "https://discord.com/api/oauth2/authorize";
    pub const SCOPES: &'static str = "identify connections";

    pub fn is_configured(&self) -> bool {
        !self.client_id.is_empty() && !self.client_secret.is_empty() && !self.redirect_uri.is_empty()
    }

    /// The URL the SPA redirects the browser to.
    ///
    /// # Errors
    ///
    /// [`OAuthFailure`] at `503` when a credential is missing.
    pub fn authorize_url(&self, state: &str) -> Result<String, OAuthFailure> {
        if !self.is_configured() {
            return Err(OAuthFailure::new(
                crate::localization::get(
                    crate::localization::FALLBACK,
                    "api/identity.oauth.discord_not_configured",
                ),
                503,
            ));
        }

        let query = [
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", Self::SCOPES),
            ("state", state),
            ("prompt", "consent"),
        ]
        .iter()
        .map(|(key, value)| format!("{}={}", php_quote(key), php_quote(value)))
        .collect::<Vec<_>>()
        .join("&");

        Ok(format!("{}?{query}", Self::AUTHORIZE_URL))
    }
}

/// `http_build_query()`'s default encoding: space is `+`, `.` and `-` stay.
fn php_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(byte as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }

    out
}

/// The authorize-url answer, once the state is sealed and the URL built.
///
/// # Errors
///
/// A refused return path (`422`), a missing SPA origin (`503`), a missing Discord client
/// (`503`), or the encrypter's own failure.
pub fn authorize_url_for(
    return_url: &OAuthReturnUrl,
    config: &DiscordOAuthConfig,
    user_id: &str,
    intent: &str,
    return_path: &str,
    now: Timestamp,
) -> Result<String, AuthFailure> {
    let target = return_url
        .from_spa_path(return_path)
        .map_err(|failure| AuthFailure::new(failure.message, failure.status))?;
    let state = super::oauth_state::encode(user_id, intent, Some(&target), now)
        .map_err(|error| AuthFailure::new(error.to_string(), 500))?;

    config
        .authorize_url(&state)
        .map_err(|failure| AuthFailure::new(failure.message, failure.status))
}

/// `Str::random($length)`: alphanumerics, the charset `random_bytes` search uses.
fn random_token(length: usize) -> String {
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

    let mut bytes = vec![0u8; length * 2];
    getrandom::fill(&mut bytes).expect("the OS random source");

    bytes
        .into_iter()
        .map(|byte| CHARSET[byte as usize % CHARSET.len()] as char)
        .take(length)
        .collect()
}

/// `hash_equals()`: same length, then a comparison that does not stop at the first mismatch.
fn constant_time_equals(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }

    left.iter().zip(right).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}
