//! `App\Domain\Navigation\Enums\MenuAudience` and `Models\Menu`.
//!
//! A menu row is a node in one layout's tree: `h` a section header (root only), `p` a group
//! under a header, `c` a leaf under a group. `name`/`description` are JSON translation maps so
//! one row renders in every locale, and `order` is the sibling slot — the unique index on
//! (`layout`, `parent_id`, `type`, `order`) is why a reorder parks every row at `NULL` first.
//!
//! The row type stays plain data: [`MenuStore`] is the only code that names the table, which is
//! what lets the tree builder be tested against rows without a database.

use serde_json::{Map, Value};

/// `MenuAudience`: who may see a node.
///
/// One axis replaces the old `is_authenticate` / `is_guest_only` boolean pair:
/// `all` guests and users, `auth` users without a role restriction, `role` users holding one of
/// the attached roles, `guest` guests only. `role` is the only case carrying pivots, so the
/// stored value can never lie about the effective visibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum MenuAudience {
    All,
    #[default]
    Auth,
    Role,
    Guest,
}

impl MenuAudience {
    /// `MenuAudience::all()`: the case list in declaration order.
    pub const fn all() -> [Self; 4] {
        [Self::All, Self::Auth, Self::Role, Self::Guest]
    }

    /// `$audience->value`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Auth => "auth",
            Self::Role => "role",
            Self::Guest => "guest",
        }
    }

    /// `MenuAudience::tryFrom()`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "all" => Some(Self::All),
            "auth" => Some(Self::Auth),
            "role" => Some(Self::Role),
            "guest" => Some(Self::Guest),
            _ => None,
        }
    }

    /// `allowsGuests()`: guests pass the audience check.
    pub const fn allows_guests(self) -> bool {
        matches!(self, Self::All | Self::Guest)
    }

    /// `requiresUser()`: a signed-in user is required (roles cannot apply to guests).
    pub const fn requires_user(self) -> bool {
        matches!(self, Self::Auth | Self::Role)
    }

    /// `usesRoles()`: role pivots are meaningful — and mandatory — for this audience.
    pub const fn uses_roles(self) -> bool {
        matches!(self, Self::Role)
    }

    /// `isGuestOnly()`: only guests see the node.
    pub const fn is_guest_only(self) -> bool {
        matches!(self, Self::Guest)
    }
}

impl std::fmt::Display for MenuAudience {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One `menus` row, with the relationships the admin resources present.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuRow {
    pub id: String,
    pub parent_id: Option<String>,
    pub layout: String,
    pub icon: Option<String>,
    pub route: Option<String>,
    pub hash: Option<String>,
    /// `{locale: text}`, resolved per request locale by [`MenuRow::name_for`].
    pub name: Value,
    pub description: Value,
    /// `h` header, `p` parent, `c` child.
    pub kind: String,
    /// `NULL` while parked (soft-deleted or mid-reorder).
    pub order: Option<i64>,
    pub audience: MenuAudience,
    pub deleted_at: Option<laravel::time::Timestamp>,
    pub created_at: Option<laravel::time::Timestamp>,
    pub updated_at: Option<laravel::time::Timestamp>,
    pub roles: Vec<MenuRole>,
    pub included_users: Vec<String>,
    pub excluded_users: Vec<String>,
    /// `withCount('children')`; `None` when the query did not count.
    pub children_count: Option<i64>,
}

/// One attached role, as the cached snapshot and the resources read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuRole {
    pub id: String,
    pub name: String,
    /// PHP ranks the tree-filtered pivots by `guard_name === 'api'`; the store keeps it.
    pub guard_name: String,
}

impl MenuRow {
    /// `toNavigationArray()`: the shape a stored snapshot keeps.
    pub fn to_navigation_array(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "name": self.name,
            "icon": self.icon,
            "route": self.route,
            "hash": self.hash,
            "type": self.kind,
            "order": self.order,
            "children": [],
        })
    }

    /// `$menu->name` as the request sees it: `getTranslation($locale)`, falling back to the
    /// repository default locale, then to the first translated entry.
    pub fn name_for(&self, locale: &str, fallback_locale: &str) -> String {
        translation(&self.name, locale, fallback_locale)
    }

    /// `getTranslations('name')`: the JSON map, or `{}` when the column is empty.
    pub fn name_translations(&self) -> Value {
        translations(&self.name)
    }

    /// `getTranslations('description')`.
    pub fn description_translations(&self) -> Value {
        translations(&self.description)
    }

    /// `roles->pluck('name')`, in attachment order.
    pub fn role_names(&self) -> Vec<String> {
        self.roles.iter().map(|role| role.name.clone()).collect()
    }

    /// `roles->where('guard_name', 'api')->pluck('name')`, which is what the snapshot caches.
    pub fn api_role_names(&self) -> Vec<String> {
        self.roles
            .iter()
            .filter(|role| role.guard_name == "api")
            .map(|role| role.name.clone())
            .collect()
    }

    pub fn is_trashed(&self) -> bool {
        self.deleted_at.is_some()
    }
}

/// `getTranslations($field)`: each translated value as a string, missing keys dropped.
pub fn translations(value: &Value) -> Value {
    let mut map = Map::new();
    if let Value::Object(entries) = value {
        for (locale, text) in entries {
            if let Value::String(text) = text {
                map.insert(locale.clone(), Value::String(text.clone()));
            }
        }
    }

    Value::Object(map)
}

/// `getTranslation($field, $locale)` with PHP's order: the locale, then the fallback locale,
/// then the first entry in the map.
pub fn translation(value: &Value, locale: &str, fallback_locale: &str) -> String {
    let Value::Object(entries) = value else {
        return String::new();
    };

    for candidate in [locale, fallback_locale] {
        if let Some(Value::String(text)) = entries.get(candidate) {
            return text.clone();
        }
    }

    entries
        .values()
        .find_map(|entry| entry.as_str().map(str::to_owned))
        .unwrap_or_default()
}
