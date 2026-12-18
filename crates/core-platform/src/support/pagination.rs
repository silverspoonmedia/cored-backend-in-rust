//! `App\Support\ListQueryPaginator`: in-memory search, then one page slice.
//!
//! PHP may still load the whole catalog; the HTTP body is one page (default 10, capped at
//! 100). `search` is a flat substring over every non-null scalar in the row — arrays and
//! objects are walked, booleans and nulls never match — because the SPA's list boxes search
//! whatever the resource printed, not a declared column.

use serde_json::{Map, Value};

pub const DEFAULT_PER_PAGE: u32 = 10;
pub const MAX_PER_PAGE: u32 = 100;

/// One page of rows plus the `meta` PHP attaches to it.
#[derive(Debug, Clone)]
pub struct Page {
    pub rows: Vec<Value>,
    pub current_page: u32,
    pub last_page: u32,
    pub per_page: u32,
    pub total: usize,
}

impl Page {
    /// `ListQueryPaginator::meta()`.
    pub fn meta(&self) -> Value {
        let mut object = Map::new();
        object.insert("current_page".to_owned(), Value::from(self.current_page));
        object.insert("last_page".to_owned(), Value::from(self.last_page));
        object.insert("per_page".to_owned(), Value::from(self.per_page));
        object.insert("total".to_owned(), Value::from(self.total));
        object.insert("has_more".to_owned(), Value::Bool(self.current_page < self.last_page));

        Value::Object(object)
    }
}

/// The list parameters, read from the query string.
///
/// Names are `search`, `per_page`, and `page` — PHP reads them through `$request->input()`, so
/// a form-encoded body would reach them too; a list request has no body, and a typed struct
/// keeps the read honest without a bespoke lookup per handler.
#[laravel::query]
#[derive(Default)]
pub struct ListQuery {
    search: Option<String>,
    per_page: Option<i64>,
    page: Option<i64>,
}

impl ListQuery {
    /// The parameters a handler already read from its own query object.
    pub fn new(search: Option<String>, per_page: Option<i64>, page: Option<i64>) -> Self {
        Self { search, per_page, page }
    }
}

/// `ListQueryPaginator::paginate()`: filter, then slice the page the request asks for.
pub fn paginate(rows: &[Value], query: &ListQuery) -> Page {
    let filtered = filter(rows, query);
    let per_page = per_page(query);
    let page = query.page.unwrap_or(1).max(1) as u32;

    let total = filtered.len();
    let last_page = (total.div_ceil(per_page as usize) as u32).max(1);
    let offset = ((page - 1) as usize) * per_page as usize;
    let rows = filtered.into_iter().skip(offset).take(per_page as usize).collect();

    Page {
        rows,
        current_page: page,
        last_page,
        per_page,
        total,
    }
}

/// `ListQueryPaginator::filter()`: `search` empty means every row, in order.
pub fn filter(rows: &[Value], query: &ListQuery) -> Vec<Value> {
    let search = query.search.as_deref().unwrap_or_default().trim().to_owned();
    if search.is_empty() {
        return rows.to_vec();
    }

    let needle = search.to_lowercase();

    rows.iter().filter(|row| row_matches(row, &needle)).cloned().collect()
}

/// `ListQueryPaginator::perPage()`: clamped to `1..=100`, and `0`/garbage means the default.
pub fn per_page(query: &ListQuery) -> u32 {
    match query.per_page {
        Some(value) if value > 0 => (value.min(i64::from(MAX_PER_PAGE)) as u32).max(1),
        _ => DEFAULT_PER_PAGE,
    }
}

fn row_matches(value: &Value, needle: &str) -> bool {
    match value {
        Value::Array(items) => items.iter().any(|item| row_matches(item, needle)),
        Value::Object(map) => map.values().any(|item| row_matches(item, needle)),
        // `null` and a boolean are never searchable text in PHP's walk.
        Value::Null | Value::Bool(_) => false,
        Value::String(text) => text.to_lowercase().contains(needle),
        Value::Number(number) => number.to_string().contains(needle),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn query(search: Option<&str>, per_page: Option<i64>, page: Option<i64>) -> ListQuery {
        ListQuery {
            search: search.map(str::to_owned),
            per_page,
            page,
        }
    }

    fn rows(count: usize) -> Vec<Value> {
        (0..count)
            .map(|index| json!({ "code": format!("C{index:03}") }))
            .collect()
    }

    #[test]
    fn defaults_to_the_first_ten_rows() {
        let page = paginate(&rows(25), &query(None, None, None));

        assert_eq!(page.per_page, 10);
        assert_eq!(page.current_page, 1);
        assert_eq!(page.last_page, 3);
        assert_eq!(page.total, 25);
        assert_eq!(page.rows.len(), 10);
        assert_eq!(
            page.meta(),
            json!({ "current_page": 1, "last_page": 3, "per_page": 10, "total": 25, "has_more": true })
        );
    }

    #[test]
    fn the_last_page_has_no_more() {
        let page = paginate(&rows(25), &query(None, None, Some(3)));

        assert_eq!(page.rows.len(), 5);
        assert_eq!(page.meta()["has_more"], json!(false));
    }

    #[test]
    fn an_empty_catalog_has_one_page() {
        let page = paginate(&[], &query(None, None, None));

        assert_eq!(page.last_page, 1, "LengthAwarePaginator::lastPage() floors at one");
        assert_eq!(page.rows.len(), 0);
        assert_eq!(page.meta()["has_more"], json!(false));
    }

    #[test]
    fn a_page_past_the_end_holds_no_more() {
        let page = paginate(&rows(25), &query(None, None, Some(9)));

        assert_eq!(page.current_page, 9);
        assert_eq!(page.rows.len(), 0);
        assert_eq!(page.meta()["has_more"], json!(false));
    }

    #[test]
    fn per_page_is_clamped_and_search_is_flat() {
        let page = paginate(&rows(250), &query(Some("C24"), Some(1000), Some(1)));

        assert_eq!(page.per_page, 100);
        assert_eq!(page.total, 10);
        assert_eq!(page.rows[0]["code"], "C240");
        assert_eq!(page.last_page, 1);

        assert_eq!(per_page(&query(None, Some(0), None)), DEFAULT_PER_PAGE);
        assert_eq!(per_page(&query(None, Some(-4), None)), DEFAULT_PER_PAGE);
        assert_eq!(per_page(&query(None, Some(7), None)), 7);
    }

    #[test]
    fn booleans_and_nulls_never_match() {
        let rows = vec![json!({ "active": true, "name": null, "nested": { "label": "Hello" } })];

        assert_eq!(filter(&rows, &query(Some("true"), None, None)).len(), 0);
        assert_eq!(filter(&rows, &query(Some("null"), None, None)).len(), 0);
        assert_eq!(filter(&rows, &query(Some("HELLO"), None, None)).len(), 1);
    }
}
