//! `App\Support\Broadcasting\BroadcastConnection`: decides whether the web notification bell
//! uses WebSocket push or HTTP polling.
//!
//! Realtime delivery requires `platform.notifications.delivery` = `realtime` **and** a usable
//! broadcast driver. Polling mode and a misconfigured realtime driver always fall back to HTTP
//! polling, so the bell keeps working without a websocket server — the reason every publisher
//! asks [`is_configured`] before dispatching, and why a failed driver test is a silence rather
//! than an error on the request path.
//!
//! The client options carry no secrets: the browser gets the application `key`, never `secret`
//! or `app_id`. The host is derived from the connection's endpoint because the framework's
//! Reverb connection stores one URL, where PHP keeps `host`/`port`/`scheme` as separate
//! `options` entries; both spell the same three answers.

use serde_json::{Value, json};

use crate::broadcasting::BroadcastAuthEndpoint;
use laravel::config::broadcasting::{Broadcasting, ConnectionConfig};

/// The Echo/Pusher options a browser may hold. `authEndpoint` is always the versioned API
/// route [`BroadcastAuthEndpoint`] names, never the framework's CSRF-guarded web twin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientSocketOptions {
    pub key: String,
    /// `null` for a self-hosted Reverb socket; PHP carries the Pusher cluster here.
    pub cluster: Option<String>,
    /// `null` for a Pusher-hosted socket: Echo would treat any host as `wsHost`.
    pub host: Option<String>,
    pub port: u16,
    pub scheme: String,
    pub auth_endpoint: String,
}

impl ClientSocketOptions {
    /// PHP's array order: `key`, `cluster`, `host`, `port`, `scheme`, `authEndpoint`.
    pub fn to_json(&self) -> Value {
        json!({
            "key": self.key,
            "cluster": self.cluster,
            "host": self.host,
            "port": self.port,
            "scheme": self.scheme,
            "authEndpoint": self.auth_endpoint,
        })
    }
}

/// `isConfigured()`: the default connection has the credentials it needs.
///
/// PHP answers false for an empty name or `null`/`log`, and then requires a `pusher`/`reverb`
/// driver with a filled key, secret and app ID. The port's driver list is the framework's:
/// `reverb` is the only credentialed driver, and `log`/`discard` deliver nothing.
pub fn is_configured(broadcasting: &Broadcasting) -> bool {
    let connection = broadcasting.default.as_str();
    if connection.is_empty() || matches!(connection, "null" | "log" | "discard") {
        return false;
    }

    match broadcasting.connections.get(connection) {
        Some(ConnectionConfig::Reverb(settings)) => {
            !settings.key.trim().is_empty() && !settings.secret.trim().is_empty() && !settings.app_id.trim().is_empty()
        }
        _ => false,
    }
}

/// `usesRealtimeNotifications()`: realtime websocket delivery for the navbar bell, which is
/// the stored setting *and* a configured driver.
pub fn uses_realtime_notifications(broadcasting: &Broadcasting, delivery: Option<&str>) -> bool {
    delivery == Some("realtime") && is_configured(broadcasting)
}

/// `clientConfig()`: the bell's options, which need realtime delivery mode.
pub fn client_config(
    broadcasting: &Broadcasting,
    delivery: Option<&str>,
    base_url: &str,
) -> Option<ClientSocketOptions> {
    uses_realtime_notifications(broadcasting, delivery)
        .then(|| socket_client_config(broadcasting, base_url))
        .flatten()
}

/// `socketClientConfig()`: options whenever a driver is configured, independent of the bell's
/// delivery mode, so another domain can use websockets while the bell stays on polling.
pub fn socket_client_config(broadcasting: &Broadcasting, base_url: &str) -> Option<ClientSocketOptions> {
    if !is_configured(broadcasting) {
        return None;
    }

    let Some(ConnectionConfig::Reverb(settings)) = broadcasting.connections.get(broadcasting.default.as_str()) else {
        return None;
    };

    let (scheme, host, port) = split_endpoint(&settings.endpoint);
    let host = client_socket_host(&host);

    Some(ClientSocketOptions {
        key: settings.key.clone(),
        cluster: None,
        host,
        port,
        scheme,
        auth_endpoint: BroadcastAuthEndpoint::url(base_url),
    })
}

/// `clientSocketHost()`: the browser's socket host, or `null` for a Pusher-hosted socket.
///
/// PHP's default Pusher REST host (`api-{cluster}.pusher.com`) must never become `wsHost`, so
/// Echo would never reach Pusher's real WebSocket endpoint — the silent "always polling"
/// failure the original comment records. Self-hosted Reverb keeps the host.
pub fn client_socket_host(host: &str) -> Option<String> {
    if host.is_empty() {
        return None;
    }

    if is_pusher_api_host(host) {
        return None;
    }

    Some(host.to_owned())
}

/// `/^api-[a-z0-9-]+\.pusher\.com/i`, case-insensitive, without a regex dependency.
fn is_pusher_api_host(host: &str) -> bool {
    let Some(rest) = host.get(..4) else {
        return false;
    };
    if !rest.eq_ignore_ascii_case("api-") {
        return false;
    }

    let Some((middle, suffix)) = host[4..].rsplit_once('.') else {
        return false;
    };
    if !suffix.eq_ignore_ascii_case("com") {
        return false;
    }
    let Some(middle) = strip_suffix_ignore_case(middle, "pusher") else {
        return false;
    };
    let middle = middle.strip_suffix('.').unwrap_or(middle);

    !middle.is_empty() && middle.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// PHP's regex is `/i`, so every literal in it compares case-insensitively.
fn strip_suffix_ignore_case<'a>(value: &'a str, suffix: &str) -> Option<&'a str> {
    let head = value.get(..value.len().checked_sub(suffix.len())?)?;

    value
        .get(head.len()..)
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
        .then_some(head)
}

/// The three answers a connection endpoint spells: `scheme`, `host`, `port`. A URL without an
/// explicit port takes the scheme's default. IPv6 hosts keep their brackets for the URL but
/// lose them in the socket name, as Echo writes it.
fn split_endpoint(endpoint: &str) -> (String, String, u16) {
    let (scheme, remainder) = endpoint.split_once("://").unwrap_or(("https", endpoint));
    let authority = remainder.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or_default();

    if let Some(host) = authority.strip_prefix('[')
        && let Some((host, tail)) = host.split_once(']')
    {
        let port = tail
            .strip_prefix(':')
            .and_then(|port| port.parse().ok())
            .unwrap_or(default_port(scheme));

        return (scheme.to_owned(), host.to_owned(), port);
    }

    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => {
            (host, port.parse().unwrap_or_else(|_| default_port(scheme)))
        }
        _ => (authority, default_port(scheme)),
    };

    (scheme.to_owned(), host.to_owned(), port)
}

fn default_port(scheme: &str) -> u16 {
    if scheme.eq_ignore_ascii_case("https") { 443 } else { 80 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use laravel::config::broadcasting::Reverb;

    fn configured() -> Broadcasting {
        let mut broadcasting = Broadcasting::default();
        broadcasting.add_connection("reverb", Reverb::new("app-1", "key-1", "secret-1"));
        broadcasting.default = "reverb".into();

        broadcasting
    }

    #[test]
    fn a_discarding_connection_is_never_configured() {
        assert!(
            !is_configured(&Broadcasting::default()),
            "the default connection is `discard`"
        );

        let log = Broadcasting {
            default: "log".into(),
            ..Broadcasting::default()
        };
        assert!(!is_configured(&log), "the log driver prints instead of delivering");
    }

    #[test]
    fn a_reverb_connection_needs_all_three_credentials() {
        let mut broadcasting = configured();
        if let Some(ConnectionConfig::Reverb(settings)) = broadcasting.connections.get_mut("reverb") {
            settings.secret = " ".into();
        }
        assert!(!is_configured(&broadcasting), "a whitespace secret is not a credential");

        assert!(is_configured(&configured()));
    }

    #[test]
    fn the_bell_needs_realtime_mode_and_a_driver() {
        let broadcasting = configured();

        assert!(uses_realtime_notifications(&broadcasting, Some("realtime")));
        assert!(!uses_realtime_notifications(&broadcasting, Some("polling")));
        assert!(!uses_realtime_notifications(&broadcasting, None));
        assert!(
            !uses_realtime_notifications(&Broadcasting::default(), Some("realtime")),
            "realtime mode without a driver falls back to polling"
        );
    }

    #[test]
    fn the_client_options_carry_the_key_and_never_the_secret() {
        let options = socket_client_config(&configured(), "https://app.example.com").expect("configured");
        let encoded = options.to_json().to_string();

        assert!(!encoded.contains("secret-1"), "{encoded}");
        assert!(!encoded.contains("app-1"), "{encoded}");
        assert_eq!(options.key, "key-1");
        assert_eq!(
            options.auth_endpoint, "https://app.example.com/api/v1/broadcasting/auth",
            "always the versioned route, never the web twin"
        );
    }

    #[test]
    fn php_key_order_is_kept() {
        let options = socket_client_config(&configured(), "https://app.example.com").expect("configured");

        assert_eq!(
            options.to_json(),
            json!({
                "key": "key-1",
                "cluster": null,
                "host": "localhost",
                "port": 8080,
                "scheme": "http",
                "authEndpoint": "https://app.example.com/api/v1/broadcasting/auth",
            })
        );
    }

    #[test]
    fn the_bell_answers_nothing_on_polling() {
        assert!(client_config(&configured(), Some("polling"), "https://app.example.com").is_none());
        assert!(client_config(&configured(), Some("realtime"), "https://app.example.com").is_some());
    }

    #[test]
    fn a_pusher_api_host_is_dropped_but_a_self_hosted_one_is_kept() {
        assert_eq!(client_socket_host("api-mt1.pusher.com"), None);
        assert_eq!(
            client_socket_host("API-EU.PUSHER.COM"),
            None,
            "PHP's regex is case-insensitive"
        );
        assert_eq!(client_socket_host("ws.example.com"), Some("ws.example.com".to_owned()));
        assert_eq!(client_socket_host(""), None);
        assert_eq!(
            client_socket_host("api-.pusher.com"),
            Some("api-.pusher.com".to_owned()),
            "PHP's `[a-z0-9-]+` needs a cluster, so this is not the default host"
        );
        assert_eq!(
            client_socket_host("api-my-cluster.internal"),
            Some("api-my-cluster.internal".to_owned())
        );
    }

    #[test]
    fn an_endpoint_splits_into_scheme_host_and_port() {
        assert_eq!(
            split_endpoint("http://localhost:8080"),
            ("http".into(), "localhost".into(), 8080)
        );
        assert_eq!(
            split_endpoint("https://ws.example.com"),
            ("https".into(), "ws.example.com".into(), 443)
        );
        assert_eq!(
            split_endpoint("https://[::1]:8443"),
            ("https".into(), "::1".into(), 8443)
        );
        assert_eq!(
            split_endpoint("wss://user:pass@host:9000"),
            ("wss".into(), "host".into(), 9000)
        );
    }
}
