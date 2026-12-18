//! The JSON envelope, list pagination, row actions, and display companions.
//!
//! Each module is the Rust counterpart of one PHP support class, so a handler in a
//! domain crate reads the same way it does on the PHP side:
//!
//! | Rust | PHP |
//! | --- | --- |
//! | [`envelope`] | `App\Support\ApiResponder` |
//! | [`pagination`] | `App\Support\ListQueryPaginator` |
//! | [`row_action`] | `App\Support\ListActions\QueryRowAction` |
//! | [`presentation`] | `App\Support\Presentation\*Presenter` |

pub mod base32;
pub mod envelope;
pub mod hash;
pub mod pagination;
pub mod presentation;
pub mod row_action;

/// `now()` as the instant type the database and the token engine read.
///
/// `laravel::now()` is the framework's zoned clock; every column and claim in this crate is a
/// UTC instant, so the conversion happens here once rather than at each call site.
pub fn instant() -> laravel::time::Timestamp {
    let zoned = laravel::now();

    zoned.timestamp()
}

/// The UTC instant every column in this workspace stores.
pub type Instant = laravel::time::Timestamp;

/// `now()->timestamp`: the whole second of the application clock.
///
/// Database columns hold seconds, so every comparison against a stored instant is made in
/// seconds rather than in nanoseconds; this is the one place the truncation happens.
pub fn unix_seconds(at: laravel::time::Timestamp) -> i64 {
    at.duration_since(laravel::time::Timestamp::UNIX_EPOCH).as_secs()
}
