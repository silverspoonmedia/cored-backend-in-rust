//! `Exceptions\{InvalidMenuParentException,InvalidMenuPositionException,MenuHasChildrenException}`.
//!
//! PHP throws these from the repository and lets `BusinessRuleException` render them: a
//! positioning mistake is `422` with the sentence the exception carries, a branch delete without
//! `cascade` is `409`. The port hands back the sentence so the handler builds the envelope with
//! the status from [`MenuError::status`].

/// One refused menu mutation, with the status PHP answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuError {
    /// `InvalidMenuPositionException`: `reference_id` is missing, not a sibling, or is the row itself.
    Position(String),
    /// `InvalidMenuParentException`: a restore whose parent is gone or still trashed.
    Parent(String),
    /// `MenuHasChildrenException`: a branch delete without `cascade`.
    HasChildren(String),
    /// A row the caller named does not exist; the handler answers PHP's `404`.
    NotFound,
    /// The store failed; PHP would have thrown `QueryException`, and the handler answers `500`.
    Store(String),
}

impl MenuError {
    /// PHP's `statusCode()`.
    pub fn status(&self) -> u16 {
        match self {
            Self::HasChildren(_) => 409,
            Self::NotFound => 404,
            Self::Store(_) => 500,
            _ => 422,
        }
    }

    /// The sentence the envelope carries: the translated message PHP threw with.
    pub fn message(&self) -> Option<&str> {
        match self {
            Self::Position(message) | Self::Parent(message) | Self::HasChildren(message) => Some(message),
            Self::Store(message) => Some(message),
            Self::NotFound => None,
        }
    }

    /// The same sentence as a `laravel::Error`, so the handler can answer through `?`.
    pub fn into_error(self) -> laravel::Error {
        match self.message() {
            Some(message) => core_platform::support::envelope::error_of(message.to_owned(), self.status(), None),
            None => laravel::abort(404),
        }
    }
}
