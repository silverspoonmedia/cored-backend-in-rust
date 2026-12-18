//! `Currency` and `ExchangeRateSnapshot`: the currency catalog and the frozen FX quote.
//!
//! `currencies.code` is the primary key (a three-letter code, never a uuid), so the port keys
//! on the code the way PHP's `$primaryKey = 'code'` does, and `decimal_places` is what every
//! settlement rounding reads.

use laravel::db::{self, FromRow};
use laravel::time::Timestamp;
use serde_json::Value;

/// The columns PHP's `select *` returns, in table order.
/// One `currencies` row.
#[derive(Debug, Clone, PartialEq)]
pub struct Currency {
    pub code: String,
    pub name: String,
    pub symbol: Option<String>,
    pub decimal_places: i64,
    pub is_active: bool,
    pub is_settlement: bool,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl Currency {
    /// `isActive()`.
    pub fn is_active(&self) -> bool {
        self.is_active
    }
}

#[derive(FromRow)]
struct CurrencyRow {
    code: String,
    name: String,
    symbol: Option<String>,
    decimal_places: i64,
    is_active: bool,
    is_settlement: bool,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

impl From<CurrencyRow> for Currency {
    fn from(row: CurrencyRow) -> Self {
        Self {
            code: row.code,
            name: row.name,
            symbol: row.symbol,
            decimal_places: row.decimal_places,
            is_active: row.is_active,
            is_settlement: row.is_settlement,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// `Currency::query()->orderBy('code')->get()`: the admin list.
pub async fn all() -> laravel::Result<Vec<Currency>> {
    let rows: Vec<CurrencyRow> = db::table("currencies").order_by("code").get().await?;

    Ok(rows.into_iter().map(Currency::from).collect())
}

/// `Currency::query()->find($code)`.
pub async fn find(code: &str) -> laravel::Result<Option<Currency>> {
    let row: Option<CurrencyRow> = db::table("currencies")
        .filter(db::col("code").eq(code))
        .first()
        .await?;

    Ok(row.map(Currency::from))
}

/// `Currency::query()->where('code', …)->where('is_active', true)->exists()`.
pub async fn exists_active(code: &str) -> laravel::Result<bool> {
    db::table("currencies")
        .filter(db::col("code").eq(code) & db::col("is_active").eq(true))
        .exists()
        .await
}

/// `decimalPlacesFor()`: the row's own precision, else the settlement rule (IDR 0, others 2).
pub async fn decimal_places_for(code: &str) -> laravel::Result<usize> {
    let code = code.trim().to_uppercase();

    if let Some(row) = find(&code).await? {
        return Ok(usize::try_from(row.decimal_places.max(0)).unwrap_or(2));
    }

    Ok(if code == "IDR" { 0 } else { 2 })
}

/// `exchange_rate_snapshots.fetched_at` is the freshness instant; the row keeps the provider
/// and the source payload so a purchase can point back at its quote forever.
#[derive(Debug, Clone, PartialEq)]
pub struct ExchangeRateSnapshot {
    pub id: String,
    pub base_currency: String,
    pub quote_currency: String,
    pub rate: f64,
    pub provider: String,
    pub as_of_date: Option<String>,
    pub fetched_at: Option<Timestamp>,
    pub source_payload: Option<Value>,
}

#[derive(FromRow)]
struct SnapshotRow {
    id: String,
    base_currency: String,
    quote_currency: String,
    #[db(rename = "rate")]
    rate: Value,
    provider: String,
    as_of_date: Option<String>,
    fetched_at: Option<Timestamp>,
    source_payload: Option<Value>,
}

impl From<SnapshotRow> for ExchangeRateSnapshot {
    fn from(row: SnapshotRow) -> Self {
        Self {
            id: row.id,
            base_currency: row.base_currency,
            quote_currency: row.quote_currency,
            rate: decimal(&row.rate),
            provider: row.provider,
            as_of_date: row.as_of_date,
            fetched_at: row.fetched_at,
            source_payload: row.source_payload,
        }
    }
}

/// A `decimal:8` column arrives as a string or a number depending on the driver.
pub fn decimal(value: &Value) -> f64 {
    match value {
        Value::String(text) => text.trim().parse().unwrap_or(0.0),
        Value::Number(number) => number.as_f64().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// The bind value a `decimal` column wants: a scale-2 decimal, never a float. SQLite keeps a
/// float in a `NUMERIC` column as `INTEGER` when it is whole, and a `Value` decode then fails.
pub fn decimal_bind(amount: f64) -> laravel::numeric::Decimal {
    format!("{amount:.2}")
        .parse()
        .unwrap_or_default()
}

/// `ExchangeRateSnapshot::query()->where(…)->where('fetched_at', '>=', $since)->latest('fetched_at')->first()`.
pub async fn fresh_snapshot(
    from: &str,
    to: &str,
    provider: &str,
    since: Timestamp,
) -> laravel::Result<Option<ExchangeRateSnapshot>> {
    let row: Option<SnapshotRow> = db::table("exchange_rate_snapshots")
        .filter(
            db::col("base_currency").eq(from)
                & db::col("quote_currency").eq(to)
                & db::col("provider").eq(provider)
                & db::col("fetched_at").ge(core_platform::support::unix_seconds(since)),
        )
        .latest("fetched_at")
        .first()
        .await?;

    Ok(row.map(ExchangeRateSnapshot::from))
}

/// `ExchangeRateSnapshot::query()->create([…])`, returning the stored row.
pub async fn insert_snapshot(snapshot: &ExchangeRateSnapshot) -> laravel::Result<()> {
    db::table("exchange_rate_snapshots")
        .insert(db::values! {
            id: snapshot.id.as_str(),
            base_currency: snapshot.base_currency.as_str(),
            quote_currency: snapshot.quote_currency.as_str(),
            rate: crate::currency::model::decimal_bind(snapshot.rate),
            provider: snapshot.provider.as_str(),
            as_of_date: snapshot.as_of_date.clone(),
            fetched_at: snapshot.fetched_at,
            source_payload: snapshot.source_payload.clone(),
            created_at: laravel::now().timestamp(),
            updated_at: laravel::now().timestamp(),
        })
        .await?;

    Ok(())
}
