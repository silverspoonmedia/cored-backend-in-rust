//! `Support\MenuAncestorChain` and `Support\NavigationTreeFilter`.
//!
//! The chain resolves a menu's breadcrumb root → parent, including soft-deleted rows so a
//! trashed recovery screen stays unambiguous. The filter keeps a matching node's ancestors as
//! context markers, which is why a search for a child still shows the header it lives under.

use crate::model::{MenuRow, translation};

/// `MenuAncestorChain::catalog()` / `ancestors()` / `path()` over rows a caller already loaded.
pub struct MenuAncestorChain<'a> {
    rows: &'a [MenuRow],
}

impl<'a> MenuAncestorChain<'a> {
    pub fn new(rows: &'a [MenuRow]) -> Self {
        Self { rows }
    }

    /// `ancestors($menu)`: root → immediate parent, the menu itself excluded.
    pub fn ancestors(&self, menu: &MenuRow, fallback_locale: &str) -> Vec<AncestorNode> {
        let mut chain = Vec::new();
        let mut parent_id = menu.parent_id.clone();

        while let Some(id) = parent_id {
            let Some(parent) = self.rows.iter().find(|row| row.id == id) else {
                break;
            };

            chain.push(AncestorNode {
                id: parent.id.clone(),
                name: translation(&parent.name, fallback_locale, fallback_locale),
                kind: parent.kind.clone(),
                is_trashed: parent.is_trashed(),
            });

            parent_id = parent.parent_id.clone();
        }

        chain.reverse();
        chain
    }

    /// `path($menu)`: `Root › Section › Parent`, the same names the chain carries.
    pub fn path(&self, menu: &MenuRow, fallback_locale: &str) -> String {
        self.ancestors(menu, fallback_locale)
            .into_iter()
            .map(|node| node.name)
            .collect::<Vec<_>>()
            .join(" › ")
    }
}

/// One `ancestor_chain` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AncestorNode {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub is_trashed: bool,
}

/// `NavigationTreeFilter`: a presented tree filtered by a search term.
pub struct NavigationTreeFilter;

impl NavigationTreeFilter {
    /// `filter($tree, $query)`: every node whose own fields or any descendant matches.
    pub fn filter(tree: &[serde_json::Value], query: &str) -> Vec<serde_json::Value> {
        let needle = normalize(query);
        if needle.is_empty() {
            return tree.to_vec();
        }

        tree.iter().filter_map(|node| Self::filter_node(node, &needle)).collect()
    }

    fn filter_node(node: &serde_json::Value, needle: &str) -> Option<serde_json::Value> {
        let mut filtered = node.clone();
        let children = node.get("children").and_then(serde_json::Value::as_array);

        let kept: Vec<serde_json::Value> = children
            .map(|children| {
                children
                    .iter()
                    .filter_map(|child| Self::filter_node(child, needle))
                    .collect()
            })
            .unwrap_or_default();

        if !Self::matches(node, needle) && kept.is_empty() {
            return None;
        }

        if let serde_json::Value::Object(object) = &mut filtered {
            object.insert("children".to_owned(), serde_json::Value::Array(kept));
        }

        Some(filtered)
    }

    fn matches(node: &serde_json::Value, needle: &str) -> bool {
        ["name", "description", "route"].iter().any(|field| {
            node.get(*field)
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.is_empty())
                .is_some_and(|value| normalize(value).contains(needle))
        })
    }
}

/// `mb_strtolower(trim($value))`.
fn normalize(value: &str) -> String {
    value.trim().to_lowercase()
}
