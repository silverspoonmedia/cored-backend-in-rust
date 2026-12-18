//! `App\Domain\Identity`'s auth surface: the JWT, the cookies around it, the credential
//! services, and the captcha gate.
//!
//! The pieces are the ones PHP's `Domain/Identity/{Services/Auth,Support,Http/Requests/Auth}`
//! trees hold, and they keep PHP's seams:
//!
//! | Module | PHP | What it decides |
//! | --- | --- | --- |
//! | [`jwt`] | `php-open-source-saver/jwt-auth` | claims, rotation, the blacklist |
//! | [`throttle`] | `AuthLoginThrottle` | failure-only, identity + IP counters |
//! | [`cookie`] | `SpaAuthCookie`, `SpaCsrf` | the two `__Host-` cookies |
//! | [`two_factor`] | `pragmarx/google2fa` + chillerlan | TOTP and the QR payload |
//! | [`oauth_return_url`] | `OAuthReturnUrl` | where a browser may come back to |
//! | [`oauth_state`] | `DiscordOAuthState` | the sealed OAuth `state` |
//! | [`requests`] | `Http/Requests/Auth/*` | the 422 each endpoint may answer |
//! | [`service`] | `AuthService` | login, challenge, refresh, logout, me |
//! | [`account`] | `PasswordResetService`, `TwoFactorService`, … | the rest of the account |
//! | [`events`] | `Domain/Identity/Events/*` | the audit inputs and the pings |
//!
//! A host binds the stores and transports; nothing here reads a request or a setting on its
//! own, which is what lets a whole login scenario run against an in-memory store.

pub mod account;
pub mod cookie;
pub mod error;
pub mod events;
pub mod hcaptcha;
pub mod jwt;
pub mod oauth_return_url;
pub mod oauth_state;
pub mod requests;
pub mod service;
pub mod throttle;
pub mod two_factor;

pub use account::{
    DiscordOAuthConfig, EmailVerificationService, PasswordBrokerRules, PasswordMailer, PasswordResetService,
    PasswordResetTokens, TwoFactorService, authorize_url_for,
};
pub use cookie::{AUTH_COOKIE_NAME, CSRF_COOKIE_NAME, CSRF_HEADER, auth_cookie, csrf_cookie, forget_auth_cookie};
pub use error::OAuthFailure;
pub use events::{
    AuthStateChanged, LoginFailed, LoginSuccessful, PasswordChanged, SecurityStateChanged, TwoFactorChallengeIssued,
    TwoFactorDisabled, TwoFactorEnabled, TwoFactorLoginFailed, UserLoggedOut,
};
pub use hcaptcha::{HcaptchaSettings, HcaptchaVerifier};
pub use jwt::{Claims, JwtEngine, JwtFailure, JwtRules, MODEL_PRVID, blacklist_key};
pub use oauth_return_url::OAuthReturnUrl;
pub use oauth_state::{OAuthState, decode as decode_oauth_state, encode as encode_oauth_state};
pub use requests::{
    ChangePassword, DiscordAuthorizeUrl, ForgotPassword, Login, Register, ResetPassword, TwoFactorCode, TwoFactorLogin,
    UpdateLocale,
};
pub use service::{
    AuthBroadcast, AuthFailure, AuthPatch, AuthPayload, AuthService, AuthSettings, AuthUser, AuthUserStore,
    ChallengeCache, Client, ImplicitActivator, LoginOutcome, NoActivator, NoBroadcast, NoChallengeCache,
    TWO_FACTOR_CACHE_PREFIX, TWO_FACTOR_CACHE_TTL_SECONDS, present_user,
};
pub use throttle::{AuthLoginThrottle, ThrottleRules, sha1_hex};
pub use two_factor::{generate_secret, otpauth_url, render_svg, setup_payload, verify as verify_totp};
