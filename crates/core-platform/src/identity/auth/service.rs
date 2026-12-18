//! `App\Domain\Identity\Services\Auth\*`: what a credential exchange does, in PHP's order.
//!
//! The four services sit on the same three collaborators — the user table, the JWT engine, and
//! the collaborators a host may bind (the throttle, the 2FA challenge cache, the product
//! activator, the realtime broadcast). None of them is a request: the caller passes the
//! instant, the client address and the user agent, so a scenario is provable without a socket.
//!
//! Two behaviours are the ones a reader will look for:
//!
//! * **Login throttles on failure only.** `ensure_not_locked` runs before the password is
//!   checked and consumes nothing; a wrong password records one attempt on both counters, a
//!   right one clears the identity counter and leaves the per-IP backstop.
//! * **A 2FA user gets no token from the first step.** The password check passes, the package
//!   token is thrown away, and a random challenge token is cached for five minutes; only the
//!   second step, with a valid TOTP code, issues a real JWT.

use std::sync::Arc;

use serde_json::{Value, json};

use super::events::{LoginFailed, LoginSuccessful, TwoFactorChallengeIssued, TwoFactorLoginFailed, UserLoggedOut};
use super::jwt::{Claims, JwtEngine, JwtFailure};
use super::throttle::AuthLoginThrottle;
use super::two_factor::verify;
use crate::identity::RoleService;
use crate::support::instant;
use crate::support::presentation::date;
use laravel::time::Timestamp;

/// The challenge's cache prefix and lifetime, `AuthService`'s two constants.
pub const TWO_FACTOR_CACHE_PREFIX: &str = "2fa_token:";
pub const TWO_FACTOR_CACHE_TTL_SECONDS: i64 = 300;

/// What the JWT and the challenge cache need to know about a user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthUser {
    pub id: String,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    /// `two_factor_secret` — present the moment setup starts, confirmed or not.
    pub two_factor_secret: Option<String>,
    pub two_factor_confirmed_at: Option<Timestamp>,
    /// `users.locale`, when the column exists.
    pub locale: Option<String>,
}

impl AuthUser {
    /// `hasTwoFactorSecret() && two_factor_confirmed_at !== null`.
    pub fn two_factor_enabled(&self) -> bool {
        self.two_factor_secret
            .as_deref()
            .is_some_and(|secret| !secret.trim().is_empty())
            && self.two_factor_confirmed_at.is_some()
    }

    /// `hasVerifiedEmail()`.
    pub fn email_verified(&self) -> bool {
        self.email_verified_at.is_some()
    }
}

/// `UserRepositoryInterface` as the auth flow reads it.
#[async_trait::async_trait]
pub trait AuthUserStore: Send + Sync {
    async fn find_by_id(&self, id: &str) -> laravel::Result<Option<AuthUser>>;
    async fn find_by_email(&self, email: &str) -> laravel::Result<Option<AuthUser>>;
    /// `create()`: the password already hashed.
    async fn create(&self, name: &str, email: &str, password_hash: &str) -> laravel::Result<AuthUser>;
    /// `update()`: only the attributes present, and PHP's cast hashes the password.
    async fn update(&self, id: &str, patch: AuthPatch<'_>) -> laravel::Result<AuthUser>;
    async fn mark_email_verified(&self, id: &str) -> laravel::Result<AuthUser>;
    async fn store_two_factor(
        &self,
        id: &str,
        secret: Option<&str>,
        confirmed_at: Option<Timestamp>,
    ) -> laravel::Result<AuthUser>;
    async fn update_locale(&self, id: &str, locale: &str) -> laravel::Result<()>;
    /// The user's own attributed permissions, `getAllPermissions()->pluck('name')`.
    async fn permission_names(&self, id: &str) -> laravel::Result<Vec<String>>;
    /// The pivot's role names, in the order the table returns them.
    async fn role_names(&self, id: &str) -> laravel::Result<Vec<String>>;
    /// The stored password hash, for the credential check.
    async fn password_hash(&self, id: &str) -> laravel::Result<Option<String>>;
    /// Does a role with this exact name exist for the `api` guard?
    async fn role_exists(&self, name: &str) -> laravel::Result<bool>;
    /// `syncRoles([$role])` for a freshly registered user.
    async fn assign_role(&self, id: &str, role: &str) -> laravel::Result<()>;
}

/// The columns a mutation may set, as `$repository->update()` takes them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthPatch<'a> {
    pub password_hash: Option<&'a str>,
    pub remember_token: Option<&'a str>,
}

/// `UserPresenter::present($user)`: the auth payload's `user` object.
pub fn present_user(user: &AuthUser, role_names: &[String], permission_names: &[String], locale: &str) -> Value {
    let (iso, formatted, human) = date::pack(user.email_verified_at, locale);

    let mut object = serde_json::Map::new();
    object.insert("id".to_owned(), Value::String(user.id.clone()));
    object.insert("name".to_owned(), Value::String(user.name.clone()));
    object.insert("email".to_owned(), Value::String(user.email.clone()));
    object.insert("email_verified_at".to_owned(), option(iso));
    object.insert("email_verified_at_formatted".to_owned(), option(formatted));
    object.insert("email_verified_at_human".to_owned(), option(human));
    object.insert("two_factor_enabled".to_owned(), Value::Bool(user.two_factor_enabled()));
    object.insert(
        "roles".to_owned(),
        Value::Array(role_names.iter().cloned().map(Value::String).collect()),
    );
    object.insert(
        "permissions".to_owned(),
        Value::Array(permission_names.iter().cloned().map(Value::String).collect()),
    );

    Value::Object(object)
}

fn option(value: Option<String>) -> Value {
    value.map_or(Value::Null, Value::String)
}

/// The 2FA challenge cache, sealed: `SensitiveCacheValue` over the challenge's own key.
#[async_trait::async_trait]
pub trait ChallengeCache: Send + Sync {
    /// `Cache::put($key, $sealed, 300)`.
    async fn put(&self, key: &str, challenge: &Value) -> laravel::Result<()>;

    /// `Cache::pull($key)`: read once, then gone — a challenge cannot be replayed.
    async fn pull(&self, key: &str) -> laravel::Result<Option<Value>>;
}

/// Nothing cached: a host with no cache binding fails the challenge closed.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoChallengeCache;

#[async_trait::async_trait]
impl ChallengeCache for NoChallengeCache {
    async fn put(&self, _key: &str, _challenge: &Value) -> laravel::Result<()> {
        Ok(())
    }

    async fn pull(&self, _key: &str) -> laravel::Result<Option<Value>> {
        Ok(None)
    }
}

/// `ProductActivationService::activateImplicit()` for the keys the product registry marks
/// implicit; a failure is logged and registration goes on.
#[async_trait::async_trait]
pub trait ImplicitActivator: Send + Sync {
    async fn activate_implicit(&self, user: &AuthUser, product_key: &str) -> laravel::Result<()>;
    /// `ProductRegistry::implicitProductKeys()`.
    fn implicit_product_keys(&self) -> Vec<String>;
}

/// No product registry bound: PHP's `foreach` over an empty list.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoActivator;

#[async_trait::async_trait]
impl ImplicitActivator for NoActivator {
    async fn activate_implicit(&self, _user: &AuthUser, _product_key: &str) -> laravel::Result<()> {
        Ok(())
    }

    fn implicit_product_keys(&self) -> Vec<String> {
        Vec::new()
    }
}

/// `AuthStateBroadcast`: the personal-channel pings, fired only when broadcasting is configured.
pub trait AuthBroadcast: Send + Sync {
    fn enabled(&self) -> bool;
    fn state(&self, user_id: &str, action: &str, login_method: Option<&str>);
    fn security(&self, user_id: &str, action: &str, method: Option<&str>);
}

/// Not configured: every ping is dropped, which is what a local install does.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoBroadcast;

impl AuthBroadcast for NoBroadcast {
    fn enabled(&self) -> bool {
        false
    }

    fn state(&self, _user_id: &str, _action: &str, _login_method: Option<&str>) {}

    fn security(&self, _user_id: &str, _action: &str, _method: Option<&str>) {}
}

/// The settings the auth flow reads, resolved once per request by the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthSettings {
    pub default_role: String,
    pub two_factor_window: u32,
    pub two_factor_issuer: String,
    pub password_reset_expire_minutes: i64,
    pub password_reset_throttle_seconds: i64,
    pub user_locale_column: Option<String>,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            default_role: "User".to_owned(),
            two_factor_window: 1,
            two_factor_issuer: "Monolith".to_owned(),
            password_reset_expire_minutes: 60,
            password_reset_throttle_seconds: 60,
            user_locale_column: Some("locale".to_owned()),
        }
    }
}

/// A failure a credential endpoint answers with, already carrying its sentence and status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthFailure {
    pub message: String,
    pub status: u16,
    /// Some flows render `data` beside the message (a validation object, a conflict detail).
    pub data: Option<Value>,
}

impl AuthFailure {
    pub fn new(message: impl Into<String>, status: u16) -> Self {
        Self {
            message: message.into(),
            status,
            data: None,
        }
    }

    pub fn into_error(self) -> laravel::Error {
        crate::support::envelope::error_of(self.message, self.status, self.data)
    }

    /// `TooManyAttempts` read as the envelope's `429`; the headers stay with the middleware.
    pub fn throttled(seconds: u64) -> Self {
        Self::new("Too Many Attempts.", 429).with_data(json!({ "retry_after": seconds }))
    }

    fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }
}

impl std::fmt::Display for AuthFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AuthFailure {}

/// The token-bearing half of a login or refresh answer.
#[derive(Debug, Clone, PartialEq)]
pub struct AuthPayload {
    pub user: Value,
    pub token: String,
    pub token_type: String,
    pub expires_in: i64,
    pub remember: bool,
}

impl AuthPayload {
    /// `['user' => …, 'token' => …, 'token_type' => 'bearer', 'expires_in' => …]`.
    pub fn to_value(&self) -> Value {
        json!({
            "user": self.user,
            "token": self.token,
            "token_type": self.token_type,
            "expires_in": self.expires_in,
            "remember": self.remember,
        })
    }

    /// `AuthController::withSpaCookie()`'s body: the token moved out of the JSON.
    pub fn cookie_mode(&self) -> Value {
        json!({
            "user": self.user,
            "token_type": self.token_type,
            "expires_in": self.expires_in,
            "remember": self.remember,
        })
    }
}

/// Where a credential exchange happened: `request()->ip()` and `request()->userAgent()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    pub ip: String,
    pub user_agent: Option<String>,
}

impl Client {
    pub fn new(ip: impl Into<String>, user_agent: Option<String>) -> Self {
        Self {
            ip: ip.into(),
            user_agent,
        }
    }

    fn ip_or_unknown(&self) -> String {
        if self.ip.trim().is_empty() {
            "unknown".to_owned()
        } else {
            self.ip.clone()
        }
    }
}

/// `AuthService`: register, login, the 2FA second step, refresh, logout, me.
pub struct AuthService<'a, S, R, B = NoBroadcast> {
    pub users: &'a S,
    pub roles: &'a RoleService<R>,
    pub jwt: &'a JwtEngine,
    pub throttle: &'a AuthLoginThrottle,
    pub challenges: &'a dyn ChallengeCache,
    pub activator: &'a dyn ImplicitActivator,
    pub settings: &'a AuthSettings,
    pub broadcast: Arc<B>,
}

/// What a login or register answers: the payload, or the 2FA challenge that holds its place.
#[derive(Debug, Clone, PartialEq)]
pub enum LoginOutcome {
    Authenticated(Box<AuthPayload>),
    TwoFactorRequired {
        user: Value,
        two_factor_token: String,
        expires_in: i64,
        remember: bool,
    },
}

impl LoginOutcome {
    /// The body the auth controller answers with.
    pub fn to_value(&self) -> Value {
        match self {
            Self::Authenticated(payload) => payload.to_value(),
            Self::TwoFactorRequired {
                user,
                two_factor_token,
                expires_in,
                remember,
            } => json!({
                "user": user,
                "two_factor_required": true,
                "two_factor_token": two_factor_token,
                "two_factor_token_expires_in": expires_in,
                "remember": remember,
            }),
        }
    }
}

impl<'a, S, R, B> AuthService<'a, S, R, B>
where
    S: AuthUserStore,
    R: crate::identity::RbacStore,
    B: AuthBroadcast,
{
    /// `register($data)`.
    ///
    /// # Errors
    ///
    /// [`AuthFailure`] when the default role is missing (PHP's `assignRole` throws), or the
    /// store's own failure.
    pub async fn register(
        &self,
        name: &str,
        email: &str,
        password: &str,
        _client: &Client,
        locale: &str,
    ) -> laravel::Result<Result<AuthPayload, AuthFailure>> {
        let password_hash = laravel::hash::make(password).await?.into_string();
        let user = self.users.create(name, email, &password_hash).await?;

        if let Some(failure) = self.assign_default_role(&user.id).await? {
            return Ok(Err(failure));
        }

        for product_key in self.activator.implicit_product_keys() {
            // `Log::warning`, not an abort: a missing activation row is created on first access.
            let _ = self.activator.activate_implicit(&user, &product_key).await;
        }

        let payload = self.build_auth_payload(&user, None, None, false, locale).await?;

        Ok(Ok(payload))
    }

    /// `login($credentials)`.
    ///
    /// # Errors
    ///
    /// The store's own failure. A refused credential is `Ok(Err(…))` — it is an answer, not a
    /// fault — so the caller renders the envelope's `401`.
    pub async fn login(
        &self,
        email: &str,
        password: &str,
        remember: bool,
        client: &Client,
        _now: Timestamp,
        locale: &str,
    ) -> laravel::Result<Result<LoginOutcome, AuthFailure>> {
        if let Some(locked) = self.throttle.ensure_not_locked(email).await? {
            return Ok(Err(AuthFailure::throttled(locked.retry_after().as_secs())));
        }

        let Some(user) = self.users.find_by_email(email).await? else {
            return self.refuse_login(email, client, locale).await;
        };
        let Some(stored) = self.users.password_hash(&user.id).await? else {
            return self.refuse_login(email, client, locale).await;
        };
        if !laravel::hash::check(password, &stored).await {
            return self.refuse_login(email, client, locale).await;
        }

        // Valid credentials: the identity counter is cleared, the address backstop survives.
        self.throttle.clear(email).await?;

        if user.two_factor_enabled() {
            TwoFactorChallengeIssued {
                user_id: user.id.clone(),
                ip_address: client.ip_or_unknown(),
                user_agent: client.user_agent.clone(),
            }
            .dispatch()
            .await?;

            let presented = self.present(&user, locale).await?;
            let (token, expires_in) = self.issue_challenge(&user.id, remember).await?;

            return Ok(Ok(LoginOutcome::TwoFactorRequired {
                user: presented,
                two_factor_token: token,
                expires_in,
                remember,
            }));
        }

        LoginSuccessful {
            user_id: user.id.clone(),
            ip_address: client.ip_or_unknown(),
            user_agent: client.user_agent.clone(),
            login_method: "password".to_owned(),
        }
        .dispatch()
        .await?;

        let payload = self.build_auth_payload(&user, None, None, remember, locale).await?;

        Ok(Ok(LoginOutcome::Authenticated(Box::new(payload))))
    }

    /// `loginWithTwoFactorToken($token, $code)`.
    ///
    /// # Errors
    ///
    /// The store's own failure; a refused code is `Ok(Err(…))` at `401`.
    pub async fn login_with_two_factor_token(
        &self,
        two_factor_token: &str,
        code: &str,
        remember_override: Option<bool>,
        client: &Client,
        now: Timestamp,
        locale: &str,
    ) -> laravel::Result<Result<AuthPayload, AuthFailure>> {
        let scope = format!("2fa:{}", super::throttle::sha1_hex(two_factor_token));

        if let Some(locked) = self.throttle.ensure_not_locked(&scope).await? {
            return Ok(Err(AuthFailure::throttled(locked.retry_after().as_secs())));
        }

        let key = format!("{TWO_FACTOR_CACHE_PREFIX}{two_factor_token}");
        let challenge = self.challenges.pull(&key).await?;
        let challenge = challenge
            .filter(|value| value.get("user_id").and_then(Value::as_str).is_some() && value.get("remember").is_some());

        let Some(challenge) = challenge else {
            self.throttle.record_failure(&scope).await?;
            TwoFactorLoginFailed {
                ip_address: client.ip_or_unknown(),
                reason: "invalid_token".to_owned(),
                user_agent: client.user_agent.clone(),
                user_id: None,
            }
            .dispatch()
            .await?;

            return Ok(Err(AuthFailure::new(
                localized(locale, "api/auth.invalid_two_factor_code"),
                401,
            )));
        };

        let user_id = challenge
            .get("user_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let remember = challenge.get("remember").and_then(Value::as_bool).unwrap_or(false);
        let remember = remember_override.unwrap_or(remember);

        let user = self.users.find_by_id(&user_id).await?;
        let verified = match &user {
            Some(user) => self.verify_login_code(user, code, now),
            None => false,
        };

        if !verified {
            self.throttle.record_failure(&scope).await?;
            TwoFactorLoginFailed {
                ip_address: client.ip_or_unknown(),
                reason: "invalid_code".to_owned(),
                user_agent: client.user_agent.clone(),
                user_id: user.as_ref().map(|user| user.id.clone()),
            }
            .dispatch()
            .await?;

            return Ok(Err(AuthFailure::new(
                localized(locale, "api/auth.invalid_two_factor_code"),
                401,
            )));
        }

        let user = user.expect("a verified code needs a user");
        LoginSuccessful {
            user_id: user.id.clone(),
            ip_address: client.ip_or_unknown(),
            user_agent: client.user_agent.clone(),
            login_method: "two_factor".to_owned(),
        }
        .dispatch()
        .await?;

        let payload = self.build_auth_payload(&user, None, None, remember, locale).await?;

        Ok(Ok(payload))
    }

    /// `refreshFromToken($token)`.
    ///
    /// # Errors
    ///
    /// The store's own failure; a refused token is `Ok(Err(…))` at `401`.
    pub async fn refresh_from_token(
        &self,
        token: &str,
        remember_override: Option<bool>,
        now: Timestamp,
        locale: &str,
    ) -> laravel::Result<Result<AuthPayload, AuthFailure>> {
        let claims = match self.jwt.parse(token) {
            Ok(claims) => claims,
            Err(failure) => return Ok(Err(jwt_failure(failure, locale))),
        };

        let expired = claims.exp < crate::support::unix_seconds(now);
        if expired && !self.jwt.refresh_allowed(&claims, now) {
            return Ok(Err(jwt_failure(JwtFailure::Expired, locale)));
        }
        if self.jwt.is_revoked(&claims.jti, now).await? {
            return Ok(Err(jwt_failure(JwtFailure::Revoked, locale)));
        }

        let remember = remember_override.unwrap_or(claims.rm);
        let rotated = match self.jwt.rotate(token, now, Some(remember)) {
            Ok(rotated) => rotated,
            Err(failure) => return Ok(Err(jwt_failure(failure, locale))),
        };

        // The predecessor lives one grace period longer, so two tabs refreshing at once both
        // succeed; the successor is what the client keeps.
        self.jwt.blacklist_for_grace(&claims.jti, now).await?;

        let Some(user) = self.users.find_by_id(&claims.sub).await? else {
            return Ok(Err(AuthFailure::new("User not found", 401)));
        };

        let payload = self
            .build_auth_payload(&user, Some(rotated), None, remember, locale)
            .await?;

        Ok(Ok(payload))
    }

    /// `logout()`: `forever` for this token's `jti`, then the event.
    ///
    /// # Errors
    ///
    /// The cache's own failure.
    pub async fn logout(&self, claims: &Claims, client: &Client) -> laravel::Result<()> {
        self.jwt.invalidate(&claims.jti).await?;

        UserLoggedOut {
            user_id: claims.sub.clone(),
            ip_address: client.ip_or_unknown(),
        }
        .dispatch()
        .await
    }

    /// `AuthStateBroadcast::state` through the optional transport: a ping only when configured.
    pub fn announce_state(&self, user_id: &str, action: &str, login_method: Option<&str>) {
        if self.broadcast.enabled() {
            self.broadcast.state(user_id, action, login_method);
        }
    }

    /// `AuthStateBroadcast::security` through the optional transport.
    pub fn announce_security(&self, user_id: &str, action: &str, method: Option<&str>) {
        if self.broadcast.enabled() {
            self.broadcast.security(user_id, action, method);
        }
    }

    /// `me()`: `UserPresenter::present($user)`.
    ///
    /// # Errors
    ///
    /// The store's own failure, or a token whose user is gone.
    pub async fn me(&self, user_id: &str, locale: &str) -> laravel::Result<Result<Value, AuthFailure>> {
        let Some(user) = self.users.find_by_id(user_id).await? else {
            return Ok(Err(AuthFailure::new("User not found", 401)));
        };

        Ok(Ok(self.present(&user, locale).await?))
    }

    /// `resolveRememberForRefresh()`: the body's `remember`, else the token's `rm`, else false.
    pub fn resolve_remember_for_refresh(&self, token: &str, body: Option<&Value>) -> bool {
        if let Some(remember) = body.and_then(|body| body.get("remember")) {
            return match remember {
                Value::Bool(flag) => *flag,
                Value::Number(number) => number.as_i64() == Some(1),
                Value::String(text) => matches!(text.as_str(), "1" | "true"),
                _ => false,
            };
        }

        self.jwt.parse(token).map(|claims| claims.rm).unwrap_or(false)
    }

    /// `buildAuthPayload($user, $token, $ttlMinutes, $remember)`.
    async fn build_auth_payload(
        &self,
        user: &AuthUser,
        token: Option<String>,
        ttl_minutes: Option<i64>,
        remember: bool,
        locale: &str,
    ) -> laravel::Result<AuthPayload> {
        let ttl = ttl_minutes.unwrap_or_else(|| self.jwt.rules().ttl_for(remember));
        let token = match token {
            Some(token) => token,
            None => self
                .jwt
                .issue(&user.id, remember, instant())
                .map_err(|reason| laravel::Error::from(std::io::Error::other(reason)))?,
        };

        Ok(AuthPayload {
            user: self.present(user, locale).await?,
            token,
            token_type: "bearer".to_owned(),
            expires_in: ttl * 60,
            remember,
        })
    }

    async fn present(&self, user: &AuthUser, locale: &str) -> laravel::Result<Value> {
        let roles = self.users.role_names(&user.id).await?;
        let permissions = self.users.permission_names(&user.id).await?;

        Ok(present_user(user, &roles, &permissions, locale))
    }

    async fn issue_challenge(&self, user_id: &str, remember: bool) -> laravel::Result<(String, i64)> {
        let token = laravel::str::uuid7().to_string();
        let key = format!("{TWO_FACTOR_CACHE_PREFIX}{token}");
        let challenge = json!({ "user_id": user_id, "remember": remember });

        self.challenges.put(&key, &challenge).await?;

        Ok((token, TWO_FACTOR_CACHE_TTL_SECONDS))
    }

    async fn refuse_login(
        &self,
        email: &str,
        client: &Client,
        locale: &str,
    ) -> laravel::Result<Result<LoginOutcome, AuthFailure>> {
        self.throttle.record_failure(email).await?;
        LoginFailed {
            email: email.to_owned(),
            ip_address: client.ip_or_unknown(),
            user_agent: client.user_agent.clone(),
        }
        .dispatch()
        .await?;

        Ok(Err(AuthFailure::new(
            localized(locale, "api/auth.invalid_credentials"),
            401,
        )))
    }

    async fn assign_default_role(&self, user_id: &str) -> laravel::Result<Option<AuthFailure>> {
        let role = self.settings.default_role.clone();
        if role.trim().is_empty() {
            return Ok(None);
        }

        let known = self.users.role_exists(&role).await?;

        if !known {
            return Ok(Some(AuthFailure::new(
                format!("There is no role named `{role}` for guard `api`."),
                500,
            )));
        }

        self.users.assign_role(user_id, &role).await?;

        Ok(None)
    }

    fn verify_login_code(&self, user: &AuthUser, code: &str, now: Timestamp) -> bool {
        let Some(secret) = user
            .two_factor_secret
            .as_deref()
            .filter(|secret| !secret.trim().is_empty())
        else {
            return false;
        };

        user.two_factor_enabled()
            && verify(
                secret,
                code,
                self.settings.two_factor_window,
                crate::support::unix_seconds(now),
            )
    }
}

/// A `JwtFailure` as the envelope PHP answers (`api/auth.token_*`).
pub fn jwt_failure(failure: JwtFailure, locale: &str) -> AuthFailure {
    let key = match failure {
        JwtFailure::Expired => "api/auth.token_expired",
        JwtFailure::Revoked => "api/auth.token_revoked",
        JwtFailure::Invalid => "api/auth.token_invalid",
    };

    AuthFailure::new(localized(locale, key), 401)
}

pub(crate) fn localized(locale: &str, key: &str) -> String {
    crate::localization::get(locale, key)
}
