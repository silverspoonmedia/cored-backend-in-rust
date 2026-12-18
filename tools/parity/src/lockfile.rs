//! The route lock: the oracle's versioned surface and the Rust tests that must cover it.
//!
//! F1a cannot run a differential case for a domain that has not been ported yet. The
//! honest answer is not a smaller contract but a recorded one: every route PHP registers
//! is either covered by a test today (`ported`) or named here as a port still owed
//! (`pending`), and the gate fails the moment a route is neither. The file shrinks as the
//! domains land, and the Go/No-Go checklist reads it as the outstanding work list.
//!
//! A `pending` entry also names the test that retires it, so the next session does not
//! have to re-read this plan to know what "done" looks like for that route.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// One PHP route, reduced to the three facts the gate needs.
#[derive(Debug, Clone, Deserialize)]
pub struct PhpRoute {
    pub method: String,
    pub uri: String,
    /// The oracle's route name and controller, kept for the audit report only.
    #[serde(default)]
    #[allow(dead_code)]
    pub name: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub action: String,
}

/// The lock file: the ported routes and the ports still owed.
#[derive(Debug, Default, Deserialize)]
pub struct Lock {
    /// Exceptions to the method×route rule, keyed `METHOD /uri`, each with its reason.
    #[serde(default)]
    pub exempt: BTreeMap<String, String>,
    #[serde(default)]
    pub ported: Vec<Ported>,
    #[serde(default)]
    pub pending: Vec<Pending>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Ported {
    pub routes: Vec<String>,
    pub test: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pending {
    pub area: String,
    /// `METHOD /uri`, or `* /uri` for every method PHP registers on that URI.
    pub routes: Vec<String>,
    pub reason: String,
}

impl Lock {
    pub fn parse(source: &str) -> Result<Self, String> {
        serde_yaml::from_str(source).map_err(|err| err.to_string())
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let source = std::fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
        Self::parse(&source)
    }

    /// Every lock line expanded to `METHOD /uri` keys, keyed by line, with why it is there.
    ///
    /// Wildcard lines (`* /uri`) become one key per verb the oracle registers on that URI,
    /// which is why expansion needs the dump.
    pub fn expanded(&self, routes: &[PhpRoute]) -> BTreeMap<String, String> {
        let mut oracle_verbs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for route in routes {
            for key in keys(route) {
                if let Some((method, uri)) = key.split_once(' ') {
                    oracle_verbs
                        .entry(uri.to_owned())
                        .or_default()
                        .insert(method.to_owned());
                }
            }
        }

        let mut covered = BTreeMap::new();
        for ported in &self.ported {
            for line in &ported.routes {
                for key in Self::verbs(line, &oracle_verbs) {
                    covered.insert(key, format!("ported: {}", ported.test));
                }
            }
        }
        for pending in &self.pending {
            for line in &pending.routes {
                for key in Self::verbs(line, &oracle_verbs) {
                    covered.insert(key, format!("pending:{} ({})", pending.area, pending.reason));
                }
            }
        }

        covered
    }

    fn verbs(line: &str, oracle_verbs: &BTreeMap<String, BTreeSet<String>>) -> Vec<String> {
        let (keys, _) = expand(line);
        let mut out = Vec::new();
        for key in keys {
            if let Some(uri) = key.strip_prefix("* ") {
                for method in oracle_verbs.get(uri).into_iter().flatten() {
                    out.push(format!("{method} {uri}"));
                }
            } else {
                out.push(key);
            }
        }
        out
    }
}

/// A PHP row expands to one `METHOD /uri` key per verb; `GET|HEAD` becomes `GET` alone.
pub fn keys(route: &PhpRoute) -> Vec<String> {
    route
        .method
        .split('|')
        .map(str::trim)
        .filter(|method| !method.is_empty() && *method != "HEAD")
        .map(|method| format!("{method} /{}", route.uri.trim_start_matches('/')))
        .collect()
}

/// Expand the lock's `method /uri` lines against the oracle.
///
/// A lock line may name one verb (`PUT`), several (`PUT|PATCH`, copied from the dump), or
/// every verb the oracle registers (`*`). A line that names a note keeps it after the verbs —
/// `POST /api/v1/x: the signature is the gate` — so the lock reads like a review sheet.
///
/// Returns `(keys, note)`.
pub fn expand(spec: &str) -> (Vec<String>, Option<String>) {
    let spec = spec.trim();
    let (methods, rest) = match spec.split_once(' ') {
        Some((methods, rest)) => (methods, rest),
        None => (spec, ""),
    };
    let (uri, note) = match rest.split_once(':') {
        Some((uri, note)) if uri.trim_end().starts_with('/') => (uri.trim_end(), Some(note.trim().to_owned())),
        _ => (rest.trim(), None),
    };
    let uri = format!("/{}", uri.trim_start_matches('/'));

    let keys = methods
        .split('|')
        .map(str::trim)
        .filter(|method| !method.is_empty() && *method != "HEAD")
        .map(|method| format!("{} {uri}", method.to_uppercase()))
        .collect();

    (keys, note)
}

/// Parse the oracle dump: one JSON object per line, from `php-routes.php`.
pub fn parse_dump(source: &str) -> Result<Vec<PhpRoute>, String> {
    source
        .lines()
        .filter(|line| !line.trim().is_empty())
        .enumerate()
        .map(|(index, line)| serde_json::from_str::<PhpRoute>(line).map_err(|err| format!("line {}: {err}", index + 1)))
        .collect()
}

/// The report: routes nobody accounts for, and lock lines the oracle no longer serves.
///
/// Returns `(uncovered, stale)` — both empty is a green gate. An exemption covers a key
/// outright; a `pending`/`ported` line that names a route the oracle dropped is reported
/// rather than ignored, because a vanished route usually means a renamed one.
pub fn audit(routes: &[PhpRoute], lock: &Lock) -> (Vec<String>, Vec<String>) {
    let mut known: BTreeSet<String> = lock.expanded(routes).into_keys().collect();
    for line in lock.exempt.keys() {
        known.extend(Lock::verbs(line, &oracle_verbs(routes)));
    }

    let seen: BTreeSet<String> = routes.iter().flat_map(keys).collect();

    let uncovered: Vec<String> = seen.iter().filter(|key| !known.contains(*key)).cloned().collect();
    // An exemption covers a surface the lock deliberately leaves to the framework, so it
    // is never stale: the dump is allowed to stop serving it without the lock moving.
    let exempted: BTreeSet<String> = lock
        .exempt
        .keys()
        .flat_map(|line| Lock::verbs(line, &oracle_verbs(routes)))
        .collect();
    let stale: Vec<String> = known
        .difference(&seen)
        .filter(|key| !exempted.contains(*key))
        .cloned()
        .collect();

    (uncovered, stale)
}

fn oracle_verbs(routes: &[PhpRoute]) -> BTreeMap<String, BTreeSet<String>> {
    let mut verbs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for key in routes.iter().flat_map(keys) {
        if let Some((method, uri)) = key.split_once(' ') {
            verbs.entry(uri.to_owned()).or_default().insert(method.to_owned());
        }
    }
    verbs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(method: &str, uri: &str) -> PhpRoute {
        PhpRoute {
            method: method.to_owned(),
            uri: uri.to_owned(),
            name: String::new(),
            action: String::new(),
        }
    }

    const LOCK: &str = r"
exempt:
  POST /api/v1/payments/providers/midtrans/webhook: the signature is the gate
ported:
  - test: currencies_require_a_token
    routes:
      - GET /api/v1/currencies
pending:
  - area: identity
    reason: JWT guard lands with F1g/F1h
    routes:
      - '* /api/v1/auth/login'
      - PUT|PATCH /api/v1/auth/password
";

    #[test]
    fn every_route_is_accounted_for_or_reported() {
        let lock = Lock::parse(LOCK).expect("lock parses");
        let routes = vec![
            route("GET|HEAD", "api/v1/currencies"),
            route("POST", "api/v1/auth/login"),
            route("PUT", "api/v1/auth/login"),
            route("PUT|PATCH", "api/v1/auth/password"),
            route("POST", "api/v1/payments/providers/midtrans/webhook"),
            route("DELETE", "api/v1/invoices/{invoice}"),
        ];

        let (uncovered, stale) = audit(&routes, &lock);

        // The wildcard covers both verbs PHP answers on login; the invoice delete is owed
        // by nobody.
        assert_eq!(uncovered, vec!["DELETE /api/v1/invoices/{invoice}".to_owned()]);
        assert!(stale.is_empty(), "{stale:?}");
    }

    #[test]
    fn a_vanished_route_is_stale_not_silent() {
        let lock = Lock::parse(LOCK).expect("lock parses");
        // The oracle no longer serves the password write: its lock line names verbs the
        // dump does not have, so both verbs are stale rather than silently covered.
        let routes = vec![
            route("GET", "api/v1/currencies"),
            route("POST", "api/v1/auth/login"),
            route("PUT", "api/v1/auth/login"),
            route("POST", "api/v1/payments/providers/midtrans/webhook"),
        ];

        let (uncovered, stale) = audit(&routes, &lock);

        assert!(uncovered.is_empty(), "{uncovered:?}");
        assert!(stale.contains(&"PUT /api/v1/auth/password".to_owned()), "{stale:?}");
        assert!(stale.contains(&"PATCH /api/v1/auth/password".to_owned()), "{stale:?}");
    }

    #[test]
    fn a_note_after_the_uri_stays_out_of_the_key() {
        let (keys, note) = expand("POST /api/v1/payments/providers/midtrans/webhook: the signature is the gate");
        assert_eq!(
            keys,
            vec!["POST /api/v1/payments/providers/midtrans/webhook".to_owned()]
        );
        assert_eq!(note.as_deref(), Some("the signature is the gate"));

        let (keys, note) = expand("PUT|PATCH /api/v1/auth/password");
        assert_eq!(
            keys,
            vec![
                "PUT /api/v1/auth/password".to_owned(),
                "PATCH /api/v1/auth/password".to_owned()
            ]
        );
        assert_eq!(note, None);
    }
}
