//! `Services\MenuLookupService`: the Select2 dropdown for the Dynamic Menu CRUD.
//!
//! `GET /navigation/lookups/menus` has two paths. Without `ids[]` it answers **nested trees**,
//! one node per top-level root of the layout, each carrying its whole subtree — a group is
//! never split across pages, because roots are what paginate. With `ids[]` it answers flat
//! `{id, text, group, parent_text, level}` rows so the SPA can render a pre-selected value
//! without a search.

use crate::model::translation;
use crate::repository::sort_siblings;
use crate::store::MenuScope;

/// One lookup answer: `{results, pagination: {more}}`.
#[derive(Debug, Clone, PartialEq)]
pub struct LookupPage {
    pub results: Vec<serde_json::Value>,
    pub more: bool,
}

impl LookupPage {
    /// PHP's array shape, key order included.
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::json!({
            "results": self.results,
            "pagination": { "more": self.more },
        })
    }
}

/// `MenuLookupService`.
#[derive(Clone, Copy)]
pub struct MenuLookupService<'a> {
    store: &'a dyn crate::store::MenuStore,
    locale: &'a str,
    fallback_locale: &'a str,
}

impl<'a> MenuLookupService<'a> {
    pub fn new(store: &'a dyn crate::store::MenuStore, locale: &'a str, fallback_locale: &'a str) -> Self {
        Self {
            store,
            locale,
            fallback_locale,
        }
    }

    /// `menus($search, $page, $perPage, $layout, $excludeId, $ids)`.
    pub async fn menus(
        &self,
        search: Option<&str>,
        page: i64,
        per_page: i64,
        layout: &str,
        exclude_id: Option<&str>,
        ids: &[String],
    ) -> laravel::Result<LookupPage> {
        if !ids.is_empty() {
            return self.hydrate(ids, layout, exclude_id).await;
        }

        self.tree_page(search, page, per_page, layout, exclude_id).await
    }

    /// `perPage()`'s default, for a request that names none.
    pub const fn default_per_page() -> i64 {
        10
    }

    /// The paginated root groups, each with its full nested subtree.
    async fn tree_page(
        &self,
        search: Option<&str>,
        page: i64,
        per_page: i64,
        layout: &str,
        exclude_id: Option<&str>,
    ) -> laravel::Result<LookupPage> {
        let menus = self.store.list(MenuScope::Active, None, Some(layout)).await?;

        // `orderBy('type')->orderBy('order')` over the whole layout: the comparator only ever
        // breaks a tie, so the query order is what a same-rank pair keeps.
        let mut ordered = menus;
        ordered.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.order.cmp(&b.order)));

        let mut children: std::collections::BTreeMap<String, Vec<usize>> = std::collections::BTreeMap::new();
        let mut roots = Vec::new();
        for (index, menu) in ordered.iter().enumerate() {
            match menu.parent_id.clone() {
                Some(parent) => children.entry(parent).or_default().push(index),
                None => roots.push(index),
            }
        }

        let needle = search.map(str::trim).filter(|text| !text.is_empty());
        let matches = needle.map(|needle| self.match_ids(&ordered, needle));

        let mut root_rows: Vec<usize> = roots
            .into_iter()
            .filter(|index| exclude_id.is_none_or(|excluded| ordered[*index].id != excluded))
            .collect();
        root_rows.sort_by(|left, right| sort_siblings(&ordered[*left], &ordered[*right]));

        let offset = ((page.max(1) - 1) * per_page.max(1)) as usize;
        let per_page = per_page.max(1) as usize;
        let page_rows: Vec<usize> = root_rows.iter().skip(offset).take(per_page + 1).copied().collect();
        let more = page_rows.len() > per_page;

        let mut results = Vec::new();
        for root in page_rows.into_iter().take(per_page) {
            if let Some(node) = self.tree_node(root, &ordered, &children, matches.as_ref(), 0) {
                results.push(node);
            }
        }

        Ok(LookupPage { results, more })
    }

    /// One nested node — `{id, text, level, children}` — or `None` when a search leaves the
    /// branch without a match.
    fn tree_node(
        &self,
        index: usize,
        menus: &[crate::model::MenuRow],
        children: &std::collections::BTreeMap<String, Vec<usize>>,
        matches: Option<&std::collections::BTreeSet<String>>,
        level: usize,
    ) -> Option<serde_json::Value> {
        let menu = &menus[index];

        let mut child_rows: Vec<usize> = children.get(&menu.id).cloned().unwrap_or_default();
        child_rows.sort_by(|left, right| sort_siblings(&menus[*left], &menus[*right]));

        let nested: Vec<serde_json::Value> = child_rows
            .into_iter()
            .filter_map(|child| self.tree_node(child, menus, children, matches, level + 1))
            .collect();

        let self_match = matches.is_none_or(|ids| ids.contains(&menu.id));
        if !self_match && nested.is_empty() {
            return None;
        }

        Some(serde_json::json!({
            "id": menu.id,
            "text": format!("{} · {}", self.text(menu), menu.kind),
            "level": level,
            "children": nested,
        }))
    }

    /// Ids matching the term by name in any supported locale, or by type.
    fn match_ids(&self, menus: &[crate::model::MenuRow], needle: &str) -> std::collections::BTreeSet<String> {
        let lowered = needle.to_lowercase();

        menus
            .iter()
            .filter(|menu| {
                let named = core_platform::localization::SUPPORTED.iter().any(|locale| {
                    menu.name
                        .get(locale)
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|text| text.to_lowercase().contains(&lowered))
                });

                named || menu.kind.to_lowercase().contains(&lowered)
            })
            .map(|menu| menu.id.clone())
            .collect()
    }

    /// The flat pre-selected rows for `ids[]`, with their grouping metadata.
    async fn hydrate(&self, ids: &[String], layout: &str, exclude_id: Option<&str>) -> laravel::Result<LookupPage> {
        let dict = self.store.all(MenuScope::Active).await?;

        let mut rows: Vec<&crate::model::MenuRow> = dict
            .iter()
            .filter(|menu| menu.layout == layout)
            .filter(|menu| ids.iter().any(|id| id == &menu.id))
            .filter(|menu| exclude_id.is_none_or(|excluded| menu.id != excluded))
            .collect();

        rows.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.order.cmp(&b.order)));

        let results = rows
            .into_iter()
            .map(|menu| self.flat_result(menu, &dict))
            .collect();

        Ok(LookupPage { results, more: false })
    }

    /// `menuResult($menu)`: `{id, text, group, parent_text, level}`.
    fn flat_result(&self, menu: &crate::model::MenuRow, dict: &[crate::model::MenuRow]) -> serde_json::Value {
        let parent = menu
            .parent_id
            .as_ref()
            .and_then(|id| dict.iter().find(|row| &row.id == id));

        serde_json::json!({
            "id": menu.id,
            "text": format!("{} · {}", self.text(menu), menu.kind),
            "group": self.group_label(menu, dict),
            "parent_text": parent.map(|parent| format!("{} · {}", self.text(parent), parent.kind)),
            "level": self.level(menu, dict),
        })
    }

    /// `menuGroupLabel($menu)`: the top-level ancestor's `name · type`.
    fn group_label(&self, menu: &crate::model::MenuRow, dict: &[crate::model::MenuRow]) -> String {
        let ancestor = self.root_of(menu, dict);

        format!("{} · {}", self.text(ancestor), ancestor.kind)
    }

    /// `menuLevel($menu)`: how many parents it has.
    fn level(&self, menu: &crate::model::MenuRow, dict: &[crate::model::MenuRow]) -> usize {
        let mut level = 0;
        let mut current = menu;
        let mut guard = 0;

        while let Some(parent_id) = &current.parent_id {
            let Some(parent) = dict.iter().find(|row| &row.id == parent_id) else {
                break;
            };

            level += 1;
            current = parent;
            guard += 1;
            if guard > dict.len() {
                break;
            }
        }

        level
    }

    fn root_of<'b>(&self, menu: &'b crate::model::MenuRow, dict: &'b [crate::model::MenuRow]) -> &'b crate::model::MenuRow {
        let mut current = menu;

        for _ in 0..dict.len() {
            let Some(parent_id) = &current.parent_id else {
                break;
            };
            let Some(parent) = dict.iter().find(|row| &row.id == parent_id) else {
                break;
            };

            current = parent;
        }

        current
    }

    /// `TranslationResolver::resolve($menu->getTranslations('name'))`. PHP prefers the request
    /// locale, then the fallback, then any non-empty entry; a supported locale that has no
    /// translation answers `''` rather than falling through to another language.
    fn text(&self, menu: &crate::model::MenuRow) -> String {
        let strict = self.locale != self.fallback_locale && core_platform::localization::is_supported(self.locale);

        match menu.name.get(self.locale).and_then(serde_json::Value::as_str) {
            Some(text) if !text.trim().is_empty() => text.to_owned(),
            _ if strict => String::new(),
            _ => translation(&menu.name, self.fallback_locale, self.fallback_locale),
        }
    }
}