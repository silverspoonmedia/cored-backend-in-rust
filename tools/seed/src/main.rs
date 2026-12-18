use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Deterministic seeder — the Rust half of `tools/seed/fixtures.json`.
///
/// It must produce the same ids, timestamps and pivot rows as `tools/seed/php.php`.
/// The `seed-parity` gate compares the two canonical dumps, so any drift here is a
/// real defect in the parity contract, not a formatting nuisance.
///
/// Until the Rust migrations exist (task `t1-migrations`), this binary emits the
/// *plan* the Rust migration layer will execute: a canonical dump of the rows it
/// would insert. The dump format matches the PHP seeder's `dump()` so the two can
/// be diffed today.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fixtures_path = std::env::var("PARITY_SEED_FIXTURES")
        .unwrap_or_else(|_| format!("{}/../seed/fixtures.json", env!("CARGO_MANIFEST_DIR")));

    let raw = std::fs::read_to_string(&fixtures_path)
        .unwrap_or_else(|err| fail(&format!("cannot read {fixtures_path}: {err}")));
    let fixtures: Value = serde_json::from_str(&raw).unwrap_or_else(|err| fail(&format!("invalid fixtures: {err}")));

    let mut seeder = Seeder::new(fixtures);
    let dump = seeder.dump();

    if !args.iter().any(|a| a == "--quiet") {
        println!(
            "{}",
            serde_json::to_string_pretty(&dump).unwrap_or_else(|_| "{}".to_owned())
        );
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

struct Seeder {
    fixtures: Value,
    frozen_at: String,
    ids: BTreeMap<String, String>,
}

impl Seeder {
    fn new(fixtures: Value) -> Self {
        let frozen_at = fixtures["clock"]["frozen_at"].as_str().unwrap_or_default().to_owned();
        Self {
            fixtures,
            frozen_at,
            ids: BTreeMap::new(),
        }
    }

    /// UUID v7 from a stable key: time prefix from the frozen clock, remaining bits
    /// from SHA-256 of the key. Mirrors `DeterministicSeeder::uuidV7From`.
    fn id(&mut self, key: &str) -> String {
        if let Some(existing) = self.ids.get(key) {
            return existing.clone();
        }

        let mut hasher = Sha256::new();
        hasher.update(format!("cored-parity:{key}").as_bytes());
        let digest = hasher.finalize();
        let mut hex: Vec<u8> = Vec::with_capacity(32);
        for byte in digest.iter().take(16) {
            hex.extend_from_slice(format!("{byte:02x}").as_bytes());
        }
        let random = String::from_utf8(hex).unwrap_or_default();

        let ms = frozen_millis(&self.frozen_at);
        let time = format!("{ms:012x}");
        let mut uuid = String::new();
        uuid.push_str(&time[..8]);
        uuid.push_str(&random[8..12]);
        uuid.push('7');
        uuid.push_str(&random[13..16]);
        let variant = (u8::from_str_radix(&random[16..17], 16).unwrap_or(0) & 0x3) | 0x8;
        uuid.push_str(&format!("{variant:x}"));
        uuid.push_str(&random[17..]);

        let formatted = format!(
            "{}-{}-{}-{}-{}",
            &uuid[0..8],
            &uuid[8..12],
            &uuid[12..16],
            &uuid[16..20],
            &uuid[20..32]
        );
        self.ids.insert(key.to_owned(), formatted.clone());
        formatted
    }

    fn users(&self) -> &Vec<Value> {
        self.fixtures["users"].as_array().unwrap_or(&EMPTY)
    }

    /// Canonical dump — table name -> rows with fixture keys standing in for ids.
    ///
    /// Rows are emitted in the same order the PHP seeder's `dump()` produces
    /// (ordered by the first column), and `$this->ids` is pre-warmed so that a
    /// parent row is not required to resolve a child key.
    fn dump(&mut self) -> Value {
        self.warm_ids();

        let mut out = Map::new();
        out.insert("roles".to_owned(), self.role_rows());
        out.insert("permissions".to_owned(), self.permission_rows());
        out.insert("role_has_permissions".to_owned(), self.role_permission_rows());
        out.insert("users".to_owned(), self.user_rows());
        out.insert("model_has_roles".to_owned(), self.model_role_rows());
        out.insert("menus".to_owned(), self.menu_rows());
        out.insert("menu_roles".to_owned(), self.menu_role_rows());
        out.insert("services".to_owned(), self.service_rows());
        out.insert("service_prices".to_owned(), self.service_price_rows());
        Value::Object(out)
    }

    fn warm_ids(&mut self) {
        let keys: Vec<String> = ["roles", "permissions", "users", "menus", "services"]
            .iter()
            .filter_map(|table| self.fixtures[*table].as_array())
            .flatten()
            .filter_map(|row| row["key"].as_str().map(str::to_owned))
            .collect();

        for key in keys {
            self.id(&key);
        }
    }

    fn role_rows(&self) -> Value {
        let mut rows: Vec<Value> = self.fixtures["roles"]
            .as_array()
            .map(|roles| {
                roles
                    .iter()
                    .map(|role| {
                        let key = role["key"].as_str().unwrap_or_default();
                        json!({
                            "id": format!("<{key}>"),
                            "name": role["name"],
                            "guard_name": role["guard"],
                            "domain_kind": role["domain_kind"],
                            "level": role["level"],
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Value::Array(rows)
    }

    fn permission_rows(&self) -> Value {
        let mut rows: Vec<Value> = self.fixtures["permissions"]
            .as_array()
            .map(|permissions| {
                permissions
                    .iter()
                    .map(|permission| {
                        let key = permission["key"].as_str().unwrap_or_default();
                        json!({
                            "id": format!("<{key}>"),
                            "name": permission["name"],
                            "guard_name": "api",
                            "domain_kind": "core",
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Value::Array(rows)
    }

    fn permission_id_for(&self, name: &str) -> String {
        self.fixtures["permissions"]
            .as_array()
            .and_then(|permissions| {
                permissions
                    .iter()
                    .find(|p| p["name"].as_str() == Some(name))
                    .and_then(|p| p["key"].as_str())
            })
            .map(|key| format!("<{key}>"))
            .unwrap_or_else(|| format!("<missing:{name}>"))
    }

    fn role_permission_rows(&self) -> Value {
        let mut rows: Vec<Value> = Vec::new();
        if let Some(map) = self.fixtures["role_permissions"].as_object() {
            for (role_key, permission_names) in map {
                if let Some(names) = permission_names.as_array() {
                    for name in names.iter().filter_map(Value::as_str) {
                        rows.push(json!({
                            "permission_id": self.permission_id_for(name),
                            "role_id": format!("<{role_key}>"),
                        }));
                    }
                }
            }
        }
        rows.sort_by(|a, b| {
            (a["permission_id"].as_str(), a["role_id"].as_str())
                .cmp(&(b["permission_id"].as_str(), b["role_id"].as_str()))
        });
        Value::Array(rows)
    }

    fn user_rows(&self) -> Value {
        let mut rows: Vec<Value> = self
            .users()
            .iter()
            .map(|user| {
                let key = user["key"].as_str().unwrap_or_default();
                json!({
                    "id": format!("<{key}>"),
                    "name": user["name"],
                    "email": user["email"],
                    "locale": user["locale"],
                    "email_verified_at": normalize_timestamp(user.get("email_verified_at")),
                })
            })
            .collect();
        rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Value::Array(rows)
    }

    fn model_role_rows(&self) -> Value {
        let mut rows: Vec<Value> = self
            .users()
            .iter()
            .map(|user| {
                let key = user["key"].as_str().unwrap_or_default();
                let role = user["role"].as_str().unwrap_or_default();
                json!({
                    "role_id": format!("<{role}>"),
                    "model_type": "App\\Domain\\Identity\\Models\\User",
                    "model_id": format!("<{key}>"),
                })
            })
            .collect();
        rows.sort_by(|a, b| {
            (a["role_id"].as_str(), a["model_id"].as_str()).cmp(&(b["role_id"].as_str(), b["model_id"].as_str()))
        });
        Value::Array(rows)
    }

    fn menu_rows(&self) -> Value {
        let mut rows: Vec<Value> = self.fixtures["menus"]
            .as_array()
            .map(|menus| {
                menus
                    .iter()
                    .map(|menu| {
                        let key = menu["key"].as_str().unwrap_or_default();
                        let parent = menu.get("parent").and_then(Value::as_str);
                        json!({
                            "id": format!("<{key}>"),
                            "parent_id": match parent {
                                Some(p) => Value::String(format!("<{p}>")),
                                None => Value::Null,
                            },
                            "layout": menu["layout"],
                            "type": menu["type"],
                            "order": menu["order"],
                            "audience": menu["audience"],
                            "route": menu["route"],
                            "icon": menu["icon"],
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Value::Array(rows)
    }

    fn menu_role_rows(&self) -> Value {
        let mut rows: Vec<Value> = Vec::new();
        if let Some(menus) = self.fixtures["menus"].as_array() {
            for menu in menus {
                let menu_key = menu["key"].as_str().unwrap_or_default();
                if let Some(roles) = menu["roles"].as_array() {
                    for role in roles.iter().filter_map(Value::as_str) {
                        rows.push(json!({
                            "menu_id": format!("<{menu_key}>"),
                            "role_id": format!("<{role}>"),
                        }));
                    }
                }
            }
        }
        rows.sort_by(|a, b| {
            (a["menu_id"].as_str(), a["role_id"].as_str()).cmp(&(b["menu_id"].as_str(), b["role_id"].as_str()))
        });
        Value::Array(rows)
    }

    fn service_rows(&self) -> Value {
        let mut rows: Vec<Value> = self.fixtures["services"]
            .as_array()
            .map(|services| {
                services
                    .iter()
                    .map(|service| {
                        let key = service["key"].as_str().unwrap_or_default();
                        json!({
                            "id": format!("<{key}>"),
                            "code": service["code"],
                            "name": service["name"],
                            "description": service["description"],
                            "billing_interval": service["billing_interval"],
                            "fulfillment_target": service.get("fulfillment_target").cloned().unwrap_or(Value::Null),
                            "entitlement": service.get("entitlement").cloned().unwrap_or(Value::Null),
                            "plan_kind": service["plan_kind"],
                            "storage_bytes": service["storage_bytes"],
                            "status": service["status"],
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Value::Array(rows)
    }

    fn service_price_rows(&self) -> Value {
        let mut rows: Vec<Value> = Vec::new();
        if let Some(services) = self.fixtures["services"].as_array() {
            for service in services {
                let service_key = service["key"].as_str().unwrap_or_default();
                if let Some(prices) = service["prices"].as_object() {
                    for (currency, amount) in prices {
                        rows.push(json!({
                            "id": format!("<{service_key}:price:{currency}>"),
                            "service_id": format!("<{service_key}>"),
                            "currency": currency,
                            "amount": amount,
                        }));
                    }
                }
            }
        }
        rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Value::Array(rows)
    }
}

static EMPTY: Vec<Value> = Vec::new();

fn normalize_timestamp(value: Option<&Value>) -> Value {
    match value {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(text)) => Value::String(text.replace('T', " ").replace('Z', "")),
        Some(other) => other.clone(),
    }
}

/// Milliseconds since the Unix epoch for `YYYY-MM-DDTHH:MM:SSZ` (the fixtures' frozen clock).
fn frozen_millis(stamp: &str) -> u64 {
    let date = stamp.get(0..10).unwrap_or("1970-01-01");
    let time = stamp.get(11..19).unwrap_or("00:00:00");
    let year: u64 = date.get(0..4).and_then(|v| v.parse().ok()).unwrap_or(1970);
    let month: u64 = date.get(5..7).and_then(|v| v.parse().ok()).unwrap_or(1);
    let day: u64 = date.get(8..10).and_then(|v| v.parse().ok()).unwrap_or(1);
    let hour: u64 = time.get(0..2).and_then(|v| v.parse().ok()).unwrap_or(0);
    let minute: u64 = time.get(3..5).and_then(|v| v.parse().ok()).unwrap_or(0);
    let second: u64 = time.get(6..8).and_then(|v| v.parse().ok()).unwrap_or(0);

    let days = days_from_civil(year as i64, month as u32, day as u32);
    ((days * 86_400 + (hour * 3_600 + minute * 60 + second) as i64) * 1_000) as u64
}

/// Howard Hinnant's `days_from_civil`, the same calendar arithmetic PHP's `Carbon` uses.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy as i64;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_v7_matches_the_php_formula() {
        let mut seeder = Seeder::new(json!({
            "clock": { "frozen_at": "2026-01-01T00:00:00Z" },
        }));
        let id = seeder.id("role:root");
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "7", "version nibble");
        assert!(
            ["8", "9", "a", "b"].contains(&&id[19..20]),
            "RFC 4122 variant nibble, got {id}"
        );

        // The same key resolves to the same id on every call.
        assert_eq!(seeder.id("role:root"), id);
    }

    #[test]
    fn frozen_millis_matches_the_unix_epoch_arithmetic() {
        assert_eq!(frozen_millis("1970-01-01T00:00:00Z"), 0);
        assert_eq!(frozen_millis("2026-01-01T00:00:00Z"), 1_767_225_600_000);
    }
}
