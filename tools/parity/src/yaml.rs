use serde_json::{Value, json};

/// Minimal YAML subset parser for parity cases.
///
/// Supports block maps, block sequences, nested indentation, quoted and plain
/// scalars, and simple flow collections (`[a, b]`, `{k: v}`). Nothing else —
/// enough for `cases/*.yml` while keeping the harness dependency-free. A full
/// YAML parser would accept shapes the case files must not use (anchors,
/// multi-document streams), so the restriction is deliberate.
pub fn parse(source: &str) -> Result<Value, String> {
    let mut lines = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        if raw.starts_with('\t') {
            return Err(format!("line {}: tabs are not allowed for indentation", index + 1));
        }
        let stripped = strip_comment(raw);
        if stripped.trim().is_empty() {
            continue;
        }
        let indent = stripped.chars().take_while(|c| *c == ' ').count();
        lines.push(Line {
            number: index + 1,
            indent,
            text: stripped[indent..].trim_end().to_owned(),
        });
    }

    if lines.is_empty() {
        return Ok(Value::Null);
    }
    let mut cursor = 0;
    parse_block(&lines, &mut cursor, lines[0].indent)
}

struct Line {
    number: usize,
    indent: usize,
    text: String,
}

fn strip_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '#' if !in_single && !in_double && (i == 0 || chars[i - 1].is_whitespace()) => {
                let byte_index = line.char_indices().nth(i).map(|(b, _)| b).unwrap_or(line.len());
                return &line[..byte_index];
            }
            _ => {}
        }
        i += 1;
    }
    line
}

fn parse_block(lines: &[Line], cursor: &mut usize, indent: usize) -> Result<Value, String> {
    if *cursor >= lines.len() {
        return Ok(Value::Null);
    }
    if is_sequence_item(&lines[*cursor].text) {
        parse_sequence(lines, cursor, indent)
    } else {
        parse_mapping(lines, cursor, indent)
    }
}

fn is_sequence_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// Folded (`>`) and literal (`|`) block scalars: every deeper-indented line
/// belongs to the value. Folded joins lines with a space, literal keeps them.
fn consume_block_scalar(lines: &[Line], cursor: &mut usize, parent_indent: usize, folded: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    while *cursor < lines.len() && lines[*cursor].indent > parent_indent {
        parts.push(lines[*cursor].text.trim_end().to_owned());
        *cursor += 1;
    }
    if folded { parts.join(" ") } else { parts.join("\n") }
}

fn parse_sequence(lines: &[Line], cursor: &mut usize, indent: usize) -> Result<Value, String> {
    let mut items = Vec::new();
    while *cursor < lines.len() {
        let line = &lines[*cursor];
        if line.indent != indent || !is_sequence_item(&line.text) {
            break;
        }

        let rest = line.text[1..].trim_start().to_owned();
        let dash_column = indent;
        *cursor += 1;

        if rest.is_empty() {
            if *cursor < lines.len() && lines[*cursor].indent > dash_column {
                items.push(parse_block(lines, cursor, lines[*cursor].indent)?);
            } else {
                items.push(Value::Null);
            }
            continue;
        }

        // `- key: value` opens an inline mapping whose remaining keys sit at the
        // column the key starts on (dash + space).
        let after_dash = &line.text[1..];
        let spaces = after_dash.len() - after_dash.trim_start().len();
        if split_key_value(&rest).is_some() {
            let key_column = dash_column + 1 + spaces;
            let mut map = serde_json::Map::new();
            let (key, value) = split_key_value(&rest).expect("checked above");
            let key = key.to_owned();
            let first = parse_scalar_or_nested(value, lines, cursor, key_column)?;
            map.insert(key, first);

            while *cursor < lines.len()
                && lines[*cursor].indent == key_column
                && !is_sequence_item(&lines[*cursor].text)
            {
                let line = &lines[*cursor];
                let Some((key, value)) = split_key_value(&line.text) else {
                    break;
                };
                let key = key.to_owned();
                *cursor += 1;
                let nested = parse_scalar_or_nested(value, lines, cursor, key_column)?;
                map.insert(key, nested);
            }

            items.push(Value::Object(map));
            continue;
        }

        items.push(parse_scalar(&rest, line.number)?);
    }
    Ok(Value::Array(items))
}

fn parse_mapping(lines: &[Line], cursor: &mut usize, indent: usize) -> Result<Value, String> {
    let mut map = serde_json::Map::new();
    while *cursor < lines.len() {
        let line = &lines[*cursor];
        if line.indent != indent {
            break;
        }
        if is_sequence_item(&line.text) {
            break;
        }
        let Some((key, value)) = split_key_value(&line.text) else {
            return Err(format!("line {}: expected `key: value`", line.number));
        };
        let key = key.to_owned();
        let number = line.number;
        *cursor += 1;
        if value.trim() == ">" || value.trim() == "|" {
            let folded = consume_block_scalar(lines, cursor, indent, value.trim() == ">");
            map.insert(key, Value::String(folded));
            continue;
        }
        if value.is_empty()
            && *cursor < lines.len()
            && is_sequence_item(&lines[*cursor].text)
            && lines[*cursor].indent >= indent
        {
            // `key:` followed by `- item`, at either the same indent or deeper.
            let child_indent = lines[*cursor].indent;
            let nested = parse_sequence(lines, cursor, child_indent)?;
            map.insert(key, nested);
            continue;
        }
        let nested = parse_scalar_or_nested(value, lines, cursor, indent).map_err(|err| {
            if err.contains("inline collection") {
                format!("line {number}: {err}")
            } else {
                err
            }
        })?;
        map.insert(key, nested);
    }
    Ok(Value::Object(map))
}

/// A value is either inline (`key: 1`) or opens a block on the next,
/// deeper-indented line.
fn parse_scalar_or_nested(
    inline: &str,
    lines: &[Line],
    cursor: &mut usize,
    parent_indent: usize,
) -> Result<Value, String> {
    let inline = inline.trim();
    if !inline.is_empty() {
        return parse_scalar(inline, 0);
    }
    if *cursor < lines.len() && lines[*cursor].indent > parent_indent {
        return parse_block(lines, cursor, lines[*cursor].indent);
    }
    Ok(Value::Null)
}

fn split_key_value(text: &str) -> Option<(&str, &str)> {
    let mut in_single = false;
    let mut in_double = false;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            ':' if !in_single && !in_double => {
                let next_is_space = chars.get(i + 1).map(|c| c.is_whitespace()).unwrap_or(true);
                if next_is_space {
                    let key_end = text.char_indices().nth(i).map(|(b, _)| b).unwrap_or(text.len());
                    let key = text[..key_end].trim().trim_matches('"');
                    let rest = &text[key_end + 1..];
                    return Some((key, rest.trim_start()));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_scalar(text: &str, line_number: usize) -> Result<Value, String> {
    let text = text.trim();
    if text.is_empty() || text == "~" || text == "null" {
        return Ok(Value::Null);
    }
    if text == "true" {
        return Ok(Value::Bool(true));
    }
    if text == "false" {
        return Ok(Value::Bool(false));
    }
    if let Ok(number) = text.parse::<i64>() {
        return Ok(json!(number));
    }
    if let Ok(number) = text.parse::<f64>() {
        return Ok(json!(number));
    }
    let quoted = (text.starts_with('"') && text.ends_with('"') && text.len() >= 2)
        || (text.starts_with('\'') && text.ends_with('\'') && text.len() >= 2);
    if quoted {
        return Ok(Value::String(text[1..text.len() - 1].to_owned()));
    }
    if (text.starts_with('[') && text.ends_with(']')) || (text.starts_with('{') && text.ends_with('}')) {
        return parse_flow(text, line_number);
    }
    Ok(Value::String(text.to_owned()))
}

/// Flow collection (`[users]`, `{a: 1}`) — enough for the short lists cases use.
fn parse_flow(text: &str, line_number: usize) -> Result<Value, String> {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return Ok(value);
    }
    let inner = &text[1..text.len() - 1];
    let parts = split_flow(inner);
    if text.starts_with('[') {
        let mut items = Vec::new();
        for part in parts {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            items.push(parse_scalar(part, line_number)?);
        }
        return Ok(Value::Array(items));
    }
    let mut map = serde_json::Map::new();
    for part in parts {
        let Some((key, value)) = split_key_value(part.trim()) else {
            return Err(format!("line {line_number}: flow map entry is not `key: value`"));
        };
        let key = key.trim().trim_matches('"').to_owned();
        map.insert(key, parse_scalar(value, line_number)?);
    }
    Ok(Value::Object(map))
}

fn split_flow(inner: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0;
    let mut in_single = false;
    let mut in_double = false;
    for c in inner.chars() {
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '[' | '{' if !in_single && !in_double => depth += 1,
            ']' | '}' if !in_single && !in_double => depth -= 1,
            ',' if depth == 0 && !in_single && !in_double => {
                parts.push(current.trim().to_owned());
                current.clear();
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_owned());
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_nested_maps_lists_and_scalars() {
        let source = r#"
name: login-happy
request:
  method: POST
  path: /api/v1/auth/login
  headers:
    X-SPA-Origin: "1"
    Accept: application/json
  json:
    email: admin@example.com
    password: "123456789"
auth: guest
expect:
  status: 200
  body:
    status: success
state:
  tables: [users, roles]
"#;

        let parsed = parse(source).expect("parse");
        assert_eq!(parsed["name"], json!("login-happy"));
        assert_eq!(parsed["request"]["method"], json!("POST"));
        assert_eq!(parsed["request"]["headers"]["X-SPA-Origin"], json!("1"));
        assert_eq!(parsed["request"]["json"]["password"], json!("123456789"));
        assert_eq!(parsed["expect"]["status"], json!(200));
        assert_eq!(parsed["state"]["tables"], json!(["users", "roles"]));
    }

    #[test]
    fn parses_sequence_of_maps() {
        let source = r#"
steps:
  - type: request
    method: GET
    path: /api/v1/auth/me
  - type: request
    method: GET
    path: /api/v1/notifications
"#;
        let parsed = parse(source).expect("parse");
        assert_eq!(parsed["steps"].as_array().map(Vec::len), Some(2));
        assert_eq!(parsed["steps"][1]["path"], json!("/api/v1/notifications"));
    }

    #[test]
    fn parses_sequence_after_key_at_same_indent() {
        let source = "items:\n- a\n- b\n";
        let parsed = parse(source).expect("parse");
        assert_eq!(parsed["items"], json!(["a", "b"]));
    }

    #[test]
    fn nested_sequence_inside_sequence_item() {
        let source = r#"
routes:
  - path: /a
    methods: [GET, POST]
  - path: /b
"#;
        let parsed = parse(source).expect("parse");
        assert_eq!(parsed["routes"][0]["methods"], json!(["GET", "POST"]));
        assert_eq!(parsed["routes"][1]["path"], json!("/b"));
    }

    #[test]
    fn parses_the_baseline_case_file() {
        let source = include_str!("../cases/00-secure-defaults.yml");
        let parsed = parse(source).expect("parse baseline case");
        assert_eq!(parsed["name"], json!("secure-defaults"), "parsed: {parsed}");
        let steps = parsed["steps"].as_array().unwrap_or_else(|| panic!("parsed: {parsed}"));
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["method"], json!("GET"));
        assert_eq!(steps[0]["path"], json!("/api/v1/currencies"));
        assert_eq!(steps[0]["expect_status"], json!(401));
    }

    #[test]
    fn comments_and_blank_lines_are_ignored() {
        let source = "# a comment\n\nkey: value  # trailing\n";
        let parsed = parse(source).expect("parse");
        assert_eq!(parsed["key"], json!("value"));
    }

    #[test]
    fn booleans_numbers_and_nulls() {
        let source = "a: true\nb: false\nc: 42\nd: 1.5\ne: null\nf: ~\n";
        let parsed = parse(source).expect("parse");
        assert_eq!(parsed["a"], json!(true));
        assert_eq!(parsed["b"], json!(false));
        assert_eq!(parsed["c"], json!(42));
        assert_eq!(parsed["d"], json!(1.5));
        assert_eq!(parsed["e"], Value::Null);
        assert_eq!(parsed["f"], Value::Null);
    }
}
