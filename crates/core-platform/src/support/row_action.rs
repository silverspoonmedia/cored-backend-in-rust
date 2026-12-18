//! `App\Support\ListActions\QueryRowAction`: one button on a query-mode list row.
//!
//! Exactly one destination — SPA navigation (`route` + `params` + `query`), a public
//! `href` (`target`), or a mutation (`method` + `path`, optional `confirm`). The three
//! constructors refuse any other shape, because a row that carries two destinations leaves
//! the SPA guessing which one the author meant.
//!
//! This is *not* `ActionButton`, the older data-table button: that one is a server-rendered
//! control, and these are data the SPA turns into controls.

use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// `{ title, text }` shown before a mutation runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirm {
    pub title: String,
    pub text: String,
}

impl Confirm {
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Destination {
    Nav {
        route: String,
        params: BTreeMap<String, Value>,
        query: BTreeMap<String, Value>,
    },
    Href {
        href: String,
        target: Option<String>,
    },
    Mutate {
        method: String,
        path: String,
        confirm: Option<Confirm>,
    },
}

#[derive(Debug, Clone)]
pub struct QueryRowAction {
    pub key: String,
    pub label: String,
    pub icon: String,
    pub variant: String,
    pub destination: Destination,
}

impl QueryRowAction {
    /// `QueryRowAction::nav()`: a SPA route, with the params and query the router needs.
    pub fn nav(
        key: impl Into<String>,
        label: impl Into<String>,
        icon: impl Into<String>,
        variant: impl Into<String>,
        route: impl Into<String>,
        params: BTreeMap<String, Value>,
        query: BTreeMap<String, Value>,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            icon: icon.into(),
            variant: variant.into(),
            destination: Destination::Nav {
                route: route.into(),
                params,
                query,
            },
        }
    }

    /// `QueryRowAction::href()`: a link out of the app, `_blank` by default.
    pub fn href(
        key: impl Into<String>,
        label: impl Into<String>,
        icon: impl Into<String>,
        variant: impl Into<String>,
        href: impl Into<String>,
        target: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            icon: icon.into(),
            variant: variant.into(),
            destination: Destination::Href {
                href: href.into(),
                target: Some(target.into()),
            },
        }
    }

    /// `QueryRowAction::mutate()`: a `PUT`/`POST`/`DELETE` the SPA sends itself.
    pub fn mutate(
        key: impl Into<String>,
        label: impl Into<String>,
        icon: impl Into<String>,
        variant: impl Into<String>,
        method: impl Into<String>,
        path: impl Into<String>,
        confirm: Option<Confirm>,
    ) -> Self {
        let path = path.into();
        assert!(!path.is_empty(), "a mutating QueryRowAction needs a path");

        Self {
            key: key.into(),
            label: label.into(),
            icon: icon.into(),
            variant: variant.into(),
            destination: Destination::Mutate {
                method: method.into().to_uppercase(),
                path,
                confirm,
            },
        }
    }

    /// `QueryRowAction::toArray()`: the key order the SPA reads.
    pub fn to_array(&self) -> Value {
        let mut object = Map::new();
        object.insert("key".to_owned(), Value::String(self.key.clone()));
        object.insert("label".to_owned(), Value::String(self.label.clone()));
        object.insert("icon".to_owned(), Value::String(self.icon.clone()));
        object.insert("variant".to_owned(), Value::String(self.variant.clone()));

        match &self.destination {
            Destination::Nav { route, params, query } => {
                object.insert("route".to_owned(), Value::String(route.clone()));
                if !params.is_empty() {
                    object.insert("params".to_owned(), object_of(params));
                }
                if !query.is_empty() {
                    object.insert("query".to_owned(), object_of(query));
                }
            }
            Destination::Href { href, target } => {
                object.insert("href".to_owned(), Value::String(href.clone()));
                if let Some(target) = target {
                    object.insert("target".to_owned(), Value::String(target.clone()));
                }
            }
            Destination::Mutate { method, path, confirm } => {
                object.insert("method".to_owned(), Value::String(method.clone()));
                object.insert("path".to_owned(), Value::String(path.clone()));
                if let Some(confirm) = confirm {
                    let mut detail = Map::new();
                    detail.insert("title".to_owned(), Value::String(confirm.title.clone()));
                    detail.insert("text".to_owned(), Value::String(confirm.text.clone()));
                    object.insert("confirm".to_owned(), Value::Object(detail));
                }
            }
        }

        Value::Object(object)
    }
}

fn object_of(fields: &BTreeMap<String, Value>) -> Value {
    let mut object = Map::new();
    for (key, value) in fields {
        object.insert(key.clone(), value.clone());
    }

    Value::Object(object)
}

/// `QueryRowActionAttacher::attach()`: zip rendered rows with the models they came from.
///
/// The pair is positional: PHP resolves a builder per model and writes `actions` onto the
/// matching row, and a row whose model is missing gets `[]` rather than no key, so the SPA
/// never has to test for the field.
pub fn attach<F>(rows: &mut [Value], models: &[Value], mut resolve: F)
where
    F: FnMut(&Value) -> Vec<QueryRowAction>,
{
    for (index, row) in rows.iter_mut().enumerate() {
        let actions = match models.get(index) {
            Some(model) => resolve(model).iter().map(QueryRowAction::to_array).collect(),
            None => Vec::new(),
        };

        if let Value::Object(object) = row {
            object.insert("actions".to_owned(), Value::Array(actions));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_mutation_carries_its_confirm_and_uppercased_method() {
        let action = QueryRowAction::mutate(
            "toggle",
            "Deactivate",
            "pause",
            "secondary",
            "put",
            "currencies/IDR",
            Some(Confirm::new("Deactivate", "Stop using this currency?")),
        );

        assert_eq!(
            action.to_array(),
            json!({
                "key": "toggle",
                "label": "Deactivate",
                "icon": "pause",
                "variant": "secondary",
                "method": "PUT",
                "path": "currencies/IDR",
                "confirm": { "title": "Deactivate", "text": "Stop using this currency?" },
            })
        );
    }

    #[test]
    fn a_nav_omits_empty_params_and_query() {
        let action = QueryRowAction::nav(
            "open",
            "Open",
            "eye",
            "primary",
            "users.show",
            BTreeMap::new(),
            BTreeMap::new(),
        );

        assert_eq!(
            action.to_array(),
            json!({ "key": "open", "label": "Open", "icon": "eye", "variant": "primary", "route": "users.show" })
        );
    }

    #[test]
    fn attaching_keeps_rows_without_a_model_empty() {
        let mut rows = vec![json!({ "code": "IDR" }), json!({ "code": "USD" })];
        let models = vec![json!({ "code": "IDR" })];

        attach(&mut rows, &models, |model| {
            vec![QueryRowAction::mutate(
                "x",
                "X",
                "x",
                "primary",
                "PUT",
                model["code"].as_str().unwrap_or_default(),
                None,
            )]
        });

        assert_eq!(rows[0]["actions"].as_array().map(Vec::len), Some(1));
        assert_eq!(rows[1]["actions"], json!([]));
    }
}
