//! The Identity auth events: the audit trail's inputs and the two personal-channel pings.
//!
//! `LogAuthenticationEvents` listens to every one of them, so each carries what an audit row
//! needs and nothing else — a login failure carries the attempted address, never a password.
//! The two `*StateChanged` events are `ShouldBroadcastNow` on `private-App.Models.User.{id}`,
//! so a second open tab refreshes its "signed in" or "2FA on" badge without polling.

use laravel::event::Event;

/// `App\Domain\Identity\Events\LoginFailed`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
pub struct LoginFailed {
    pub email: String,
    pub ip_address: String,
    pub user_agent: Option<String>,
}

/// `App\Domain\Identity\Events\LoginSuccessful`: `loginMethod` is `password` or `two_factor`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
pub struct LoginSuccessful {
    pub user_id: String,
    pub ip_address: String,
    pub user_agent: Option<String>,
    pub login_method: String,
}

/// `App\Domain\Identity\Events\TwoFactorChallengeIssued`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
pub struct TwoFactorChallengeIssued {
    pub user_id: String,
    pub ip_address: String,
    pub user_agent: Option<String>,
}

/// `App\Domain\Identity\Events\TwoFactorLoginFailed`: `reason` is `invalid_token` or
/// `invalid_code`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
pub struct TwoFactorLoginFailed {
    pub ip_address: String,
    pub reason: String,
    pub user_agent: Option<String>,
    pub user_id: Option<String>,
}

/// `App\Domain\Identity\Events\UserLoggedOut`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
pub struct UserLoggedOut {
    pub user_id: String,
    pub ip_address: String,
}

/// `App\Domain\Identity\Events\PasswordChanged`: `method` is `change` or `reset`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
pub struct PasswordChanged {
    pub user_id: String,
    pub ip_address: String,
    pub method: String,
}

/// `App\Domain\Identity\Events\TwoFactorEnabled`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
pub struct TwoFactorEnabled {
    pub user_id: String,
    pub ip_address: String,
    pub user_agent: Option<String>,
}

/// `App\Domain\Identity\Events\TwoFactorDisabled`.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
pub struct TwoFactorDisabled {
    pub user_id: String,
    pub ip_address: String,
    pub user_agent: Option<String>,
}

/// `App\Domain\Identity\Events\AuthStateChanged`: action, plus the login method when there is one.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(private = "App.Models.User.{user_id}", name = "auth.state.changed", immediately))]
pub struct AuthStateChanged {
    pub user_id: String,
    pub action: String,
    pub login_method: Option<String>,
}

/// `App\Domain\Identity\Events\SecurityStateChanged`: action, plus the change method when there
/// is one.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
#[event(broadcast(private = "App.Models.User.{user_id}", name = "auth.security.changed", immediately))]
pub struct SecurityStateChanged {
    pub user_id: String,
    pub action: String,
    pub method: Option<String>,
}

impl AuthStateChanged {
    /// `broadcastWith()`: `array_filter([action, login_method])`, nulls dropped.
    pub fn payload(&self) -> serde_json::Value {
        let mut object = serde_json::Map::new();
        object.insert("action".to_owned(), serde_json::Value::String(self.action.clone()));
        if let Some(method) = &self.login_method {
            object.insert("login_method".to_owned(), serde_json::Value::String(method.clone()));
        }

        serde_json::Value::Object(object)
    }
}

impl SecurityStateChanged {
    /// `broadcastWith()`: `array_filter([action, method])`, nulls dropped.
    pub fn payload(&self) -> serde_json::Value {
        let mut object = serde_json::Map::new();
        object.insert("action".to_owned(), serde_json::Value::String(self.action.clone()));
        if let Some(method) = &self.method {
            object.insert("method".to_owned(), serde_json::Value::String(method.clone()));
        }

        serde_json::Value::Object(object)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_payloads_drop_their_null_field() {
        let state = AuthStateChanged {
            user_id: "u1".to_owned(),
            action: "login".to_owned(),
            login_method: None,
        };
        assert_eq!(state.payload(), serde_json::json!({ "action": "login" }));

        let security = SecurityStateChanged {
            user_id: "u1".to_owned(),
            action: "password_changed".to_owned(),
            method: Some("reset".to_owned()),
        };
        assert_eq!(
            security.payload(),
            serde_json::json!({ "action": "password_changed", "method": "reset" })
        );
    }
}
