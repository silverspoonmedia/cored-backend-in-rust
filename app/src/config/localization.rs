use laravel::config::Section;

/// Locale selection for every translated surface.
///
/// PHP reads the same knobs from `config/localization.php`: the list the install ships
/// and the locale a request without a usable preference falls back to.
#[derive(Debug, Clone, Section)]
pub struct Localization {
    /// The SPA's explicit pick, resolved by `SetLocale` before the fallback chain runs.
    #[env("SPA_LOCALE_HEADER", default = "X-SPA-Locale")]
    pub header: String,

    /// The language the SPA opens in when the reader has not chosen one.
    #[env("APP_FALLBACK_LOCALE", default = "en")]
    pub fallback: String,
}

impl Localization {
    /// Resolve a request's locale with the SPA's header and nothing else.
    pub fn negotiate(&self, request: &laravel::http::Request) -> String {
        core_platform::localization::negotiate(request.header(self.header.as_str()))
    }
}
