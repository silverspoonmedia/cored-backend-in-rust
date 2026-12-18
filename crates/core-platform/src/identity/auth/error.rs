//! `IdentityOAuthException`: the OAuth round trip's own failure, carrying its status.
//!
//! PHP throws it with a status (`503` for missing configuration, `422` for a refused exchange,
//! `502` for an upstream that would not answer) and the handler renders it as the envelope's
//! error body. The sentence is the locale's, resolved when the failure is built — the same
//! instant PHP resolves `__()` in the exception's constructor.

use crate::support::envelope;

/// One refused OAuth step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthFailure {
    pub message: String,
    pub status: u16,
}

impl OAuthFailure {
    pub fn new(message: impl Into<String>, status: u16) -> Self {
        Self {
            message: message.into(),
            status,
        }
    }

    /// The envelope body a handler returns with `?`, at this failure's own status.
    pub fn into_error(self) -> laravel::Error {
        envelope::error_of(self.message, self.status, None)
    }
}

impl std::fmt::Display for OAuthFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for OAuthFailure {}

/// A sentence for the locale the request runs in, resolved now.
pub fn localized(key: &str, locale: &str) -> String {
    crate::localization::get(locale, key)
}
