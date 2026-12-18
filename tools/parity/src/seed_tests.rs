use crate::{canonical_rows, compare_dumps};
use serde_json::{Value, json};

fn row(id: &str) -> Value {
    json!({ "id": id, "name": "x" })
}

#[test]
fn identical_tables_pass_regardless_of_object_key_order() {
    let php = json!({ "roles": [{ "name": "x", "id": "a" }] });
    let rust = json!({ "roles": [{ "id": "a", "name": "x" }] });
    let report = compare_dumps(&php, &rust);
    assert!(report.as_object().map(|m| m.is_empty()).unwrap_or(false), "{report}");
}

#[test]
fn identical_tables_pass_regardless_of_row_order() {
    let php = json!({ "roles": [row("a"), row("b")] });
    let rust = json!({ "roles": [row("b"), row("a")] });
    let report = compare_dumps(&php, &rust);
    assert!(report.as_object().map(|m| m.is_empty()).unwrap_or(false), "{report}");
}

#[test]
fn a_missing_row_is_reported_on_the_rust_side_only() {
    let php = json!({ "roles": [row("a"), row("b")] });
    let rust = json!({ "roles": [row("a")] });
    let report = compare_dumps(&php, &rust);
    let table = &report["roles"];
    assert_eq!(table["missing_in_rust"].as_array().map(Vec::len), Some(1));
    assert_eq!(table["extra_in_rust"].as_array().map(Vec::len), Some(0));
}

#[test]
fn an_extra_row_is_reported_on_the_rust_side_only() {
    let php = json!({ "roles": [row("a")] });
    let rust = json!({ "roles": [row("a"), row("b")] });
    let report = compare_dumps(&php, &rust);
    let table = &report["roles"];
    assert_eq!(table["missing_in_rust"].as_array().map(Vec::len), Some(0));
    assert_eq!(table["extra_in_rust"].as_array().map(Vec::len), Some(1));
}

#[test]
fn a_table_missing_from_one_side_is_a_failure() {
    let php = json!({ "roles": [row("a")] });
    let rust = json!({});
    let report = compare_dumps(&php, &rust);
    assert_eq!(report["roles"]["missing_in_rust"].as_array().map(Vec::len), Some(1));
}

#[test]
fn canonical_rows_are_sorted_by_content() {
    let value = json!([{ "id": "b" }, { "id": "a" }]);
    let rows = canonical_rows(&value);
    assert!(rows[0].contains("\"a\""));
    assert!(rows[1].contains("\"b\""));
}
