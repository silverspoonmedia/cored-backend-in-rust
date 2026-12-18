//! `DiscordOAuthState`: the `state` query parameter of the Discord connect flow.
//!
//! The SPA asks for an authorize URL with an intent and a return path; the API mints an opaque
//! string that carries both, plus the user and an expiry, sealed with the application key
//! (`Crypt`, which is what PHP hands it to). The callback decrypts it and trusts nothing else —
//! an attacker who edits the state cannot produce one that opens, and one older than fifteen
//! minutes is refused even though it still opens.

use laravel::time::Timestamp;

use super::error::OAuthFailure;

/// How long a state stays valid after it was minted.
pub const STATE_TTL_MINUTES: i64 = 15;

/// The payload a state carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthState {
    pub user_id: String,
    pub intent: String,
    pub return_to: Option<String>,
}

/// `DiscordOAuthState::encode($userId, $intent, $returnTo)`.
///
/// # Errors
///
/// The encrypter's own failure — no `APP_KEY`, or a key the cipher cannot use.
pub fn encode(user_id: &str, intent: &str, return_to: Option<&str>, now: Timestamp) -> Result<String, laravel::Error> {
    let payload = serde_json::json!({
        "user_id": user_id,
        "intent": intent,
        "return_to": return_to,
        "exp": crate::support::unix_seconds(now) + STATE_TTL_MINUTES * 60,
    });

    laravel::crypt::encrypt(&payload)
}

/// `DiscordOAuthState::decode($state)`: the payload when it opens and has not expired.
///
/// # Errors
///
/// [`OAuthFailure`] with the `InvalidArgumentException`'s sentence and PHP's `422` (the
/// controller catches it and redirects to `error`, so the status is only the domain's).
pub fn decode(state: &str, now: Timestamp) -> Result<OAuthState, OAuthFailure> {
    let payload: serde_json::Value =
        laravel::crypt::decrypt(state).map_err(|_| OAuthFailure::new("Invalid OAuth state.", 422))?;

    let expires = payload.get("exp").and_then(serde_json::Value::as_i64).unwrap_or(0);
    if expires < crate::support::unix_seconds(now) {
        return Err(OAuthFailure::new("OAuth state expired.", 422));
    }

    let user_id = payload
        .get("user_id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let intent = payload
        .get("intent")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();

    if user_id.is_empty() || intent.is_empty() {
        return Err(OAuthFailure::new("Invalid OAuth state payload.", 422));
    }

    let return_to = payload
        .get("return_to")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);

    Ok(OAuthState {
        user_id,
        intent,
        return_to,
    })
}
