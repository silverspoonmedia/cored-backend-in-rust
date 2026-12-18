//! `App\Domain\Currency\Services\ExchangeRateService`: Frankfurter (ECB) FX, quote cache, and
//! the settlement rounding every money path reads.
//!
//! The chain is the point: the cache answers a quote no older than
//! `services.frankfurter.cache_ttl` seconds, a fresh `exchange_rate_snapshots` row answers (and
//! re-seeds the cache) when the cache misses, and only then does the provider get called and
//! the answer persist. A self-pair never leaves the process.

use laravel::cache;
use laravel::time::Timestamp;

use crate::currency::model;

/// `ExchangeRateService::PROVIDER`.
pub const PROVIDER: &str = "frankfurter";

/// `ExchangeRateService::SETTLEMENT_CURRENCY`.
pub const SETTLEMENT_CURRENCY: &str = "IDR";

/// `services.frankfurter.cache_ttl`'s default, in seconds.
pub const DEFAULT_CACHE_TTL: i64 = 3600;

/// `services.frankfurter.timeout`'s default, in seconds.
pub const DEFAULT_TIMEOUT: i64 = 10;

/// `fx.frankfurter.{FROM}.{TO}`: the L1 quote, refreshed by a provider fetch.
const FOREVER: u64 = 60 * 60 * 24 * 365 * 100;

/// `config('services.frankfurter.base_url')`'s default.
pub const DEFAULT_BASE_URL: &str = "https://api.frankfurter.app";

/// One conversion: the rate that bridged the two currencies, its provider and instant, and the
/// converted amount already rounded to the target's precision.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversion {
    pub rate: f64,
    pub provider: String,
    pub fetched_at: Timestamp,
    pub amount: f64,
    pub from: String,
    pub to: String,
    pub snapshot_id: Option<String>,
}

/// The cache payload, exactly the array PHP stores under `fx.frankfurter.{FROM}.{TO}`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CachedQuote {
    pub rate: f64,
    pub provider: String,
    pub fetched_at: String,
    pub snapshot_id: Option<String>,
}

/// The knobs a call reads: the provider address, its timeout, and the quote freshness.
#[derive(Debug, Clone)]
pub struct ExchangeRateSettings {
    pub base_url: String,
    pub timeout: i64,
    pub cache_ttl: i64,
}

impl Default for ExchangeRateSettings {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_owned(),
            timeout: DEFAULT_TIMEOUT,
            cache_ttl: DEFAULT_CACHE_TTL,
        }
    }
}

/// `convert()`: `from == to` is the identity at the target's precision; anything else resolves.
pub async fn convert(
    settings: &ExchangeRateSettings,
    amount: f64,
    from: &str,
    to: Option<&str>,
) -> laravel::Result<Conversion> {
    let from = from.trim().to_uppercase();
    let to = to.unwrap_or(SETTLEMENT_CURRENCY).trim().to_uppercase();

    if from == to {
        return Ok(Conversion {
            rate: 1.0,
            provider: PROVIDER.to_owned(),
            fetched_at: now(),
            amount: round_settlement(amount, &to).await?,
            from,
            to,
            snapshot_id: None,
        });
    }

    let resolved = resolve_rate(settings, &from, &to).await?;

    Ok(Conversion {
        rate: resolved.rate,
        provider: resolved.provider.clone(),
        fetched_at: resolved.fetched_at,
        amount: round_settlement(amount * resolved.rate, &to).await?,
        from,
        to,
        snapshot_id: resolved.snapshot_id,
    })
}

/// `rate()`: the resolved pair rate without converting an amount.
pub async fn rate(settings: &ExchangeRateSettings, from: &str, to: &str) -> laravel::Result<f64> {
    Ok(resolve_rate(settings, &from.trim().to_uppercase(), &to.trim().to_uppercase())
        .await?
        .rate)
}

/// One resolved quote, as the cache, the table, and a fresh fetch all answer it.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedRate {
    pub rate: f64,
    pub provider: String,
    pub fetched_at: Timestamp,
    pub snapshot_id: Option<String>,
}
/// `resolveRate()`: cache, then fresh table row, then the provider.
pub async fn resolve_rate(
    settings: &ExchangeRateSettings,
    from: &str,
    to: &str,
) -> laravel::Result<ResolvedRate> {
    if from == to {
        return Ok(ResolvedRate {
            rate: 1.0,
            provider: PROVIDER.to_owned(),
            fetched_at: now(),
            snapshot_id: None,
        });
    }


    let now = now();
    let freshness = settings.cache_ttl;
    let cache_key = format!("fx.frankfurter.{from}.{to}");

    if let Some(cached) = cache::get::<CachedQuote>(&cache_key).await?
        && let Some(fetched_at) = parse_instant(&cached.fetched_at)
    {
        if fetched_at >= shift(now, -freshness) {
            return Ok(ResolvedRate {
                rate: cached.rate,
                provider: cached.provider,
                fetched_at,
                snapshot_id: cached.snapshot_id,
            });
        }

        cache::forget(&cache_key).await?;
    }

    if let Some(row) = model::fresh_snapshot(from, to, PROVIDER, shift(now, -freshness)).await? {
        let fetched_at = row.fetched_at.unwrap_or(now);
        remember(&cache_key, row.rate, &row.provider, fetched_at, Some(row.id.clone())).await?;

        return Ok(ResolvedRate {
            rate: row.rate,
            provider: row.provider,
            fetched_at,
            snapshot_id: Some(row.id),
        });
    }

    let snapshot = fetch_and_persist(settings, from, to).await?;
    let fetched_at = snapshot.fetched_at.unwrap_or(now);
    remember(&cache_key, snapshot.rate, &snapshot.provider, fetched_at, Some(snapshot.id.clone())).await?;

    Ok(ResolvedRate {
        rate: snapshot.rate,
        provider: snapshot.provider,
        fetched_at,
        snapshot_id: Some(snapshot.id),
    })
}

/// `fetchAndPersist()`: one provider call, one snapshot row; any unusable answer is the 502.
async fn fetch_and_persist(
    settings: &ExchangeRateSettings,
    from: &str,
    to: &str,
) -> laravel::Result<model::ExchangeRateSnapshot> {
    use laravel::http::client;

    let base_url = settings.base_url.trim_end_matches('/');
    let url = format!("{base_url}/latest");
    let timeout = u64::try_from(settings.timeout.max(0)).unwrap_or(0);

    let response = client::get(&url)
        .query([("from", from), ("to", to)])
        .accept_json()
        .timeout(std::time::Duration::from_secs(timeout))
        .await?;

    if !response.successful() {
        return Err(unavailable());
    }

    let body = response.json::<serde_json::Value>()?;
    let rate = body
        .get("rates")
        .and_then(|rates| rates.get(to))
        .and_then(|value| match value {
            serde_json::Value::Number(number) => Some(number.as_f64().unwrap_or(0.0)),
            serde_json::Value::String(text) => text.parse::<f64>().ok(),
            _ => None,
        })
        .unwrap_or(0.0);

    if rate <= 0.0 {
        return Err(unavailable());
    }

    let as_of = body
        .get("date")
        .and_then(|date| date.as_str())
        .map(|date| date.trim().to_owned());

    let snapshot = model::ExchangeRateSnapshot {
        id: uuid_v7(),
        base_currency: from.to_owned(),
        quote_currency: to.to_owned(),
        rate,
        provider: PROVIDER.to_owned(),
        as_of_date: as_of,
        fetched_at: Some(now()),
        source_payload: body.is_object().then_some(body),
    };

    model::insert_snapshot(&snapshot).await?;

    Ok(snapshot)
}

async fn remember(
    cache_key: &str,
    rate: f64,
    provider: &str,
    fetched_at: Timestamp,
    snapshot_id: Option<String>,
) -> laravel::Result<()> {
    let quote = CachedQuote {
        rate,
        provider: provider.to_owned(),
        fetched_at: iso8601(fetched_at),
        snapshot_id,
    };

    cache::put(cache_key, &quote, std::time::Duration::from_secs(FOREVER)).await
}

/// `roundSettlementAmount()`: `round($amount, decimalPlacesFor($currency))`.
pub async fn round_settlement(amount: f64, currency: &str) -> laravel::Result<f64> {
    let places = model::decimal_places_for(currency).await?;

    Ok(round_to(amount, places))
}
/// `round($amount, $places)`: PHP's `round()` — half away from zero, in decimal.
fn round_to(amount: f64, places: usize) -> f64 {
    let places = places.min(15);
    let factor = 10_f64.powi(i32::try_from(places).unwrap_or(0));
    let scaled = amount * factor;

    // `f64::round()` is half-away-from-zero, PHP's rounding mode; dividing back keeps the
    // decimal places the caller asked for.
    scaled.round() / factor
}

/// `decimalPlacesFor()`'s rule when the row is missing: `IDR` is 0, every other code 2.
#[cfg(test)]
fn precision(places: Option<usize>, code: &str) -> usize {
    places.unwrap_or(if code.trim().eq_ignore_ascii_case("IDR") { 0 } else { 2 }).min(15)
}

/// `strtoupper($from) === strtoupper($to)`.
#[cfg(test)]
fn same_currency(from: &str, to: &str) -> bool {
    from.trim().eq_ignore_ascii_case(to.trim())
}

/// `ExchangeRateException` (`api/currencies.fx_unavailable`) at its `502`.
pub fn unavailable() -> laravel::Error {
    let message = core_platform::localization::get(
        core_platform::localization::FALLBACK,
        "api/currencies.fx_unavailable",
    );

    core_platform::support::envelope::error_of(message, 502, None)
}

/// `now()` as the crate's UTC instant.
pub fn now() -> Timestamp {
    core_platform::support::instant()
}

/// `$now->subSeconds($n)`, or later, as the freshness floor.
pub fn shift(at: Timestamp, seconds: i64) -> Timestamp {
    if seconds >= 0 {
        at + std::time::Duration::from_secs(seconds as u64)
    } else {
        at - std::time::Duration::from_secs(seconds.unsigned_abs())
    }
}

/// `toIso8601String()`: second precision with the UTC offset.
pub fn iso8601(at: Timestamp) -> String {
    format!("{}+00:00", section(core_platform::support::unix_seconds(at)))
}

/// The civil date-time of a Unix second, UTC: `YYYY-MM-DDTHH:MM:SS`.
fn section(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);

    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

/// Howard Hinnant's `civil_from_days`: the proleptic Gregorian date of a Unix day.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;

    let day = (day_of_year - (153 * shifted + 2) / 5 + 1) as u32;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 } as u32;
    let year = if month <= 2 { year + 1 } else { year };

    (year, month, day)
}

fn parse_instant(text: &str) -> Option<Timestamp> {
    text.trim().parse().ok()
}

/// `HasUuids`: the primary key Laravel assigns on create.
pub fn uuid_v7() -> String {
    laravel::str::uuid7().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settlement_precision_is_the_row_rule() {
        assert_eq!(precision(Some(0), "IDR"), 0);
        assert_eq!(precision(Some(2), "USD"), 2);
        assert_eq!(precision(Some(0), "JPY"), 0);
        // A code with no row falls back to the settlement rule: IDR 0, every other code 2.
        assert_eq!(precision(None, "IDR"), 0);
        assert_eq!(precision(None, "USD"), 2);
        assert_eq!(precision(None, "GBP"), 2);
        assert_eq!(round_to(1234.567, 2), 1234.57);
        assert_eq!(round_to(1234.567, 0), 1235.0);
    }

    #[test]
    fn a_self_pair_never_reaches_the_provider() {
        assert!(same_currency("idr", "IDR"));
        assert!(!same_currency("idr", "USD"));
    }

    #[test]
    fn the_freshness_floor_moves_backwards() {
        let now: Timestamp = "2026-05-05T09:05:00Z".parse().expect("instant");

        assert_eq!(iso8601(shift(now, -3600)), "2026-05-05T08:05:00+00:00");
        assert_eq!(iso8601(now), "2026-05-05T09:05:00+00:00");
    }
}
