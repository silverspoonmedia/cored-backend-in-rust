//! `App\Domain\Currency\Services\CurrencyAdminService`: the catalog read, the settlement
//! pointer, and the activation switch.
//!
//! The settlement rule is the part worth reading twice: marking a currency the settlement one
//! clears every other row first, so the table can only ever hold one settlement currency.

use laravel::db;

use core_platform::localization;

use crate::currency::model::{self, Currency};
use crate::currency::requests::UpdateCurrency;

/// `list()`: `orderBy('code')`, every row.
pub async fn list() -> laravel::Result<Vec<Currency>> {
    model::all().await
}

/// `find($code)`, or `ValidationException::withMessages(['code' => […]])` — the 422 envelope
/// this crate renders at the edge, where the request's locale is known.
pub async fn find(code: &str) -> laravel::Result<Option<Currency>> {
    model::find(code).await
}

/// `update($code, $data)`: the settlement pointer first, then the row's own flags.
pub async fn update(code: &str, data: &UpdateCurrency) -> laravel::Result<Currency> {
    if data.is_settlement == Some(true) {
        db::table("currencies")
            .filter(db::col("code").ne(code))
            .update(db::values! {
                is_settlement: false,
                updated_at: core_platform::support::instant(),
            })
            .await?;
    }

    let now = core_platform::support::instant();
    if let Some(is_active) = data.is_active {
        db::table("currencies")
            .filter(db::col("code").eq(code))
            .update(db::values! { is_active: is_active, updated_at: now })
            .await?;
    }
    if let Some(is_settlement) = data.is_settlement {
        db::table("currencies")
            .filter(db::col("code").eq(code))
            .update(db::values! { is_settlement: is_settlement, updated_at: now })
            .await?;
    }

    match model::find(code).await? {
        Some(currency) => Ok(currency),
        None => Err(not_found()),
    }
}

/// `ValidationException::withMessages(['code' => [not_found]])` at its `422`.
pub fn not_found() -> laravel::Error {
    let message = localization::get(localization::FALLBACK, "api/currencies.not_found");

    core_platform::support::envelope::error_of(message, 422, None)
}
