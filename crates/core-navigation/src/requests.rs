//! `Http\Requests\{StoreMenuRequest, UpdateMenuRequest, IndexMenuListRequest,
//! IndexNavigationMenuRequest, LookupMenusRequest}` and their two concerns.
//!
//! The rules are evaluated here rather than by `Valid<T>` because half of them are PHP
//! sentences that no framework rule produces: the hierarchy check (`validation.parent`), the
//! audience/role pair (`validation.roles` / `validation.audience`), the named SPA route
//! (`api/navigation.invalid_route`), and the placement pair whose `reference_id` only exists
//! as `required` when `position` is `before`/`after` (`Rule::excludeIf`). Every sentence is the
//! string PHP writes, in the request's locale, so the 422 body is byte-identical.

use serde_json::{Map, Value};

use core_platform::localization;
use core_platform::settings::Incoming;

use core_platform::identity::requests::FieldErrors;
use crate::layout;
use crate::model::MenuAudience;

/// `normalizePlacementFields()`: an empty `parent` is `null`, an empty `position` is absent,
/// and `reference_id` only exists for a `before`/`after` position.
pub fn normalize_placement(input: &mut Incoming) {
    if matches!(input.get("parent").as_ref().and_then(Value::as_str), Some("")) {
        input.merge("parent", Value::Null);
    }

    if matches!(input.get("position").as_ref().and_then(Value::as_str), Some("")) {
        input.remove("position");
    }

    if !matches!(input.get("position").as_ref().and_then(text).as_deref(), Some("before" | "after")) {
        input.remove("reference_id");

        return;
    }

    if matches!(input.get("reference_id").as_ref().and_then(Value::as_str), Some("")) {
        input.remove("reference_id");
    }
}

/// What the hierarchy and audience checks need to ask about the stored tree.
///
/// PHP reads `menus` directly from the rule set (`Menu::query()->whereKey()`); the port takes
/// the two questions it asks so the rules stay provable without a database.
#[async_trait::async_trait]
pub trait MenuRuleCatalog: Send + Sync {
    /// `Menu::query()->whereKey($id)->value('type')` — trashed rows included.
    async fn parent_type(&self, menu_id: &str) -> laravel::Result<Option<String>>;

    /// `Menu::query()->whereKey($id)->value('layout')`.
    async fn parent_layout(&self, menu_id: &str) -> laravel::Result<Option<String>>;

    /// `Menu::query()->get(['id', 'parent_id'])` over every row, trashed included.
    async fn child_pairs(&self) -> laravel::Result<Vec<(String, Option<String>)>>;

    /// `$menu->roles()->exists()`.
    async fn has_roles(&self, menu_id: &str) -> laravel::Result<bool>;

    /// `Rule::exists('menus', 'id')->whereNull('deleted_at')` and the same for `users`.
    async fn existing_menu_ids(&self, ids: &[String]) -> laravel::Result<Vec<String>>;
    async fn existing_user_ids(&self, ids: &[String]) -> laravel::Result<Vec<String>>;
}

/// `SpaRouteRegistry`: the `route` column stores a SPA route name, never a URL.
///
/// `Route::has($name)` cannot exist here (the SPA owns its router), so the allowlist and the
/// deny list — `config/spa-routes.php`'s `menu` and `deny` — decide. A name on neither is
/// refused, which is the stricter half of PHP's check and the one an SPA-only host needs.
pub struct MenuRouteRegistry;

impl MenuRouteRegistry {
    pub const DENY: [&'static str; 11] = [
        "login",
        "register",
        "forgot-password",
        "reset-password",
        "verify-email",
        "two-factor.challenge",
        "not-found",
        "payment.return",
        "payment.cancel",
        "public.file",
        "public.folder",
    ];

    /// `SpaRouteRegistry::isValidMenuRoute($name)`: empty is valid, denied is not.
    ///
    /// `Route::has($name)` is the oracle's other half, and its web stack keeps only the OAuth
    /// callback, the payment return, and the public file routes. Every SPA screen a menu may
    /// target is on `config/spa-routes.php`'s `menu` list once the port ships the screen, so
    /// the allowlist below is the routes this backend registers or serves today — it grows
    /// with each domain, never shrinks.
    pub fn is_valid(name: &str) -> bool {
        if name.is_empty() {
            return true;
        }

        if Self::DENY.contains(&name) {
            return false;
        }

        MENU.contains(&name)
    }
}

/// `config('spa-routes.menu')` as the port can honour it: a name here is a screen the SPA
/// has or a web route this backend registers. A later domain adds its screens here in the
/// same change that mounts its routes.
const MENU: [&str; 27] = [
    "dashboard",
    "profile.password.edit",
    "profile.two-factor.edit",
    "profile.connections",
    "notification-audiences.index",
    "notifications.index",
    "settings.index",
    "settings.group",
    "settings.platform",
    "domain-access.index",
    "users.index",
    "users.create",
    "users.edit",
    "menus.index",
    "menus.create",
    "menus.edit",
    "menus.trashed",
    "currencies.index",
    "payment.return",
    "activity-logs.index",
    "activity-logs.show",
    "error-logs.index",
    "error-logs.show",
    "services.index",
    "invoices.index",
    "payments.income.index",
    "payment-channels.index",
];

/// `config('spa-routes.deny')`: auth and public-utility names a menu may never target.
pub const DENY: [&str; 11] = [
    "login",
    "register",
    "forgot-password",
    "reset-password",
    "verify-email",
    "two-factor.challenge",
    "not-found",
    "payment.return",
    "payment.cancel",
    "public.file",
    "public.folder",
];

/// The payload a validated store request hands the service.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoreMenu {
    pub parent: Option<String>,
    pub name: Value,
    pub description: Option<Value>,
    pub kind: String,
    pub layout: String,
    pub icon: Option<String>,
    pub route: Option<String>,
    pub hash: Option<String>,
    pub audience: Option<MenuAudience>,
    pub position: Option<String>,
    pub reference_id: Option<String>,
    pub roles: Option<Vec<String>>,
    pub user_includes: Option<Vec<String>>,
    pub user_excludes: Option<Vec<String>>,
}

impl StoreMenu {
    /// `StoreMenuRequest::rules()` plus its `withValidator` callback.
    pub async fn validate(
        input: &mut Incoming,
        catalog: &dyn MenuRuleCatalog,
        locale: &str,
    ) -> Result<Self, FieldErrors> {
        normalize_placement(input);
        if !input.has("layout") {
            input.merge("layout", Value::String(layout::default_layout().to_owned()));
        }

        let mut errors = Errors::default();

        // `'name' => ['required']`, then the translatable map checks.
        let name = required(&mut errors, input, "name", locale);

        let kind = present_string(&mut errors, input, "type", locale, Some(1), true);
        if let Some(kind) = &kind
            && !matches!(kind.as_str(), "h" | "p" | "c")
        {
            errors.add("type", in_(locale, "type"));
        }

        let layout_value = present_string(&mut errors, input, "layout", locale, None, true).unwrap_or_default();
        if !layout::is_valid(&layout_value) {
            errors.add("layout", in_(locale, "layout"));
        }

        let icon = nullable_string(&mut errors, input, "icon", locale, 255);
        let route = nullable_string(&mut errors, input, "route", locale, 255);
        if let Some(route) = &route
            && !MenuRouteRegistry::is_valid(route)
        {
            errors.add("route", localization::get(locale, "api/navigation.invalid_route"));
        }
        let hash = nullable_string(&mut errors, input, "hash", locale, 64);
        let parent = nullable_string(&mut errors, input, "parent", locale, 0);
        if let Some(parent) = &parent
            && catalog.existing_menu_ids(std::slice::from_ref(parent)).await.map_err(rule_store)?.is_empty()
        {
            errors.add("parent", exists(locale, "parent"));
        }

        let audience = audience_of(&mut errors, input, locale);
        let position = placement(&mut errors, input, locale, &["before", "after", "append"], catalog).await?;

        let roles = optional_string_array(&mut errors, input, "roles", locale);
        let user_includes = user_array(&mut errors, input, "user_includes", locale, catalog).await?;
        let user_excludes = user_array(&mut errors, input, "user_excludes", locale, catalog).await?;

        // The `after()` callback: the translatable maps, the hierarchy, then the audience pair.
        let name = match name {
            Some(value) => {
                translatable(&mut errors, "name", &value, locale);

                Some(translatable_entries(&mut errors, "name", &value, locale))
            }
            None => None,
        };
        let description = input.get("description").map(|value| {
            translatable(&mut errors, "description", &value, locale);
            translatable_entries(&mut errors, "description", &value, locale)
        });

        // `assertParentLayoutMatches()` then `assertMenuStructure()`, only for a typed body.
        if let Some(kind) = &kind {
            if let Some(parent) = parent.as_deref()
                && let Some(parent_layout) = catalog.parent_layout(parent).await.map_err(rule_store)?
                && parent_layout != layout_value
            {
                errors.add(
                    "parent",
                    "The parent menu must belong to the same layout as this menu.".to_owned(),
                );
            }

            structure(&mut errors, catalog, kind, parent.as_deref(), &layout_value, locale).await?;
        }

        let has_roles = roles.as_ref().is_some_and(|roles| !roles.is_empty());
        audience_compatible(&mut errors, audience, has_roles, locale);

        errors.finish()?;

        Ok(Self {
            parent,
            name: name.unwrap_or(Value::Null),
            description,
            kind: kind.unwrap_or_default(),
            layout: layout_value,
            icon,
            route,
            hash,
            audience,
            position,
            reference_id: input.get("reference_id").as_ref().filter(|value| !is_blank(value)).and_then(text),
            roles,
            user_includes,
            user_excludes,
        })
    }
}

/// The payload a validated update request hands the service.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateMenu {
    pub parent: Option<Option<String>>,
    pub name: Option<Value>,
    pub description: Option<Value>,
    pub kind: Option<String>,
    pub icon: Option<Option<String>>,
    pub route: Option<Option<String>>,
    pub hash: Option<Option<String>>,
    pub audience: Option<MenuAudience>,
    pub position: Option<String>,
    pub reference_id: Option<String>,
    pub roles: Option<Vec<String>>,
    pub user_includes: Option<Vec<String>>,
    pub user_excludes: Option<Vec<String>>,
}

impl UpdateMenu {
    /// `UpdateMenuRequest::rules()` plus its `withValidator` callback; `target` is the bound
    /// menu's `(id, type, parent_id, layout, audience)`.
    pub async fn validate(
        input: &mut Incoming,
        target: &MenuTarget,
        catalog: &dyn MenuRuleCatalog,
        locale: &str,
    ) -> Result<Self, FieldErrors> {
        normalize_placement(input);

        let mut errors = Errors::default();

        let name = match input.get("name") {
            None => None,
            Some(name) => {
                translatable(&mut errors, "name", &name, locale);

                Some(translatable_entries(&mut errors, "name", &name, locale))
            }
        };
        let description = match input.get("description") {
            None => None,
            Some(description) => {
                translatable(&mut errors, "description", &description, locale);

                Some(translatable_entries(&mut errors, "description", &description, locale))
            }
        };

        let kind = if input.get("type").is_some() {
            let kind = present_string(&mut errors, input, "type", locale, Some(1), false);
            if let Some(kind) = &kind
                && !matches!(kind.as_str(), "h" | "p" | "c")
            {
                errors.add("type", in_(locale, "type"));
            }

            kind
        } else {
            None
        };

        let icon = if input.get("icon").is_some() {
            Some(nullable_string(&mut errors, input, "icon", locale, 255))
        } else {
            None
        };

        let route = if input.get("route").is_some() {
            let route = nullable_string(&mut errors, input, "route", locale, 255);
            if let Some(route) = &route
                && !MenuRouteRegistry::is_valid(route)
            {
                errors.add("route", localization::get(locale, "api/navigation.invalid_route"));
            }

            Some(route)
        } else {
            None
        };

        let hash = if input.get("hash").is_some() {
            Some(nullable_string(&mut errors, input, "hash", locale, 64))
        } else {
            None
        };

        let parent = if input.get("parent").is_some() {
            let parent = nullable_string(&mut errors, input, "parent", locale, 0);
            if let Some(parent) = &parent {
                if parent == &target.id {
                    errors.add("parent", not_in(locale, "parent"));
                } else if catalog.existing_menu_ids(std::slice::from_ref(parent)).await.map_err(rule_store)?.is_empty() {
                    errors.add("parent", exists(locale, "parent"));
                }
            }

            Some(parent)
        } else {
            None
        };

        let audience = audience_of(&mut errors, input, locale);
        let position = placement(&mut errors, input, locale, &["before", "after"], catalog).await?;

        let roles = optional_string_array(&mut errors, input, "roles", locale);
        let user_includes = user_array(&mut errors, input, "user_includes", locale, catalog).await?;
        let user_excludes = user_array(&mut errors, input, "user_excludes", locale, catalog).await?;

        // `effectiveAudience($menu->audience)` and the effective role set.
        let effective = match input.has("audience") {
            false => Some(target.audience),
            true => audience,
        };
        let has_roles = match (&roles, effective) {
            (Some(roles), _) => !roles.is_empty(),
            (None, Some(audience)) if !audience.uses_roles() => false,
            _ => catalog.has_roles(&target.id).await.map_err(rule_store)?,
        };
        audience_compatible(&mut errors, effective, has_roles, locale);

        let changing_type = input.get("type").is_some();
        let changing_parent = input.get("parent").is_some();

        if changing_type || changing_parent {
            let kind = if changing_type { kind.clone() } else { Some(target.kind.clone()) };
            let parent_id = if changing_parent {
                parent.clone().flatten()
            } else {
                target.parent_id.clone()
            };

            if changing_parent {
                let descendants = descendants_of(&target.id, catalog).await?;
                if let Some(parent_id) = &parent_id
                    && parent_id != &target.id
                    && descendants.contains(parent_id)
                {
                    errors.add(
                        "parent",
                        "A menu cannot be moved under one of its own descendants.".to_owned(),
                    );
                }

                if let Some(parent_id) = &parent_id
                    && let Some(parent_layout) = catalog.parent_layout(parent_id).await.map_err(rule_store)?
                    && parent_layout != target.layout
                {
                    errors.add(
                        "parent",
                        "The parent menu must belong to the same layout as this menu.".to_owned(),
                    );
                }
            }

            if let Some(kind) = &kind {
                structure(
                    &mut errors,
                    catalog,
                    kind,
                    parent_id.as_deref(),
                    &target.layout,
                    locale,
                )
                .await?;
            }
        }

        errors.finish()?;

        Ok(Self {
            parent,
            name,
            description,
            kind,
            icon,
            route,
            hash,
            audience,
            position,
            reference_id: input.get("reference_id").as_ref().filter(|value| !is_blank(value)).and_then(text),
            roles,
            user_includes,
            user_excludes,
        })
    }
}

/// The bound menu the update rules read: `(id, type, parent_id, layout, audience)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuTarget {
    pub id: String,
    pub kind: String,
    pub parent_id: Option<String>,
    pub layout: String,
    pub audience: MenuAudience,
}

/// `IndexMenuListRequest`: `display_mode`, `page`, `per_page`, `search`, `load_type`, `layout`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexMenuList {
    pub display_mode: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub search: Option<String>,
    pub load_type: Option<String>,
    pub layout: String,
}

impl IndexMenuList {
    pub fn validate(input: &mut Incoming, locale: &str) -> Result<Self, FieldErrors> {
        if !input.has("layout") {
            input.merge("layout", Value::String(layout::default_layout().to_owned()));
        }

        let mut errors = Errors::default();

        if let Some(mode) = input.get("display_mode").as_ref().and_then(text)
            && mode != "query"
        {
            errors.add("display_mode", in_(locale, "display_mode"));
        }
        integer_range(&mut errors, input, "page", Some(1), None, locale);
        integer_range(&mut errors, input, "per_page", Some(1), Some(100), locale);
        bounded(&mut errors, input, "search", 255, locale);

        let load_type = if input.get("load_type").is_some() {
            let load_type = nullable_string(&mut errors, input, "load_type", locale, 0);
            if let Some(kind) = &load_type
                && !matches!(kind.as_str(), "h" | "p" | "c")
            {
                errors.add("load_type", in_(locale, "load_type"));
            }

            load_type
        } else {
            None
        };

        let layout_value = present_string(&mut errors, input, "layout", locale, None, false)
            .unwrap_or_else(|| layout::default_layout().to_owned());
        if !layout::is_valid(&layout_value) {
            errors.add("layout", in_(locale, "layout"));
        }

        errors.finish()?;

        Ok(Self {
            display_mode: input.get("display_mode").as_ref().and_then(text),
            page: integer_value(input, "page"),
            per_page: integer_value(input, "per_page"),
            search: input.get("search").as_ref().and_then(text),
            load_type,
            layout: layout_value,
        })
    }
}

/// `IndexNavigationMenuRequest`: `q` and `layout`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexNavigationMenu {
    pub search: Option<String>,
    pub layout: String,
}

impl IndexNavigationMenu {
    pub fn validate(input: &mut Incoming, locale: &str) -> Result<Self, FieldErrors> {
        if matches!(input.get("q").as_ref().and_then(Value::as_str), Some("")) {
            input.merge("q", Value::Null);
        }
        if !input.has("layout") {
            input.merge("layout", Value::String(layout::default_layout().to_owned()));
        }

        let mut errors = Errors::default();
        bounded(&mut errors, input, "q", 255, locale);

        let layout_value = present_string(&mut errors, input, "layout", locale, None, false)
            .unwrap_or_else(|| layout::default_layout().to_owned());
        if !layout::is_valid(&layout_value) {
            errors.add("layout", in_(locale, "layout"));
        }

        errors.finish()?;

        Ok(Self {
            search: input.get("q").as_ref().and_then(text).and_then(|text| {
                let trimmed = text.trim();

                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            }),
            layout: layout_value,
        })
    }
}

/// `LookupMenusRequest`: `q`, `page`, `per_page`, `ids[]`, `layout`, `exclude`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LookupMenus {
    pub search: Option<String>,
    pub page: i64,
    pub per_page: i64,
    pub ids: Vec<String>,
    pub layout: String,
    pub exclude: Option<String>,
}

impl LookupMenus {
    /// `perPage()`'s floor, `config('lookup.per_page', 10)`.
    pub const DEFAULT_PER_PAGE: i64 = 10;
    pub const MAX_PER_PAGE: i64 = 50;

    pub fn validate(input: &mut Incoming, locale: &str) -> Result<Self, FieldErrors> {
        if !input.has("layout") {
            input.merge("layout", Value::String(layout::default_layout().to_owned()));
        }

        let mut errors = Errors::default();

        bounded(&mut errors, input, "q", 255, locale);
        integer_range(&mut errors, input, "page", Some(1), None, locale);
        integer_range(&mut errors, input, "per_page", Some(1), Some(Self::MAX_PER_PAGE), locale);

        let ids = match input.get("ids") {
            None => Vec::new(),
            Some(Value::Array(items)) => {
                let mut accepted = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    let field = format!("ids.{index}");
                    match item.as_str() {
                        Some(text) if is_uuid(text) => accepted.push(text.to_owned()),
                        _ => errors.add(&field, uuid(locale, &field)),
                    }
                }

                accepted
            }
            Some(_) => {
                errors.add("ids", array(locale, "ids"));

                Vec::new()
            }
        };

        let layout_value = present_string(&mut errors, input, "layout", locale, None, false)
            .unwrap_or_else(|| layout::default_layout().to_owned());
        if !layout::is_valid(&layout_value) {
            errors.add("layout", in_(locale, "layout"));
        }

        let exclude = nullable_string(&mut errors, input, "exclude", locale, 0);
        if let Some(exclude) = &exclude
            && !is_uuid(exclude)
        {
            errors.add("exclude", uuid(locale, "exclude"));
        }

        errors.finish()?;

        let page = integer_value(input, "page").unwrap_or(1).max(1);
        let per_page = integer_value(input, "per_page").unwrap_or(Self::DEFAULT_PER_PAGE)
            .clamp(1, Self::MAX_PER_PAGE);

        Ok(Self {
            search: input.get("q").as_ref().and_then(text).and_then(|text| {
                let trimmed = text.trim();

                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            }),
            page,
            per_page,
            ids,
            layout: layout_value,
            exclude: exclude.filter(|exclude| !exclude.is_empty()),
        })
    }
}

/// The builder the rule sets write into: one entry per field, in rule order.
#[derive(Default)]
struct Errors(Vec<(String, Vec<String>)>);

impl Errors {
    fn add(&mut self, field: &str, message: String) {
        match self.0.iter_mut().find(|(name, _)| name == field) {
            Some((_, messages)) => messages.push(message),
            None => self.0.push((field.to_owned(), vec![message])),
        }
    }

    fn has(&self, field: &str) -> bool {
        self.0.iter().any(|(name, _)| name == field)
    }

    fn finish(self) -> Result<(), FieldErrors> {
        if self.0.is_empty() {
            return Ok(());
        }

        Err(FieldErrors::from_pairs(self.0))
    }
}

/// `validateTranslatableString()` + `validateTranslatableAllLocales()`, in that order.
///
/// A plain string is the active locale's shorthand: only its length is checked, and it is
/// stored as sent. A map must carry a non-empty translation for **every** supported locale —
/// the guardrail that keeps a half-translated menu from shipping — and the request's map is
/// rewritten to canonical keys exactly when an alias was sent, so `validated()` data and the
/// stored column never see `zh-CN`.
fn translatable(errors: &mut Errors, field: &str, value: &Value, locale: &str) {
    if errors.has(field) {
        return;
    }

    match value {
        Value::String(text) => {
            if text.trim().is_empty() {
                errors.add(field, required_message(locale, field));
            } else if text.chars().count() > 255 {
                errors.add(field, max_string(locale, field, 255));
            }
        }
        Value::Object(_) => {}
        _ => errors.add(field, array(locale, field)),
    }
}

/// The per-entry half of `validateTranslatableString()`: each key is a supported locale and
/// each value a string within 255 characters, and every supported locale is present.
fn translatable_entries(errors: &mut Errors, field: &str, value: &Value, locale: &str) -> Value {
    let Value::Object(entries) = value else {
        return value.clone();
    };

    for (key, text) in entries {
        if core_platform::localization::canonical_locale(key).is_none() {
            errors.add(field, localization::get_with(locale, "validation.in", &[
                (":attribute", format!("{field}.{key}")),
            ]));

            continue;
        }

        match text {
            Value::String(text) if text.chars().count() > 255 => {
                errors.add(field, max_string(locale, &format!("{field}.{key}"), 255));
            }
            Value::String(_) => {}
            _ => {
                errors.add(field, localization::get_with(locale, "validation.string", &[
                    (":attribute", format!("{field}.{key}")),
                ]));
            }
        }
    }

    for code in localization::SUPPORTED {
        let present = entries
            .get(code)
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty());

        if !present {
            let attribute = format!("{field}.{code}");
            errors.add(
                &attribute,
                localization::get_with(locale, "validation.required", &[(":attribute", attribute.clone())]),
            );
        }
    }

    if entries.is_empty() {
        return value.clone();
    }

    let changed = entries.keys().any(|key| {
        core_platform::localization::canonical_locale(key).is_some_and(|canonical| &canonical != key)
    });

    if !changed {
        return value.clone();
    }

    let mut canonical = Map::new();
    for (key, text) in entries {
        let Some(code) = core_platform::localization::canonical_locale(key) else {
            continue;
        };

        canonical.insert(code, text.clone());
    }

    Value::Object(canonical)
}

fn max_string(locale: &str, field: &str, max: usize) -> String {
    localization::get_with(locale, "validation.max.string", &[
        (":attribute", field.to_owned()),
        (":max", max.to_string()),
    ])
}

/// `assertMenuStructure()`: `h` is a root, `p` sits under an `h`, `c` under a `p`.
async fn structure(
    errors: &mut Errors,
    catalog: &dyn MenuRuleCatalog,
    kind: &str,
    parent_id: Option<&str>,
    layout_value: &str,
    locale: &str,
) -> Result<(), FieldErrors> {
    let _ = locale;
    let expected = match kind {
        "h" => {
            if parent_id.is_some() {
                errors.add(
                    "parent",
                    "A header (type \"h\") is a root item and cannot have a parent.".to_owned(),
                );
            }

            return Ok(());
        }
        "p" => Some("h"),
        "c" => Some("p"),
        _ => return Ok(()),
    };
    let expected = expected.unwrap_or_default();

    let Some(parent_id) = parent_id else {
        if kind == "p" && layout_value != layout::SIDEBAR {
            return Ok(());
        }

        errors.add(
            "parent",
            format!("A menu of type \"{kind}\" requires a parent of type \"{expected}\"."),
        );

        return Ok(());
    };

    if let Some(parent_type) = catalog.parent_type(parent_id).await.map_err(rule_store)?
        && parent_type != expected
    {
        errors.add(
            "parent",
            format!("A menu of type \"{kind}\" must be placed under a parent of type \"{expected}\"."),
        );
    }

    Ok(())
}

/// `assertAudienceCompatible()`.
fn audience_compatible(errors: &mut Errors, audience: Option<MenuAudience>, has_roles: bool, locale: &str) {
    let _ = locale;
    let Some(audience) = audience else {
        return;
    };

    if audience.uses_roles() && !has_roles {
        errors.add("roles", "Select at least one role for the signed-in-with-roles audience.".to_owned());
    }

    if !audience.uses_roles() && has_roles {
        errors.add("audience", "Role restrictions require the signed-in-with-roles audience.".to_owned());
    }
}

/// `position` + `reference_id`: the reference is required only for a `before`/`after` pair and
/// must name a live menu.
async fn placement(
    errors: &mut Errors,
    input: &Incoming,
    locale: &str,
    allowed: &[&str],
    catalog: &dyn MenuRuleCatalog,
) -> Result<Option<String>, FieldErrors> {
    let position = if input.get("position").is_some() {
        nullable_string(errors, input, "position", locale, 0)
    } else {
        None
    };

    if let Some(position) = &position
        && !allowed.contains(&position.as_str())
    {
        errors.add("position", in_(locale, "position"));
    }

    if matches!(position.as_deref(), Some("before" | "after")) {
        match input.get("reference_id") {
            None => errors.add("reference_id", required_message(locale, "reference_id")),
            Some(value) => {
                let Some(reference) = value.as_str().filter(|text| !text.is_empty()) else {
                    errors.add("reference_id", required_message(locale, "reference_id"));
                    return Ok(position);
                };
                if catalog
                    .existing_menu_ids(&[reference.to_owned()])
                    .await
                    .map_err(rule_store)?
                    .is_empty()
                {
                    errors.add("reference_id", exists(locale, "reference_id"));
                }
            }
        }
    }

    Ok(position)
}

/// `'roles' => ['sometimes', 'array']`, `'roles.*' => ['string']`.
fn optional_string_array(errors: &mut Errors, input: &Incoming, field: &str, locale: &str) -> Option<Vec<String>> {
    let value = input.get(field)?;

    let Value::Array(items) = value else {
        errors.add(field, array(locale, field));

        return Some(Vec::new());
    };

    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        match item.as_str() {
            Some(text) => out.push(text.to_owned()),
            None => errors.add(&format!("{field}.{index}"), string(locale, &format!("{field}.{index}"))),
        }
    }

    Some(out)
}

/// `'user_includes.*' => ['string', Rule::exists('users', 'id')->whereNull('deleted_at')]`.
async fn user_array(
    errors: &mut Errors,
    input: &Incoming,
    field: &str,
    locale: &str,
    catalog: &dyn MenuRuleCatalog,
) -> Result<Option<Vec<String>>, FieldErrors> {
    let Some(value) = input.get(field) else {
        return Ok(None);
    };

    let Value::Array(items) = value else {
        errors.add(field, array(locale, field));

        return Ok(Some(Vec::new()));
    };

    let mut out = Vec::new();
    let mut invalid = false;
    for (index, item) in items.iter().enumerate() {
        let path = format!("{field}.{index}");
        match item.as_str() {
            None => {
                errors.add(&path, string(locale, &path));
                invalid = true;
            }
            Some(text) => {
                out.push(text.to_owned());
            }
        }
    }

    if !invalid && !out.is_empty() {
        let existing = catalog.existing_user_ids(&out).await.map_err(rule_store)?;
        for (index, id) in out.iter().enumerate() {
            if !existing.contains(id) {
                errors.add(&format!("{field}.{index}"), exists(locale, &format!("{field}.{index}")));
            }
        }
    }

    Ok(Some(out))
}

/// `'audience' => ['sometimes', new Enum(MenuAudience::class)]`.
fn audience_of(errors: &mut Errors, input: &Incoming, locale: &str) -> Option<MenuAudience> {
    let value = input.get("audience")?;

    match value.as_str().and_then(MenuAudience::parse) {
        Some(audience) => Some(audience),
        None => {
            errors.add("audience", in_(locale, "audience"));

            None
        }
    }
}

/// `required` then `string` then `size:`/`max:`, stopping at the first failure. A value that
/// is not a scalar is returned untouched (the translatable check judges a map).
fn required(errors: &mut Errors, input: &Incoming, field: &str, locale: &str) -> Option<Value> {
    match input.get(field) {
        None => {
            errors.add(field, required_message(locale, field));

            None
        }
        Some(value) => match value {
            Value::String(text) if text.trim().is_empty() => {
                errors.add(field, required_message(locale, field));

                None
            }
            Value::Object(_) | Value::Array(_) => Some(value),
            Value::Number(number) => Some(Value::String(number.to_string())),
            _ => {
                errors.add(field, string(locale, field));

                None
            }
        },
    }
}

/// `required|string|size:|max:` over a scalar field.
fn present_string(errors: &mut Errors, input: &Incoming, field: &str, locale: &str, size: Option<usize>, required_field: bool) -> Option<String> {
    let Some(value) = input.get(field) else {
        if required_field {
            errors.add(field, required_message(locale, field));
        }

        return None;
    };

    let Some(text) = value.as_str() else {
        errors.add(field, string(locale, field));

        return None;
    };

    if let Some(size) = size {
        if text.chars().count() != size {
            errors.add(
                field,
                localization::get_with(locale, "validation.size.string", &[
                    (":attribute", attribute(locale, field)),
                    (":size", size.to_string()),
                ]),
            );

            return None;
        }

        return Some(text.to_owned());
    }

    if field == "layout" {
        // `layout` is `required` on store: an empty string is no layout.
        if required_field && text.trim().is_empty() {
            errors.add(field, required_message(locale, field));

            return None;
        }
    }

    Some(text.to_owned())
}

/// `sometimes|nullable|string|max:` over an optional field; empty is `null`.
fn nullable_string(errors: &mut Errors, input: &Incoming, field: &str, locale: &str, max: usize) -> Option<String> {
    let value = input.get(field)?;

    if is_blank(&value) {
        return None;
    }

    let Some(text) = value.as_str() else {
        errors.add(field, string(locale, field));

        return None;
    };

    if max > 0 && text.chars().count() > max {
        errors.add(
            field,
            localization::get_with(locale, "validation.max.string", &[
                (":attribute", attribute(locale, field)),
                (":max", max.to_string()),
            ]),
        );

        return None;
    }

    Some(text.to_owned())
}

/// `sometimes|nullable|string|max:` over an optional query parameter.
fn bounded(errors: &mut Errors, input: &Incoming, field: &str, max: usize, locale: &str) {
    let Some(value) = input.get(field) else {
        return;
    };

    if is_blank(&value) {
        return;
    }

    let Some(text) = value.as_str() else {
        errors.add(field, string(locale, field));

        return;
    };

    if text.chars().count() > max {
        errors.add(
            field,
            localization::get_with(locale, "validation.max.string", &[
                (":attribute", attribute(locale, field)),
                (":max", max.to_string()),
            ]),
        );
    }
}

/// `'page' => ['sometimes', 'integer', 'min:']`.
fn integer_range(errors: &mut Errors, input: &Incoming, field: &str, min: Option<i64>, max: Option<i64>, locale: &str) {
    let Some(value) = input.get(field) else {
        return;
    };

    let Some(number) = integer_of(&value) else {
        errors.add(field, integer_message(locale, field));

        return;
    };

    if let Some(min) = min
        && number < min
    {
        errors.add(
            field,
            localization::get_with(locale, "validation.min.numeric", &[
                (":attribute", attribute(locale, field)),
                (":min", min.to_string()),
            ]),
        );
    }

    if let Some(max) = max
        && number > max
    {
        errors.add(
            field,
            localization::get_with(locale, "validation.max.numeric", &[
                (":attribute", attribute(locale, field)),
                (":max", max.to_string()),
            ]),
        );
    }
}

/// `assertParentIsNotDescendant()`'s `descendantIds()`.
async fn descendants_of(menu_id: &str, catalog: &dyn MenuRuleCatalog) -> Result<Vec<String>, FieldErrors> {
    let pairs = catalog.child_pairs().await.map_err(rule_store)?;

    let mut found = Vec::new();
    let mut stack = vec![menu_id.to_owned()];

    while let Some(current) = stack.pop() {
        for (child, parent) in &pairs {
            if parent.as_deref() == Some(current.as_str()) {
                found.push(child.clone());
                stack.push(child.clone());
            }
        }
    }

    Ok(found)
}

fn required_message(locale: &str, field: &str) -> String {
    localization::get_with(locale, "validation.required", &[(":attribute", attribute(locale, field))])
}

fn string(locale: &str, field: &str) -> String {
    localization::get_with(locale, "validation.string", &[(":attribute", attribute(locale, field))])
}

fn exists(locale: &str, field: &str) -> String {
    localization::get_with(locale, "validation.exists", &[(":attribute", attribute(locale, field))])
}

fn array(locale: &str, field: &str) -> String {
    localization::get_with(locale, "validation.array", &[(":attribute", attribute(locale, field))])
}

fn integer_message(locale: &str, field: &str) -> String {
    localization::get_with(locale, "validation.integer", &[(":attribute", attribute(locale, field))])
}

/// `Rule::in()`: `validation.in` with the attribute label.
fn in_(locale: &str, field: &str) -> String {
    localization::get_with(locale, "validation.in", &[(":attribute", attribute(locale, field))])
}

/// `Rule::notIn()`: `validation.not_in`.
fn not_in(locale: &str, field: &str) -> String {
    localization::get_with(locale, "validation.not_in", &[(":attribute", attribute(locale, field))])
}

fn uuid(locale: &str, field: &str) -> String {
    localization::get_with(locale, "validation.uuid", &[(":attribute", attribute(locale, field))])
}

/// `:attribute`: `validation.attributes.<field>` when the tree names one, else the field with
/// its underscores spelled as spaces.
fn attribute(locale: &str, field: &str) -> String {
    let key = format!("validation.attributes.{field}");
    let label = localization::get(locale, &key);

    if label != key {
        return label;
    }

    if field.contains('.') {
        return field.to_owned();
    }

    field.replace('_', " ")
}

/// `$request->input()`, as text.
fn text(value: &Value) -> Option<String> {
    text_of(value)
}

fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    }
}

fn integer_of(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn integer_value(input: &Incoming, field: &str) -> Option<i64> {
    input.get(field).as_ref().and_then(integer_of)
}

fn rule_store(error: laravel::Error) -> FieldErrors {
    FieldErrors::from_pairs(vec![(String::new(), vec![error.to_string()])])
}

/// `Rule::uuid()`: 36 characters, hyphens at 8/13/18/23, hex everywhere else.
pub fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }

    bytes.iter().enumerate().all(|(index, byte)| match index {
        8 | 13 | 18 | 23 => *byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    })
}

const _: fn() = || {
    let mut map = Map::new();
    map.insert(String::new(), Value::Null);
};
