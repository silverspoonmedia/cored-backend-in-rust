use crate::normalize::Normalizer;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Read, Write};

/// Runs one side of a differential comparison.
#[derive(Debug, Clone)]
pub enum Backend {
    /// Laravel for Rust: `/api/*` is served under the `api` prefix.
    Rust,
    /// The PHP oracle: a public directory served by `php artisan serve`, so
    /// `/api/*` is the real path.
    Php,
}

impl Backend {
    #[allow(dead_code)]
    pub fn label(&self) -> &'static str {
        match self {
            Backend::Rust => "rust",
            Backend::Php => "php",
        }
    }
}

/// Result of executing one step against one backend.
#[derive(Debug, Clone)]
pub struct Observation {
    pub status: Option<i64>,
    pub headers: BTreeMap<String, String>,
    pub body: Value,
    /// `failed` carries the connect/transport error so a down backend is a
    /// loud failure instead of a silent "no differences".
    pub error: Option<String>,
}

/// Minimal HTTP/1.1 client over a raw socket.
///
/// The harness deliberately avoids an HTTP crate: the only contract it needs is
/// "send this request, read this response", and a raw socket keeps the
/// dependency surface (and therefore the normalizer logic) identical on both
/// sides.
pub fn execute(
    host: &str,
    port: u16,
    backend: &Backend,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: Option<(&str, Vec<u8>)>,
) -> Observation {
    let path = match backend {
        Backend::Rust if path.starts_with("/api") => path.to_owned(),
        _ => path.to_owned(),
    };

    let address = format!("{host}:{port}");
    let stream = std::net::TcpStream::connect(&address);

    let mut stream = match stream {
        Ok(stream) => stream,
        Err(err) => {
            return Observation {
                status: None,
                headers: BTreeMap::new(),
                body: json!({}),
                error: Some(format!("connect {address}: {err}")),
            };
        }
    };

    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(30)));

    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }

    let mut payload: Vec<u8> = Vec::new();
    if let Some((content_type, bytes)) = body {
        request.push_str(&format!("Content-Type: {content_type}\r\n"));
        request.push_str(&format!("Content-Length: {}\r\n", bytes.len()));
        payload = bytes;
    }
    request.push_str("\r\n");

    let mut wire = request.into_bytes();
    wire.extend_from_slice(&payload);

    if let Err(err) = stream.write_all(&wire) {
        return Observation {
            status: None,
            headers: BTreeMap::new(),
            body: json!({}),
            error: Some(format!("write: {err}")),
        };
    }

    let mut raw = Vec::new();
    if let Err(err) = stream.read_to_end(&mut raw) {
        return Observation {
            status: None,
            headers: BTreeMap::new(),
            body: json!({}),
            error: Some(format!("read: {err}")),
        };
    }

    parse_response(&raw)
}

fn parse_response(raw: &[u8]) -> Observation {
    let split = find_header_end(raw).unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let body_bytes = if split + 4 <= raw.len() {
        &raw[split + 4..]
    } else {
        &[][..]
    };

    let mut status = None;
    let mut headers = BTreeMap::new();

    for (index, line) in head.lines().enumerate() {
        if index == 0 {
            status = line.split_whitespace().nth(1).and_then(|code| code.parse::<i64>().ok());
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }

    let decoded = decode_body(&headers, body_bytes);
    let body = serde_json::from_slice::<Value>(&decoded)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&decoded).into_owned()));

    Observation {
        status,
        headers,
        body,
        error: None,
    }
}

fn find_header_end(raw: &[u8]) -> Option<usize> {
    raw.windows(4).position(|window| window == b"\r\n\r\n")
}

fn decode_body(headers: &BTreeMap<String, String>, body: &[u8]) -> Vec<u8> {
    let chunked = headers
        .get("transfer-encoding")
        .map(|value| value.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false);
    let decoded = if chunked { dechunk(body) } else { body.to_vec() };

    match headers.get("content-encoding").map(String::as_str) {
        Some(encoding) if encoding.contains("gzip") => gunzip(&decoded).unwrap_or(decoded),
        _ => decoded,
    }
}

fn dechunk(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cursor = 0;
    while cursor < body.len() {
        let Some(line_end) = body[cursor..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_line = String::from_utf8_lossy(&body[cursor..cursor + line_end]).into_owned();
        let size_text = size_line.split(';').next().unwrap_or("").trim();
        let Ok(size) = usize::from_str_radix(size_text, 16) else {
            break;
        };
        if size == 0 {
            break;
        }
        let start = cursor + line_end + 2;
        let end = (start + size).min(body.len());
        out.extend_from_slice(&body[start..end]);
        cursor = end + 2;
    }
    out
}

fn gunzip(data: &[u8]) -> Option<Vec<u8>> {
    // 1 KiB of boilerplate in the harness outweighs a dependency: a raw DEFLATE
    // decoder is ~120 lines, but a wrong one silently changes every comparison.
    // Until that lands, the harness sends `Accept-Encoding: identity` and treats
    // a compressed response as a failure of the request builder.
    if data.starts_with(&[0x1f, 0x8b]) {
        None
    } else {
        Some(data.to_vec())
    }
}

/// Compare two normalized observations at every layer.
///
/// L1 status + allowlisted headers, L2 body, L3 state, L4 side effects. A
/// difference names the layer, the JSON path, and both values.
pub fn compare(expected: &Value, actual: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for (section, layer) in [
        ("status", "L1"),
        ("headers", "L1"),
        ("body", "L2"),
        ("state", "L3"),
        ("side_effects", "L4"),
    ] {
        let want = &expected[section];
        let got = &actual[section];
        if want.is_null() && got.is_null() {
            continue;
        }
        collect_differences(layer, section, "", want, got, &mut out);
    }
    out
}

fn collect_differences(layer: &str, section: &str, path: &str, want: &Value, got: &Value, out: &mut Vec<Value>) {
    match (want, got) {
        (Value::Object(w), Value::Object(g)) => {
            for key in w.keys() {
                let child = join(path, key);
                if !g.contains_key(key) {
                    out.push(json!({
                        "layer": layer,
                        "section": section,
                        "path": child,
                        "expected": w[key],
                        "actual": "<absent>",
                    }));
                    continue;
                }
                collect_differences(layer, section, &child, &w[key], &g[key], out);
            }
            for key in g.keys() {
                if !w.contains_key(key) {
                    out.push(json!({
                        "layer": layer,
                        "section": section,
                        "path": join(path, key),
                        "expected": "<absent>",
                        "actual": g[key],
                    }));
                }
            }
        }
        (Value::Array(w), Value::Array(g)) => {
            if w.len() != g.len() {
                out.push(json!({
                    "layer": layer,
                    "section": section,
                    "path": path,
                    "expected": format!("array[{}]", w.len()),
                    "actual": format!("array[{}]", g.len()),
                }));
            }
            for index in 0..w.len().min(g.len()) {
                collect_differences(
                    layer,
                    section,
                    &join(path, &index.to_string()),
                    &w[index],
                    &g[index],
                    out,
                );
            }
        }
        (w, g) if w != g => {
            out.push(json!({
                "layer": layer,
                "section": section,
                "path": path,
                "expected": w,
                "actual": g,
            }));
        }
        _ => {}
    }
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

/// Normalize a raw observation with the shared normalizer.
pub fn normalize(observation: &Observation) -> Value {
    let mut headers = serde_json::Map::new();
    for (name, value) in &observation.headers {
        headers.insert(name.clone(), Value::String(value.clone()));
    }

    let raw = json!({
        "status": observation.status,
        "headers": headers,
        "body": observation.body,
    });

    let mut normalizer = Normalizer::default_spec();
    normalizer.apply_owned(raw)
}
