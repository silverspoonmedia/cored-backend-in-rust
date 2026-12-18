//! The credential primitives, pinned: the JWT state machine, 2FA, the sealed OAuth state, and
//! the authorize-url pair — the pieces a login screen and its callback ride on.

use core_platform::identity::auth::{
    Claims, DiscordOAuthConfig, JwtEngine, JwtFailure, JwtRules, OAuthReturnUrl, decode_oauth_state,
    encode_oauth_state, two_factor,
};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

const MODEL_PRVID: &str = "9f15961942cfbc2ec4d07f5d64b76c2430da52f3";

fn stamp(raw: &str) -> Timestamp {
    raw.parse().expect("instant")
}

fn engine() -> JwtEngine {
    JwtEngine::new(JwtRules {
        secret: "test-secret".to_owned(),
        issuer: "http://cored-backend.test".to_owned(),
        ..JwtRules::default()
    })
}

fn claims() -> Claims {
    let now = stamp("2026-03-01T10:00:00Z");
    let token = engine().issue("user-1", false, now).expect("issued");

    engine().parse(&token).expect("verified")
}

#[test]
fn a_php_issued_token_carries_the_claims_the_guard_reads() {
    let claims = claims();

    assert_eq!(claims.iss, "http://cored-backend.test");
    assert_eq!(claims.sub, "user-1");
    assert_eq!(claims.jti.len(), 16, "`Str::random(16)`");
    assert_eq!(claims.prv.as_deref(), Some(MODEL_PRVID), "`sha1(get_class($user))`");
    assert!(!claims.rm);
    assert_eq!(claims.nbf, Some(claims.iat), "PHP stamps `nbf` at the same second");
    assert_eq!(claims.exp, claims.iat + 240 * 60, "the default four-hour TTL");
}

#[test]
fn a_rotation_keeps_the_original_issue_instant_and_takes_a_new_jti() {
    let jwt = engine();
    let issued = stamp("2026-03-01T10:00:00Z");
    let token = jwt.issue("user-1", false, issued).expect("issued");
    let original = jwt.parse(&token).expect("verified");

    let rotated = jwt
        .rotate(&token, stamp("2026-03-01T13:00:00Z"), None)
        .expect("rotated");
    let claims = jwt.parse(&rotated).expect("verified");

    assert_eq!(claims.iat, original.iat, "refresh never slips the session forward");
    assert_ne!(claims.jti, original.jti, "the rotated token is a new blacklist entry");
    assert_eq!(claims.exp, original.iat + 240 * 60, "the TTL restarts from the login");
}

#[test]
fn a_token_expired_past_the_refresh_window_is_the_only_refusal() {
    let jwt = engine();
    let token = jwt
        .issue("user-1", false, stamp("2026-03-01T10:00:00Z"))
        .expect("issued");

    assert!(
        jwt.rotate(&token, stamp("2026-03-14T10:00:00Z"), None).is_ok(),
        "inside `iat + jwt.refresh_ttl` a slept-through TTL still rotates"
    );
    assert_eq!(
        jwt.rotate(&token, stamp("2026-03-21T10:00:00Z"), None),
        Err(JwtFailure::Expired),
        "past the window the refusal is the package's expiry, not a generic invalid"
    );
}

#[test]
fn a_remember_override_wins_over_the_claim_on_rotation() {
    let jwt = engine();
    let token = jwt
        .issue("user-1", false, stamp("2026-03-01T10:00:00Z"))
        .expect("issued");

    let rotated = jwt
        .rotate(&token, stamp("2026-03-01T11:00:00Z"), Some(true))
        .expect("rotated");
    let claims = jwt.parse(&rotated).expect("verified");

    assert!(claims.rm);
    assert_eq!(claims.exp, claims.iat + 20_160 * 60, "`jwt.remember_ttl`, in seconds");
}

#[test]
fn a_forged_token_and_a_locked_prv_are_both_invalid() {
    let jwt = engine();
    let token = jwt
        .issue("user-1", false, stamp("2026-03-01T10:00:00Z"))
        .expect("issued");

    let mut segments: Vec<&str> = token.split('.').collect();
    segments[1] = "eyJzdWIiOiJhZG1pbiJ9";
    assert_eq!(
        jwt.parse(&segments.join(".")),
        Err(JwtFailure::Invalid),
        "a re-signed payload"
    );

    let unlocked = JwtEngine::new(JwtRules {
        secret: "test-secret".to_owned(),
        lock_subject: false,
        ..JwtRules::default()
    });
    let unlocked_token = unlocked
        .issue("user-1", false, stamp("2026-03-01T10:00:00Z"))
        .expect("issued");
    assert!(unlocked.parse(&unlocked_token).expect("no prv required").prv.is_none());
    assert_eq!(
        jwt.parse(&unlocked_token),
        Err(JwtFailure::Invalid),
        "`jwt.lock_subject` refuses a token minted without `prv`"
    );
}

#[test]
fn an_expired_token_is_expired_not_invalid() {
    let token = engine()
        .issue("user-1", false, stamp("2026-03-01T10:00:00Z"))
        .expect("issued");

    assert_eq!(
        engine().decode(&token, stamp("2026-03-01T14:00:01Z")),
        Err(JwtFailure::Expired),
        "the SPA renders the expiry sentence and refreshes, not the invalid one"
    );
    assert!(engine().decode(&token, stamp("2026-03-01T13:59:59Z")).is_ok());
}

#[test]
fn the_totp_vectors_and_otpauth_url_are_google_authenticator_shaped() {
    let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    assert!(two_factor::verify(secret, "287082", 0, 30), "RFC 6238, counter 1");
    assert!(
        two_factor::verify(secret, "287082", 1, 60),
        "one step late is inside the window"
    );
    assert!(!two_factor::verify(secret, "287082", 0, 90), "and outside it is not");
    assert_eq!(
        two_factor::otpauth_url("Cored", "ayu@example.com", "JBSWY3DPEHPK3PXP"),
        "otpauth://totp/Cored:ayu%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=Cored&algorithm=SHA1&digits=6&period=30"
    );
}

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_providers(|providers| {
            providers.add(core_platform::PlatformServiceProvider);
        })
        .refresh_database()
        .create()
}

#[laravel::test(app = create)]
async fn a_sealed_oauth_state_carries_the_user_intent_and_return_path(_app: Application) {
    let now = stamp("2026-03-01T10:00:00Z");
    let state = encode_oauth_state("user-1", "connect", Some("http://spa.test/apps/settings"), now).expect("sealed");
    let decoded = decode_oauth_state(&state, stamp("2026-03-01T10:05:00Z")).expect("opened");

    assert_eq!(decoded.user_id, "user-1");
    assert_eq!(decoded.intent, "connect");
    assert_eq!(decoded.return_to.as_deref(), Some("http://spa.test/apps/settings"));

    let refused = decode_oauth_state(&state, stamp("2026-03-01T10:16:00Z"));
    assert_eq!(
        refused.map_err(|failure| failure.status),
        Err(422),
        "fifteen minutes, then the domain's 422"
    );
}

#[test]
fn an_unconfigured_discord_client_is_a_503_not_a_broken_url() {
    let config = DiscordOAuthConfig {
        client_id: String::new(),
        client_secret: String::new(),
        redirect_uri: String::new(),
    };

    assert_eq!(
        config.authorize_url("state").map_err(|failure| failure.status),
        Err(503)
    );
}

#[test]
fn a_discord_authorize_url_quotes_each_parameter_like_http_build_query() {
    let config = DiscordOAuthConfig {
        client_id: "123".to_owned(),
        client_secret: "s3cret".to_owned(),
        redirect_uri: "http://cored-backend.test/auth/discord/callback".to_owned(),
    };
    let url = config.authorize_url("a+b/c=").expect("configured");

    assert_eq!(
        url,
        "https://discord.com/api/oauth2/authorize?client_id=123&redirect_uri=http%3A%2F%2Fcored-backend.test%2Fauth%2Fdiscord%2Fcallback&response_type=code&scope=identify+connections&state=a%2Bb%2Fc%3D&prompt=consent"
    );
}

#[test]
fn only_an_apps_path_on_an_allowed_origin_is_a_return_target() {
    let return_url = OAuthReturnUrl {
        spa_url: "http://spa.test".to_owned(),
        allowed_origins: vec!["http://cored-backend.test".to_owned(), "http://spa.test".to_owned()],
    };

    assert_eq!(
        return_url
            .from_spa_path("/apps/settings/connections")
            .map(|url| url.to_string()),
        Ok("http://spa.test/apps/settings/connections".to_owned())
    );
    assert_eq!(
        return_url.from_spa_path("/dashboard").map_err(|failure| failure.status),
        Err(422),
        "the SPA only comes back to an `/apps/` screen"
    );
}
