use laravel::config::Section;

use core_platform::identity::auth::JwtRules;

/// `config/jwt.php`: the knobs `php-open-source-saver/jwt-auth` reads.
///
/// The port keeps the same defaults, so an install that only sets `JWT_SECRET` behaves
/// exactly like the oracle's.
#[derive(Debug, Clone, Section)]
pub struct Jwt {
    #[env("JWT_SECRET", default = "")]
    pub secret: String,

    /// `config('jwt.secret')`: `JWT_SECRET`, falling back to the framework's `APP_KEY`, which
    /// is how the oracle signs when its `.env` leaves `JWT_SECRET` unset.
    #[env("APP_KEY", default = "")]
    pub app_key: String,

    #[env("JWT_TTL", default = 240)]
    pub ttl_minutes: i64,

    #[env("JWT_REMEMBER_TTL", default = 20160)]
    pub remember_ttl_minutes: i64,

    #[env("JWT_REFRESH_TTL", default = 20160)]
    pub refresh_ttl_minutes: i64,

    #[env("JWT_ISSUER", default = "")]
    pub issuer: String,
}

impl Jwt {
    /// The rules the engine signs and verifies with.
    pub fn rules(&self) -> JwtRules {
        let secret = if self.secret.is_empty() {
            // `APP_KEY=base64:…` is the same key `config('jwt.secret')` falls back to.
            self.app_key
                .strip_prefix("base64:")
                .and_then(|encoded| base64::Engine::decode(&base64::engine::general_purpose::STANDARD, encoded).ok())
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_else(|| self.app_key.clone())
        } else {
            self.secret.clone()
        };

        JwtRules {
            secret,
            ttl_minutes: self.ttl_minutes,
            remember_ttl_minutes: self.remember_ttl_minutes,
            refresh_ttl_minutes: self.refresh_ttl_minutes,
            issuer: self.issuer.clone(),
            ..JwtRules::default()
        }
    }
}
