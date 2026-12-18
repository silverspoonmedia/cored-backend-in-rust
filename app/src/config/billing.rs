//! The Billing exchange rates, as `config/services.php` states them.
//!
//! `frankfurter.base_url` is the env secret (`FRANKFURTER_BASE_URL`); the timeout and the quote
//! freshness are Settings → Platform (`services.frankfurter.timeout`, `services.frankfurter.cache_ttl`),
//! so they are read through the settings chain when they are not in the section.

use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Billing {
    #[env("FRANKFURTER_BASE_URL", default = "https://api.frankfurter.app")]
    pub frankfurter_base_url: String,

    #[env("FRANKFURTER_TIMEOUT", default = 10)]
    pub frankfurter_timeout: i64,

    #[env("FRANKFURTER_CACHE_TTL", default = 3600)]
    pub frankfurter_cache_ttl: i64,
}

impl Billing {
    /// The knobs `ExchangeRateService` reads.
    pub fn exchange_rates(&self) -> core_billing::currency::exchange_rates::ExchangeRateSettings {
        core_billing::currency::exchange_rates::ExchangeRateSettings {
            base_url: self.frankfurter_base_url.clone(),
            timeout: self.frankfurter_timeout,
            cache_ttl: self.frankfurter_cache_ttl,
        }
    }
}
