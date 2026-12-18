use serde_json::Value;

/// One differential scenario: the same request is sent to the PHP oracle and the
/// Rust backend, and every layer below is compared.
///
/// The case list is the contract. A route in `tools/parity/baseline/php-routes.json`
/// without at least one case fails the coverage gate (`schema`-free, see `coverage.rs`).
/// Bearer credentials are injected by a setup step; until the auth slice of the
/// harness lands, `auth` is recorded but not yet consumed by `send`.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Case {
    pub name: String,
    /// `guest`, a fixture key (`user:admin`, …), or `bearer:<fixture key>`.
    pub auth: String,
    pub surface: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub method: String,
    pub path: String,
    /// Path template the coverage gate attributes this step to (e.g. `api/v1/users/{user}`).
    /// Read by `coverage`; the runner addresses routes by `path`.
    #[allow(dead_code)]
    pub route: Option<String>,
    pub headers: Vec<(String, String)>,
    /// Header names the step must NOT send, removed from the runner defaults
    /// (e.g. dropping `X-SPA-Origin` to exercise the perimeter).
    pub without: Vec<String>,
    pub json: Option<Value>,
    pub form: Option<Vec<(String, String)>>,
    pub query: Vec<(String, String)>,
    pub expect_status: Option<i64>,
}

impl Case {
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let name = value["name"]
            .as_str()
            .ok_or_else(|| "case is missing `name`".to_owned())?
            .to_owned();

        let auth = value["auth"].as_str().unwrap_or("guest").to_owned();
        let surface = value["surface"].as_str().unwrap_or("api").to_owned();

        let mut steps = Vec::new();
        if let Some(list) = value["steps"].as_array() {
            for step in list {
                steps.push(Step::from_value(step)?);
            }
        }

        if let Some(request) = value.get("request") {
            let mut step = Step::from_value(request)?;
            step.expect_status = value["expect"]["status"].as_i64();
            steps.push(step);
        }

        if steps.is_empty() {
            return Err(format!("case `{name}` has no steps and no request"));
        }

        Ok(Self {
            name,
            auth,
            surface,
            steps,
        })
    }
}

impl Step {
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let method = value["method"].as_str().unwrap_or("GET").to_ascii_uppercase();
        let path = value["path"]
            .as_str()
            .ok_or_else(|| "step is missing `path`".to_owned())?
            .to_owned();

        let headers = pairs(value.get("headers"));

        let form = value.get("form").and_then(Value::as_object).map(|map| {
            map.iter()
                .map(|(key, value)| (key.clone(), scalar_text(value)))
                .collect()
        });

        Ok(Self {
            method,
            path,
            route: value["route"].as_str().map(str::to_owned),
            headers,
            without: value.get("without").map(pairs_any).unwrap_or_default(),
            json: value.get("json").cloned().filter(|v| !v.is_null()),
            form,
            query: pairs(value.get("query")),
            expect_status: value["expect_status"].as_i64(),
        })
    }
}

fn pairs(value: Option<&Value>) -> Vec<(String, String)> {
    value
        .and_then(Value::as_object)
        .map(|map| map.iter().map(|(k, v)| (k.clone(), scalar_text(v))).collect())
        .unwrap_or_default()
}

/// `without:` accepts a list (`[X-SPA-Origin]`) or a map with any value.
fn pairs_any(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        Value::Object(map) => map.keys().cloned().collect(),
        Value::String(single) => vec![single.clone()],
        _ => Vec::new(),
    }
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
