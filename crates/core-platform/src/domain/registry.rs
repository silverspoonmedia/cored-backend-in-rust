//! `App\Support\Domain\DomainManager`: the registry read and the name rules.
//!
//! The port keeps the read half — `all()`, `kind()`, `isProduct()`, `isRegistered()`,
//! `isLocked()`, `parentOf()`, `childrenOf()`, `removalStatus()` — because every gate and
//! the admin list ask those questions. PHP's write half (`domain:make`, the source-file
//! edits behind `domain:remove`) is an Artisan command that mutates a PHP checkout; it has
//! no meaning for a Cargo workspace whose crates are the domains, so it is not carried and
//! the removal skill works on crates instead.

use std::collections::BTreeMap;

/// The domains `domain:remove` always refuses. Hardcoded so a config edit cannot unlock
/// them — PHP spells the same list `DomainManager::PLATFORM_CORE`.
pub const PLATFORM_CORE: [&str; 10] = [
    "Identity",
    "Navigation",
    "Notification",
    "ActivityLog",
    "ErrorLog",
    "PaymentGateway",
    "Currency",
    "Service",
    "Inference",
    "Ai",
];

/// `DomainManager::RESERVED`: names that would collide with a kernel folder.
pub const RESERVED: [&str; 11] = [
    "Kernel",
    "Support",
    "Http",
    "Providers",
    "Console",
    "Exceptions",
    "Repositories",
    "Rules",
    "View",
    "Domain",
    "Services",
];

/// `kind` — the taxonomy axis. PHP stores it as a string and never validates it, so the port
/// keeps the same two spellings and treats anything else as `product`, as PHP's `kind()`
/// does for a registered entry whose `kind` is missing or odd.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomainKind {
    Core,
    Product,
}

impl DomainKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Product => "product",
        }
    }

    fn parse(value: &str) -> Self {
        if value == "core" { Self::Core } else { Self::Product }
    }
}

/// One registry entry in the shape `all()` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainEntry {
    pub kind: DomainKind,
    /// `locked` — product only; a core entry is never "locked", it is "never removable".
    pub locked: bool,
    /// `parent` — a subproduct names its product parent; a core entry has none.
    pub parent: Option<String>,
    /// The package a core domain ships in, when it declares one.
    pub package: Option<String>,
    /// Registry keys PHP keeps and the port must not lose on a round trip (`hub`, `path`).
    pub extra: BTreeMap<String, String>,
}

/// The raw `config/domains.php` literal as the host hands it over: the entry's own keys,
/// untyped, exactly as PHP's `(array) config('domains')` reads them.
pub type DomainMeta = BTreeMap<String, String>;

/// `DomainManager`, over a registry map the host supplies.
///
/// The registry is the argument rather than a config read so a gate test can pin a
/// three-entry catalog without building an application; the host calls
/// [`DomainManager::from_config`] once and binds it.
#[derive(Debug, Clone, Default)]
pub struct DomainManager {
    entries: BTreeMap<String, DomainEntry>,
}

impl DomainManager {
    /// Build the registry from a config literal, applying PHP's rules in PHP's order.
    pub fn from_config(raw: &BTreeMap<String, DomainMeta>) -> Self {
        let mut entries = BTreeMap::new();

        for (name, meta) in raw {
            if is_blank(name) {
                continue;
            }

            // A key without `kind` is registry metadata (PHP's `siblings`), not a domain.
            let Some(declared_kind) = meta.get("kind") else {
                continue;
            };

            let kind = Self::resolve_kind(name, declared_kind);
            let parent = Self::resolve_parent(meta, kind);

            entries.insert(
                name.clone(),
                DomainEntry {
                    kind,
                    locked: kind == DomainKind::Product && meta.get("locked").is_some_and(|value| value == "true"),
                    parent,
                    package: meta.get("package").filter(|package| !package.is_empty()).cloned(),
                    extra: meta.clone(),
                },
            );
        }

        Self { entries }
    }

    /// The registry in PHP's declared order.
    pub fn all(&self) -> &BTreeMap<String, DomainEntry> {
        &self.entries
    }

    /// `isRegistered()` after `normalizeName()`.
    pub fn is_registered(&self, name: &str) -> bool {
        self.normalize_name(name)
            .is_ok_and(|name| self.entries.contains_key(&name))
    }

    /// `isPlatformCore()`: the hardcoded list, not the config.
    pub fn is_platform_core(&self, name: &str) -> bool {
        self.normalize_name(name)
            .is_ok_and(|name| PLATFORM_CORE.contains(&name.as_str()))
    }

    /// `kind()`: platform core wins, then the registered entry, then `product`.
    pub fn kind(&self, name: &str) -> DomainKind {
        if self.is_platform_core(name) {
            return DomainKind::Core;
        }

        self.normalize_name(name)
            .ok()
            .and_then(|name| self.entries.get(&name).map(|entry| entry.kind))
            .unwrap_or(DomainKind::Product)
    }

    pub fn is_core(&self, name: &str) -> bool {
        self.kind(name) == DomainKind::Core
    }

    pub fn is_product(&self, name: &str) -> bool {
        self.kind(name) == DomainKind::Product
    }

    /// `isHub()`: a core hub declares the domains whose source of truth it serves.
    pub fn is_hub(&self, name: &str) -> bool {
        self.normalize_name(name)
            .ok()
            .and_then(|name| {
                self.entries
                    .get(&name)
                    .map(|entry| entry.extra.get("hub").is_some_and(|v| v == "true"))
            })
            .unwrap_or(false)
    }

    pub fn hub_names(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(_, entry)| entry.extra.get("hub").is_some_and(|value| value == "true"))
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// `isLocked()`: platform core is never locked — it is refused by list, not by flag.
    pub fn is_locked(&self, name: &str) -> bool {
        if self.is_platform_core(name) {
            return false;
        }

        self.normalize_name(name)
            .ok()
            .and_then(|name| self.entries.get(&name).map(|entry| entry.locked))
            .unwrap_or(false)
    }

    pub fn parent_of(&self, name: &str) -> Option<String> {
        self.normalize_name(name)
            .ok()
            .and_then(|name| self.entries.get(&name).and_then(|entry| entry.parent.clone()))
    }

    /// `childrenOf()` in registry order.
    pub fn children_of(&self, parent: &str) -> Vec<String> {
        let Ok(parent) = self.normalize_name(parent) else {
            return Vec::new();
        };

        self.entries
            .iter()
            .filter(|(_, entry)| entry.parent.as_deref() == Some(parent.as_str()))
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// `removalStatus()`: `never` | `locked` | `removable`.
    pub fn removal_status(&self, name: &str) -> &'static str {
        if self.is_platform_core(name) || self.kind(name) == DomainKind::Core {
            return "never";
        }

        if self.is_locked(name) {
            return "locked";
        }

        "removable"
    }

    /// The product keys in registry order — what the admin domain-access list walks.
    pub fn product_names(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(name, entry)| entry.kind == DomainKind::Product && !PLATFORM_CORE.contains(&name.as_str()))
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// `normalizeName()`: `StudlyCase` stays, kebab/snake becomes Studly, a lower-case word
    /// gets its first letter raised. The message is PHP's, because a console command prints
    /// the same sentence on both sides.
    pub fn normalize_name(&self, name: &str) -> Result<String, String> {
        let name = name.trim();

        if name.is_empty() {
            return Err("Domain name cannot be empty.".to_owned());
        }

        if name.contains('-') || name.contains('_') {
            return Ok(studly(name));
        }

        let bytes = name.as_bytes();
        if bytes[0].is_ascii_uppercase() && bytes.iter().all(|byte| byte.is_ascii_alphanumeric()) {
            return Ok(name.to_owned());
        }

        if name.chars().next().is_some_and(|first| first.is_ascii_lowercase())
            && name
                .chars()
                .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit())
        {
            return Ok(studly(name));
        }

        Err(format!(
            "Invalid domain name [{name}]. Use StudlyCase (e.g. Billing) or kebab-case (e.g. activity-log)."
        ))
    }

    /// `slug()`: the name as kebab-case.
    pub fn slug(&self, name: &str) -> Result<String, String> {
        Ok(kebab(&self.normalize_name(name)?))
    }

    /// `isReserved()`.
    pub fn is_reserved(&self, name: &str) -> bool {
        self.normalize_name(name)
            .is_ok_and(|name| RESERVED.contains(&name.as_str()))
    }

    fn resolve_kind(name: &str, declared: &str) -> DomainKind {
        if PLATFORM_CORE.contains(&name) {
            return DomainKind::Core;
        }

        DomainKind::parse(declared)
    }

    fn resolve_parent(meta: &DomainMeta, kind: DomainKind) -> Option<String> {
        if kind != DomainKind::Product {
            return None;
        }

        let parent = meta.get("parent")?;
        if is_blank(parent) {
            return None;
        }

        Self::default().normalize_name(parent).ok()
    }
}

fn is_blank(value: &str) -> bool {
    value.trim().is_empty()
}

/// `Str::studly()`: `_`/`-`/space break words, every word's first letter raised, the rest
/// kept as typed.
fn studly(value: &str) -> String {
    value
        .split(['_', '-', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut characters = word.chars();
            match characters.next() {
                Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// `Str::kebab()`: Studly → kebab, then lower-case, `_`/space also collapsed.
fn kebab(value: &str) -> String {
    let mut out = String::new();
    let mut previous_lower_or_digit = false;

    for character in value.chars() {
        if character == '_' || character == ' ' {
            out.push('-');
            previous_lower_or_digit = false;
            continue;
        }

        if character.is_uppercase() && previous_lower_or_digit {
            out.push('-');
        }

        out.extend(character.to_lowercase());
        previous_lower_or_digit = character.is_lowercase() || character.is_ascii_digit();
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(pairs: &[(&str, &str)]) -> DomainMeta {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn registry() -> DomainManager {
        let mut raw = BTreeMap::new();
        raw.insert("siblings".to_owned(), meta(&[("spa", "cored-frontend")]));
        raw.insert(
            "Identity".to_owned(),
            meta(&[("kind", "core"), ("package", "silverspoonmedia/platform")]),
        );
        raw.insert("Navigation".to_owned(), meta(&[("kind", "core")]));
        raw.insert("Archivd".to_owned(), meta(&[("kind", "product"), ("locked", "true")]));
        raw.insert(
            "Media".to_owned(),
            meta(&[("kind", "product"), ("locked", "false"), ("parent", "archivd")]),
        );

        DomainManager::from_config(&raw)
    }

    #[test]
    fn a_key_without_a_kind_is_not_a_domain() {
        let domains = registry();

        assert!(!domains.is_registered("siblings"));
        assert_eq!(domains.all().len(), 4);
    }

    #[test]
    fn platform_core_is_pinned_whatever_the_config_says() {
        let mut raw = BTreeMap::new();
        raw.insert("Ai".to_owned(), meta(&[("kind", "product"), ("locked", "false")]));
        let domains = DomainManager::from_config(&raw);

        assert_eq!(domains.kind("Ai"), DomainKind::Core);
        assert_eq!(domains.removal_status("Ai"), "never");
        assert!(!domains.is_locked("Ai"));
    }

    #[test]
    fn core_is_never_locked_and_products_follow_their_flag() {
        let domains = registry();

        assert!(!domains.is_locked("Identity"), "core is refused by list, not by flag");
        assert!(domains.is_locked("Archivd"));
        assert_eq!(domains.removal_status("Archivd"), "locked");
        assert_eq!(domains.removal_status("Media"), "removable");
        assert_eq!(domains.removal_status("Identity"), "never");
    }

    #[test]
    fn a_subproduct_names_its_parent_and_the_parent_lists_it() {
        let domains = registry();

        assert_eq!(domains.parent_of("Media").as_deref(), Some("Archivd"));
        assert_eq!(domains.parent_of("Archivd"), None);
        assert_eq!(domains.children_of("Archivd"), vec!["Media".to_owned()]);
        assert_eq!(domains.parent_of("Identity"), None, "core never carries a parent");
    }

    #[test]
    fn the_product_list_is_registry_order_without_the_kernel() {
        assert_eq!(
            registry().product_names(),
            vec!["Archivd".to_owned(), "Media".to_owned()]
        );
    }

    #[test]
    fn a_name_normalizes_the_way_php_normalizes_it() {
        let domains = DomainManager::default();

        assert_eq!(domains.normalize_name("Billing").as_deref(), Ok("Billing"));
        assert_eq!(domains.normalize_name("activity-log").as_deref(), Ok("ActivityLog"));
        assert_eq!(domains.normalize_name("activity_log").as_deref(), Ok("ActivityLog"));
        assert_eq!(domains.normalize_name("billing").as_deref(), Ok("Billing"));
        assert_eq!(
            domains.normalize_name("Bad Name"),
            Err(
                "Invalid domain name [Bad Name]. Use StudlyCase (e.g. Billing) or kebab-case (e.g. activity-log)."
                    .to_owned()
            )
        );
        assert_eq!(
            domains.normalize_name("  "),
            Err("Domain name cannot be empty.".to_owned())
        );
    }

    #[test]
    fn the_slug_and_the_reserved_list_match_php() {
        let domains = DomainManager::default();

        assert_eq!(domains.slug("ActivityLog").as_deref(), Ok("activity-log"));
        assert!(domains.is_reserved("Support"));
        assert!(domains.is_reserved("services"), "normalized before the check");
        assert!(!domains.is_reserved("Billing"));
    }

    #[test]
    fn a_hub_entry_is_named() {
        let mut raw = BTreeMap::new();
        raw.insert("Identity".to_owned(), meta(&[("kind", "core"), ("hub", "true")]));
        raw.insert("Ai".to_owned(), meta(&[("kind", "core")]));
        let domains = DomainManager::from_config(&raw);

        assert!(domains.is_hub("Identity"));
        assert_eq!(domains.hub_names(), vec!["Identity".to_owned()]);
        assert_eq!(domains.all()["Identity"].package, None);
    }
}
