//! `OAuthReturnUrl`: the one path a browser may come back to after an OAuth round trip.
//!
//! A `return_path` arrives from the SPA and is *not* a redirect target — it is appended to the
//! configured SPA origin, and the joined URL is then re-parsed and checked: http(s) only, no
//! userinfo, a host that is one of `APP_URL`/`SPA_URL`, and a path under `/apps/` without `..`
//! or a backslash. A relative or protocol-relative string never survives the join, which is
//! the whole point of composing it rather than trusting it.

use super::error::OAuthFailure;

/// `OAuthReturnUrl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthReturnUrl {
    /// `services.spa.url`, trimmed of its trailing slash.
    pub spa_url: String,
    /// `APP_URL` and `services.spa.url`, each trimmed, in that order.
    pub allowed_origins: Vec<String>,
}

impl OAuthReturnUrl {
    /// `fromSpaPath($path)`.
    ///
    /// # Errors
    ///
    /// [`OAuthFailure`]: `503` when no SPA origin is configured, `422` when the path or the
    /// joined URL is not allowed.
    pub fn from_spa_path(&self, path: &str) -> Result<String, OAuthFailure> {
        let normalized = self.normalize_path(path)?;

        if self.spa_url.is_empty() {
            return Err(OAuthFailure::new(
                crate::localization::get(crate::localization::FALLBACK, "api/identity.oauth.spa_url_missing"),
                503,
            ));
        }

        self.sanitize(&format!("{}{normalized}", self.spa_url))
            .ok_or_else(|| OAuthFailure::new(invalid_path(), 422))
    }

    /// `sanitize($url)`: the canonical `scheme://host[:port]path[?query]`, or `None`.
    pub fn sanitize(&self, url: &str) -> Option<String> {
        if url.is_empty() {
            return None;
        }

        let parts = UrlParts::parse(url)?;
        if !matches!(parts.scheme.as_str(), "http" | "https") {
            return None;
        }
        if parts.userinfo {
            return None;
        }
        if parts.host.is_empty() {
            return None;
        }

        let path = if parts.path.is_empty() {
            "/"
        } else {
            parts.path.as_str()
        };
        if !path.starts_with("/apps/") || path.contains("..") || path.contains('\\') {
            return None;
        }

        let port = parts.port.unwrap_or_else(|| default_port(&parts.scheme));
        if !self.origin_allowed(&parts.scheme, &parts.host, port) {
            return None;
        }

        let origin = format!("{}://{}{}", parts.scheme, parts.host, port_suffix(&parts.scheme, port));
        let query = match parts.query.as_deref() {
            Some(query) if !query.is_empty() => format!("?{query}"),
            _ => String::new(),
        };

        Some(format!("{origin}{path}{query}"))
    }

    /// `withDiscordStatus($url, $status)`: `?discord=<status>` appended to the existing query.
    pub fn with_discord_status(&self, url: &str, status: &str) -> String {
        let Some(parts) = UrlParts::parse(url) else {
            return url.to_owned();
        };

        let mut pairs: Vec<(String, String)> = parts.query.as_deref().map(parse_query).unwrap_or_default();
        pairs.retain(|(key, _)| key != "discord");
        pairs.push(("discord".to_owned(), status.to_owned()));

        let port = parts.port.unwrap_or_else(|| default_port(&parts.scheme));
        let origin = format!("{}://{}{}", parts.scheme, parts.host, port_suffix(&parts.scheme, port));

        format!("{origin}{}?{}", parts.path, encode_query(&pairs))
    }

    /// `normalizePath($path)`: an `/apps/` path with no scheme, backslash, `..` or `//`.
    fn normalize_path(&self, path: &str) -> Result<String, OAuthFailure> {
        let path = path.trim();

        if path.is_empty()
            || !path.starts_with("/apps/")
            || path.contains("://")
            || path.contains('\\')
            || path.contains("..")
        {
            return Err(OAuthFailure::new(invalid_path(), 422));
        }

        let (pathname, query) = match path.find('?') {
            Some(cut) => (&path[..cut], &path[cut..]),
            None => (path, ""),
        };

        if pathname.contains("//") {
            return Err(OAuthFailure::new(invalid_path(), 422));
        }

        Ok(format!("{pathname}{query}"))
    }

    fn origin_allowed(&self, scheme: &str, host: &str, port: u16) -> bool {
        self.allowed_origins.iter().any(|origin| {
            let Some(parts) = UrlParts::parse(origin) else {
                return false;
            };
            let allowed_port = parts.port.unwrap_or_else(|| default_port(&parts.scheme));

            parts.scheme == scheme && parts.host == host && allowed_port == port
        })
    }
}

/// `parse_url()` as far as this check needs it: the scheme and host are lowercased, and a
/// userinfo part is only reported, never returned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct UrlParts {
    scheme: String,
    host: String,
    port: Option<u16>,
    path: String,
    query: Option<String>,
    userinfo: bool,
}

impl UrlParts {
    fn parse(url: &str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let scheme = scheme.to_lowercase();
        if scheme.is_empty() {
            return None;
        }

        let (authority, tail) = match rest.find(['/', '?', '#']) {
            Some(cut) => (&rest[..cut], &rest[cut..]),
            None => (rest, ""),
        };

        let userinfo = authority.contains('@');
        let host_and_port = authority.rsplit('@').next().unwrap_or_default();

        let (host, port) = match host_and_port.rsplit_once(':') {
            Some((host, port)) if !host_and_port.starts_with('[') => (host, port.parse::<u16>().ok()),
            _ => (host_and_port, None),
        };

        let (path, query) = match tail.find('?') {
            Some(cut) => (
                &tail[..cut],
                Some(tail[cut + 1..].split('#').next().unwrap_or_default().to_owned()),
            ),
            None => (tail.split('#').next().unwrap_or_default(), None),
        };

        Some(Self {
            scheme,
            host: host.to_lowercase(),
            port,
            path: path.to_owned(),
            query,
            userinfo,
        })
    }
}

/// `http_build_query`'s `application/x-www-form-urlencoded`: space is `+`, unreserved bytes stay.
fn encode_query(pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{}={}", encode_form(key), encode_form(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn encode_form(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }

    out
}

/// `parse_str()` for the query of a return URL: `+` is a space, `%XX` decoded, last key wins.
fn parse_query(query: &str) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::new();

    for part in query.split('&') {
        if part.is_empty() {
            continue;
        }
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let key = decode_form(key);
        let value = decode_form(value);

        match pairs.iter_mut().find(|(name, _)| *name == key) {
            Some(entry) => entry.1 = value,
            None => pairs.push((key, value)),
        }
    }

    pairs
}

fn decode_form(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    None => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

fn invalid_path() -> String {
    crate::localization::get(crate::localization::FALLBACK, "api/identity.oauth.return_path_invalid")
}

fn default_port(scheme: &str) -> u16 {
    if scheme == "http" { 80 } else { 443 }
}

fn port_suffix(scheme: &str, port: u16) -> String {
    if port == default_port(scheme) {
        String::new()
    } else {
        format!(":{port}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> OAuthReturnUrl {
        OAuthReturnUrl {
            spa_url: "https://app.example.com".to_owned(),
            allowed_origins: vec![
                "https://api.example.com".to_owned(),
                "https://app.example.com".to_owned(),
            ],
        }
    }

    #[test]
    fn a_spa_path_is_joined_to_the_spa_origin() {
        assert_eq!(
            rules().from_spa_path("/apps/profile?tab=connections").expect("allowed"),
            "https://app.example.com/apps/profile?tab=connections"
        );
    }

    #[test]
    fn a_path_that_leaves_the_apps_tree_is_refused() {
        assert_eq!(rules().from_spa_path("/admin").map_err(|error| error.status), Err(422));
        assert_eq!(
            rules().from_spa_path("/apps/../admin").map_err(|error| error.status),
            Err(422)
        );
        assert_eq!(
            rules()
                .from_spa_path("https://evil.test/apps/x")
                .map_err(|error| error.status),
            Err(422)
        );
        assert_eq!(
            rules().from_spa_path("/apps//double").map_err(|error| error.status),
            Err(422)
        );
    }

    #[test]
    fn a_missing_spa_origin_is_a_service_failure() {
        let mut rules = rules();
        rules.spa_url = String::new();

        assert_eq!(rules.from_spa_path("/apps/x").map_err(|error| error.status), Err(503));
    }

    #[test]
    fn sanitize_keeps_only_an_allowed_origin() {
        let rules = rules();

        assert_eq!(
            rules.sanitize("https://evil.test/apps/x"),
            None,
            "another host is not the SPA"
        );
        assert_eq!(
            rules.sanitize("https://app.example.com/apps/x?y=1"),
            Some("https://app.example.com/apps/x?y=1".to_owned())
        );
        assert_eq!(rules.sanitize("https://user@app.example.com/apps/x"), None);
    }

    #[test]
    fn the_discord_status_replaces_an_earlier_one() {
        let status = rules().with_discord_status("https://app.example.com/apps/profile?tab=a&discord=old", "connected");

        assert_eq!(status, "https://app.example.com/apps/profile?tab=a&discord=connected");
    }
}
