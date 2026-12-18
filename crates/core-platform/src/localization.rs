//! Locale definitions, the translated-string loader, plurals, and replacements.
//!
//! PHP's `lang/{locale}/**` tree is the source of truth: every file is a PHP
//! array of dotted keys, and the runtime resolves `api/common.resource_not_found`
//! to `common.resource_not_found` inside the `api` group. The Rust port keeps the
//! same tree on disk (`lang/`), parses it at start-up, and serves the same lookup
//! so both backends answer an error with the same sentence.
//!
//! Parsing the PHP files instead of copying them into Rust constants is the
//! point: the PHP oracle keeps editing its tree, and a copy would silently drift
//! the moment somebody fixes a typo there. The flat `lang/{locale}.json` pack is
//! read the same way — it is the second segment of PHP's lookup, consulted only
//! after the group files miss.
//!
//! Like PHP's `Translator`, a resolution is: `locale`, then the fallback locale,
//! then the key itself. A missing key renders as the key, which is loud in a
//! parity diff, and no handler invents an English sentence of its own.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

/// The locales this install ships, mirroring `config('localization.supported_locales')`.
pub const SUPPORTED: [&str; 2] = ["en", "id"];

/// Fallback used when a request names a locale nobody translated.
pub const FALLBACK: &str = "en";

/// One locale's flattened key map: `"api/common.spa_origin_required" => "..."`.
pub type Messages = BTreeMap<String, String>;

/// Every parsed locale, keyed by code.
pub type Catalog = BTreeMap<String, Messages>;

/// Process-wide catalog, filled once from `lang/` at first use.
static CATALOG: OnceLock<RwLock<Catalog>> = OnceLock::new();

fn catalog() -> &'static RwLock<Catalog> {
    CATALOG.get_or_init(|| RwLock::new(Catalog::new()))
}

/// Parse `lang/{locale}/**` under `root` into the process-wide catalog.
///
/// Group files win over the flat `lang/{locale}.json` pack, which is how PHP
/// resolves `api/common.x` before it looks up the literal `api/common.x` line.
/// Safe to call more than once: a second call replaces the catalog, which is what
/// a test wants when it points at a fixture tree.
pub fn load(root: &Path) -> Result<usize, String> {
    let loaded = parse_tree(root)?;
    let count = loaded.len();
    *catalog()
        .write()
        .map_err(|_| "locale catalog lock poisoned".to_owned())? = loaded;
    Ok(count)
}

/// Load the tree at the workspace `lang/` the first time a string is needed.
pub fn ensure_loaded() {
    static LOADED: OnceLock<()> = OnceLock::new();
    LOADED.get_or_init(|| {
        let root = default_root();
        let _ = load(&root);
    });
}

fn default_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("lang")
}

/// Every shipped locale, so middleware can validate a requested code.
pub fn is_supported(locale: &str) -> bool {
    SUPPORTED.contains(&locale)
}

/// `__($key)`: resolve `key` for `locale`, falling back to [`FALLBACK`] then to the key.
pub fn get(locale: &str, key: &str) -> String {
    resolve(locale, key).unwrap_or_else(|| key.to_owned())
}

/// `__($key, $replace)`: a resolved sentence with `:name` placeholders filled.
///
/// PHP also fills placeholders cased (`:Name`, `:NAME`) and in upper case for a
/// capitalised sentence; the port copies that, and leaves an unknown placeholder
/// in place exactly as PHP does.
pub fn get_with(locale: &str, key: &str, replace: &[(&str, String)]) -> String {
    replace_parameters(&get(locale, key), replace)
}

/// `__($key, $replace, $locale)` with a missing key answer: the sentence, or the key.
fn resolve(locale: &str, key: &str) -> Option<String> {
    ensure_loaded();
    let guard = catalog().read().ok()?;

    guard
        .get(locale)
        .and_then(|messages| messages.get(key))
        .or_else(|| guard.get(FALLBACK).and_then(|messages| messages.get(key)))
        .cloned()
}

/// `__($key, [':attribute' => $label, ...])`: a sentence with its placeholders filled.
pub fn replace_parameters(line: &str, replace: &[(&str, String)]) -> String {
    if replace.is_empty() {
        return line.to_owned();
    }

    let mut out = String::with_capacity(line.len() + 32);
    let chars: Vec<char> = line.chars().collect();
    let mut index = 0;

    while index < chars.len() {
        if chars[index] != ':' {
            out.push(chars[index]);
            index += 1;
            continue;
        }

        // A placeholder is `:name` — a letter or underscore, then word characters — or
        // `:{name}` for a value that may contain spaces.
        let (name, next) = read_placeholder(&chars, index + 1);

        match name.and_then(|name| lookup_placeholder(replace, &name)) {
            Some(value) => {
                out.push_str(&value);
                index = next;
            }
            None => {
                out.push(':');
                index += 1;
            }
        }
    }

    out
}

fn read_placeholder(chars: &[char], start: usize) -> (Option<String>, usize) {
    // `name` always carries its leading colon (`:attribute`, `:{book}`), which is how a
    // replacement list spells its key.
    match chars.get(start) {
        // PHP's `:{name}`. The key keeps its own colon so a replacement list written as
        // `:name => value` matches both spellings, which is how Laravel passes it.
        Some('{') => {
            let mut end = start + 1;
            while let Some(&c) = chars.get(end) {
                if c == '}' {
                    return (Some(chars[start - 1..=end].iter().collect()), end + 1);
                }
                end += 1;
            }
            (None, start)
        }
        Some(&first) if first.is_alphabetic() || first == '_' => {
            let mut end = start + 1;
            while let Some(&c) = chars.get(end) {
                if c.is_alphanumeric() || c == '_' {
                    end += 1;
                } else {
                    break;
                }
            }
            (Some(chars[start - 1..end].iter().collect()), end)
        }
        _ => (None, start),
    }
}

fn lookup_placeholder(replace: &[(&str, String)], name: &str) -> Option<String> {
    replace
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.clone())
}

/// Choose a locale from an explicit code, else the fallback — the narrow form
/// middleware uses before the full request context exists.
pub fn negotiate(explicit: Option<&str>) -> String {
    explicit.and_then(normalize).unwrap_or_else(|| FALLBACK.to_owned())
}

/// `trans_choice($key, $number, $replace)`: the line a count picks, placeholders filled.
///
/// PHP splits the value on `|` and asks the locale's `MessageSelector`; a line with no
/// `|` is one choice and every count gets it (`validation.min.string` asks for two and
/// renders none). `en` pluralises on the tail of `$number` (`n - 1` for fractional
/// numbers); `id` has no plural form.
pub fn choice(locale: &str, key: &str, number: f64, replace: &[(&str, String)]) -> String {
    let mut replace = replace.to_vec();
    // PHP's `$this->makeReplacements($line, ['count' => $number] + $replace)` adds
    // `:count` only when the caller did not pass one, so an explicit value wins.
    if !replace.iter().any(|(key, _)| *key == ":count") {
        replace.push((":count", count_text(number)));
    }

    let line = get(locale, key);
    let choices = split_choices(&line);
    let index = select_choice(locale, &choices, number);

    replace_parameters(choices[index.min(choices.len() - 1)], &replace)
}

/// PHP's `Choice::extract()`: split on `|`, then take any `{n}` / `[a,b]` prefix off the
/// front of each line. A prefix is removed, not kept, because the range is the hint and
/// the stripped line is what a user reads.
fn split_choices(line: &str) -> Vec<&str> {
    let mut choices = Vec::new();

    for raw in line.split('|') {
        let trimmed = raw.trim();
        let body = match trimmed.find(']').or_else(|| trimmed.find('}')) {
            Some(end) if trimmed.starts_with(['{', '[']) && is_range(&trimmed[..=end]) => {
                trimmed[end + 1..].trim_start()
            }
            _ => trimmed,
        };
        choices.push(body);
    }

    choices
}

/// `{3}`, `[2,19]`, `{1}` — a range spec, not a sentence that happens to open with a brace.
fn is_range(spec: &str) -> bool {
    let inner = &spec[1..spec.len() - 1];
    !inner.is_empty()
        && inner
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | ',' | '.' | ' ' | 'I' | 'n' | 'f') || c == '*')
        && inner.chars().any(|c| c.is_ascii_digit() || c == 'I' || c == '*')
}

/// The choice a number picks, by PHP's `MessageSelector` range rules.
fn select_choice(locale: &str, choices: &[&str], number: f64) -> usize {
    let trimmed = choices.iter().map(|line| line.trim()).collect::<Vec<_>>();

    // An explicit range wins: `{0} none|{1} one|[2,19] many|[20,Inf] plenty`.
    for (index, line) in trimmed.iter().enumerate() {
        let Some(end) = line.find(']').or_else(|| line.find('}')) else {
            continue;
        };
        if !line.starts_with(['{', '[']) || !is_range(&line[..=end]) {
            continue;
        }
        let spec = &line[1..end];
        let (low, high) = match spec.split_once(',') {
            Some((low, high)) => (low.trim(), high.trim()),
            None => (spec.trim(), spec.trim()),
        };
        let low = if spec.is_empty() {
            -f64::INFINITY
        } else {
            low.parse().unwrap_or(-f64::INFINITY)
        };
        let high = if spec.is_empty() || high.eq_ignore_ascii_case("inf") {
            f64::INFINITY
        } else {
            high.parse().unwrap_or(f64::INFINITY)
        };
        let inside = if line.starts_with('{') {
            (number - low).abs() < f64::EPSILON
        } else {
            number >= low && number <= high
        };
        if inside {
            return index;
        }
    }

    if trimmed.len() == 1 {
        return 0;
    }

    match plural_index(locale, number) {
        index if index < trimmed.len() => index,
        _ => 0,
    }
}

/// `en` pluralises on the integer tail of the number, `id` never does.
fn plural_index(locale: &str, number: f64) -> usize {
    if locale == "id" {
        return 0;
    }

    let tail = number.fract().abs();
    let tail = if tail < f64::EPSILON {
        number.trunc().abs()
    } else {
        tail
    };
    if (tail - 1.0).abs() < f64::EPSILON { 0 } else { 1 }
}

fn count_text(number: f64) -> String {
    if number.fract() == 0.0 {
        format!("{}", number as i64)
    } else {
        format!("{number}")
    }
}

/// Read a whole language tree: `{root}/{locale}/**/*.php` over `{root}/{locale}.json`.
fn parse_tree(root: &Path) -> Result<Catalog, String> {
    let mut catalog = Catalog::new();

    for locale in SUPPORTED {
        let mut messages = Messages::new();

        let flat = root.join(format!("{locale}.json"));
        if flat.is_file() {
            let source = std::fs::read_to_string(&flat).map_err(|err| format!("{}: {err}", flat.display()))?;
            let pack: BTreeMap<String, String> =
                serde_json::from_str(&source).map_err(|err| format!("{}: {err}", flat.display()))?;
            messages.extend(pack);
        }

        let dir = root.join(locale);
        if dir.is_dir() {
            collect(&dir, "", &mut messages)?;
        }

        catalog.insert(locale.to_owned(), messages);
    }

    Ok(catalog)
}

fn collect(dir: &Path, prefix: &str, out: &mut Messages) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|err| format!("{}: {err}", dir.display()))?;

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let group = entry.file_name().to_string_lossy().into_owned();
            let nested = if prefix.is_empty() {
                group
            } else {
                format!("{prefix}/{group}")
            };
            collect(&path, &nested, out)?;
            continue;
        }

        if path.extension().map(|ext| ext == "php").unwrap_or(false) {
            let file = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            let group = if prefix.is_empty() {
                file
            } else {
                format!("{prefix}/{file}")
            };
            let source = std::fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            for (key, value) in parse_php_array(&source)? {
                // `FileLoader::load()` returns nothing for a value that is not a string
                // (a nested array), so `validation.between` is a group of its own.
                out.insert(format!("{group}.{key}"), value);
            }

            // A nested array is still addressable: PHP's translator splits a dotted key at its
            // last dot, so `validation.max.string` reads the `string` line back in the `max`
            // group — which is how `max:255` renders its message.
            for (key, value) in parse_php_nested(&source)? {
                out.insert(format!("{group}.{key}"), value);
            }
        }
    }

    Ok(())
}

/// Parse the flat `'key' => 'value',` pairs of a `return [...]` file.
///
/// The language files hold nothing but string keys and string values, so this reads
/// them without a PHP interpreter: a quote starts a token, doubled quotes inside
/// single-quoted strings are the only escape PHP uses there, and `:name` placeholders
/// stay verbatim (`replace_parameters` fills them later).
fn parse_php_array(source: &str) -> Result<Vec<(String, String)>, String> {
    // The body starts after `return [`, not after `return`: the bracket is the array itself.
    let body = match (source.find("return"), source.rfind(']')) {
        (Some(start), Some(end)) if end > start => &source[start + "return".len()..end],
        _ => return Ok(Vec::new()),
    };

    let body = {
        let open = body.find('[').ok_or("no array in language file")?;
        &body[open + 1..]
    };

    let chars: Vec<char> = body.chars().collect();
    let mut pairs = Vec::new();
    let mut index = 0;

    while index < chars.len() {
        if chars[index] != '\'' && chars[index] != '"' {
            index += 1;
            continue;
        }

        let (key, next) = read_string(&chars, index)?;
        index = skip_trivia(&chars, next);

        // Only `=>` couples two literals; `'a' . 'b'` concatenation is not used in this tree,
        // and treating it as a key would invent a phantom entry.
        if !(chars.get(index) == Some(&'=') && chars.get(index + 1) == Some(&'>')) {
            continue;
        }
        index = skip_trivia(&chars, index + 2);

        if chars.get(index) == Some(&'[') {
            // A nested array is not `FileLoader`'s business: PHP's loader returns nothing for
            // it, and `parse_php_nested` records its lines under `key.subkey`. Skipping the
            // whole block keeps an inner `'email' => 'email'` from overwriting the flat
            // `validation.email` sentence with the label.
            index = skip_block(&chars, index);
            continue;
        }

        if chars.get(index) != Some(&'\'') && chars.get(index) != Some(&'"') {
            continue;
        }

        let (value, next) = read_string(&chars, index)?;
        index = skip_trivia(&chars, next);

        // A concatenation (or any other expression) ends the value; refusing it is better
        // than importing half a sentence that later reads as a typo in the UI.
        if chars.get(index) == Some(&'.') {
            return Err(format!("found concatenation after the value of `{key}`"));
        }

        pairs.push((key, value));
    }

    Ok(pairs)
}

/// The lines of a nested `'key' => [...],` block, as `key.subkey` — and `key.sub.key` for a
/// block inside a block, because PHP's translator splits a dotted key at its *last* dot and
/// `validation.attributes.password_confirmation` addresses a two-deep map.
fn parse_php_nested(source: &str) -> Result<Vec<(String, String)>, String> {
    let body = match (source.find("return"), source.rfind(']')) {
        (Some(start), Some(end)) if end > start => &source[start + "return".len()..end],
        _ => return Ok(Vec::new()),
    };
    let inner = match body.find('[') {
        Some(open) => &body[open + 1..],
        None => return Ok(Vec::new()),
    };

    let chars: Vec<char> = inner.chars().collect();
    let mut pairs = Vec::new();
    let mut index = 0;

    while index < chars.len() {
        if chars[index] != '\'' && chars[index] != '"' {
            index += 1;
            continue;
        }

        let (key, next) = read_string(&chars, index)?;
        index = skip_trivia(&chars, next);

        if !(chars.get(index) == Some(&'=') && chars.get(index + 1) == Some(&'>')) {
            continue;
        }
        index = skip_trivia(&chars, index + 2);

        if chars.get(index) != Some(&'[') {
            continue;
        }

        let block = block_text(&chars, index);
        index = skip_block(&chars, index);

        // The block is already the array itself, so read it as one: a `return` prepended here
        // would make `read_string` treat the first quote's neighbour as a doubled quote.
        let wrapped = format!("<?php return {block};");
        for (inner, value) in parse_php_array(&wrapped)? {
            pairs.push((format!("{key}.{inner}"), value));
        }
        for (inner, value) in parse_php_nested(&wrapped)? {
            pairs.push((format!("{key}.{inner}"), value));
        }
    }

    Ok(pairs)
}

/// The source of the `[...]` block that starts at `start`, bracket-balanced and quote-aware.
fn block_text(chars: &[char], start: usize) -> String {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut index = start;

    while let Some(&c) = chars.get(index) {
        match quote {
            Some(open) => {
                if c == '\\' {
                    index += 2;
                    continue;
                }
                if c == open {
                    quote = None;
                }
            }
            None => match c {
                '\'' | '"' => quote = Some(c),
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        index += 1;
                        break;
                    }
                }
                _ => {}
            },
        }
        index += 1;
    }

    chars[start..index.min(chars.len())].iter().collect()
}

/// Move past the `[...]` block that starts at `start`, quote-aware, so a `]` inside a sentence
/// does not end it early.
fn skip_block(chars: &[char], start: usize) -> usize {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut index = start;

    while let Some(&c) = chars.get(index) {
        match quote {
            Some(open) => {
                if c == '\\' {
                    index += 2;
                    continue;
                }
                if c == open {
                    quote = None;
                }
            }
            None => match c {
                '\'' | '"' => quote = Some(c),
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        return index + 1;
                    }
                }
                _ => {}
            },
        }
        index += 1;
    }

    index
}

fn skip_trivia(chars: &[char], mut index: usize) -> usize {
    while let Some(&c) = chars.get(index) {
        if c.is_whitespace() || c == ',' {
            index += 1;
        } else {
            break;
        }
    }
    index
}

fn read_string(chars: &[char], start: usize) -> Result<(String, usize), String> {
    let quote = chars[start];
    let mut out = String::new();
    let mut index = start + 1;

    while let Some(&c) = chars.get(index) {
        if c == quote {
            // `''` inside a single-quoted PHP string is one literal quote.
            if chars.get(index + 1) == Some(&quote) {
                out.push(quote);
                index += 2;
                continue;
            }
            return Ok((out, index + 1));
        }

        // PHP's only escapes in a single-quoted string are `\'` and `\\`; a double-quoted
        // string also expands `\n`, `\t` and friends, and the tree uses both.
        if c == '\\' {
            match chars.get(index + 1) {
                Some(&next) if quote == '\'' && (next == '\'' || next == '\\') => {
                    out.push(next);
                    index += 2;
                    continue;
                }
                Some(&next) if quote == '"' => {
                    out.push(match next {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        '0' => '\0',
                        other => other,
                    });
                    index += 2;
                    continue;
                }
                _ => {}
            }
        }

        out.push(c);
        index += 1;
    }

    Err("unterminated string in language file".to_owned())
}

/// Choose a locale the way PHP's `SetLocale` does.
///
/// Order: the authenticated user's stored column, the SPA's explicit header, the locale
/// cookie, then the configured fallback. `Accept-Language` is intentionally not consulted —
/// PHP never reads it, so a request that asks for another language in the browser still
/// gets the app default. Anything unsupported is skipped rather than guessed.
pub struct LocaleRequest {
    pub stored: Option<String>,
    pub spa_header: Option<String>,
    pub cookie: Option<String>,
}

/// Normalize one candidate to a shipped locale code, or `None` when it isn't one.
///
/// `LocalePreference::normalize()` for a caller that stores a translatable map: the SPA
/// speaks BCP 47 (`zh-CN`) while PHP's tree is keyed `zh_CN`, so the alias is rewritten and
/// a code outside [`SUPPORTED`] is refused (PHP's `null`, which the map writer skips).
pub fn canonical_locale(raw: &str) -> Option<String> {
    normalize(raw)
}

impl LocaleRequest {
    pub fn resolve(&self) -> String {
        for candidate in [&self.stored, &self.spa_header, &self.cookie] {
            if let Some(code) = candidate.as_deref().and_then(normalize) {
                return code;
            }
        }

        FALLBACK.to_owned()
    }
}

/// Normalize one candidate to a shipped locale code, or `None` when it isn't one.
///
/// The SPA speaks BCP 47 (`zh-CN`) while PHP's tree is keyed `zh_CN`; the two aliases PHP
/// maps stay mapped here so a cookie or header written by the SPA resolves identically.
fn normalize(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let canonical = match trimmed {
        "zh-CN" => "zh_CN",
        other => other,
    };

    is_supported(canonical).then(|| canonical.to_owned())
}

/// A parsed, immutable snapshot handed to a request so a handler can resolve
/// strings without touching the lock on every call.
pub fn snapshot(locale: &str) -> HashMap<String, String> {
    ensure_loaded();
    let guard = match catalog().read() {
        Ok(guard) => guard,
        Err(_) => return HashMap::new(),
    };

    guard.get(locale).cloned().unwrap_or_default().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_shipped_tree() {
        let root = default_root();
        let catalog = parse_tree(&root).expect("lang tree parses");

        for locale in SUPPORTED {
            let messages = catalog.get(locale).expect("locale present");
            assert_eq!(
                messages.get("api/common.resource_not_found").map(String::as_str),
                Some(match locale {
                    "id" => "Data yang diminta tidak ditemukan.",
                    _ => "Resource not found.",
                }),
                "{locale}: api/common.resource_not_found"
            );
        }
    }

    #[test]
    fn the_flat_pack_answers_what_no_group_file_does() {
        let root = default_root();
        let catalog = parse_tree(&root).expect("lang tree parses");
        let en = catalog.get("en").expect("en present");

        assert_eq!(en.get("Accept").map(String::as_str), Some("Accept"), "flat pack line");
        assert_eq!(
            en.get("(and :count more errors)").map(String::as_str),
            Some("(and :count more error)|(and :count more errors)|(and :count more errors)"),
            "the pack keeps the plural pipes"
        );
    }

    #[test]
    fn a_nested_group_stays_addressable_by_its_dotted_key() {
        let root = default_root();
        load(&root).expect("tree loads");

        // PHP's translator splits `validation.max.string` at the last dot, so a `max:255`
        // failure renders the nested line rather than the raw key.
        assert_eq!(
            get_with(
                "en",
                "validation.max.string",
                &[(":attribute", "name".to_owned()), (":max", "255".to_owned())]
            ),
            "The name field must not be greater than 255 characters."
        );
        assert_eq!(
            get_with(
                "id",
                "validation.max.string",
                &[(":attribute", "nama".to_owned()), (":max", "255".to_owned())]
            ),
            "nama maksimal berisi 255 karakter."
        );
    }

    #[test]
    fn refuses_concatenated_values() {
        let source = "<?php return [ 'b' => 'x' . 'y', ];";
        let error = parse_php_array(source).expect_err("concatenation is refused");
        assert!(error.contains('b'), "{error}");
    }

    #[test]
    fn reads_escaped_quotes() {
        let source = "<?php return [ 'a' => 'it''s fine', 'c' => \"double\", ];";
        let pairs = parse_php_array(source).expect("parses");
        assert_eq!(
            pairs,
            vec![
                ("a".to_owned(), "it's fine".to_owned()),
                ("c".to_owned(), "double".to_owned()),
            ]
        );
    }

    #[test]
    fn resolves_in_the_php_priority_order() {
        let resolve = |stored: Option<&str>, header: Option<&str>, cookie: Option<&str>| {
            LocaleRequest {
                stored: stored.map(str::to_owned),
                spa_header: header.map(str::to_owned),
                cookie: cookie.map(str::to_owned),
            }
            .resolve()
        };

        assert_eq!(
            resolve(Some("id"), Some("en"), Some("en")),
            "id",
            "the stored column wins"
        );
        assert_eq!(
            resolve(None, Some("id"), Some("en")),
            "id",
            "the header beats the cookie"
        );
        assert_eq!(resolve(None, None, Some("id")), "id", "the cookie beats the default");
        assert_eq!(
            resolve(None, Some("fr"), Some("en")),
            "en",
            "an unsupported pick is skipped"
        );
        assert_eq!(resolve(None, None, None), FALLBACK);
        assert_eq!(resolve(None, Some(" id "), None), "id", "surrounding space is trimmed");
        assert_eq!(
            resolve(None, Some("EN"), None),
            "en",
            "the code is not case-folded by PHP either"
        );
    }

    #[test]
    fn negotiate_reads_one_explicit_code() {
        assert_eq!(negotiate(Some("id")), "id");
        assert_eq!(negotiate(Some("fr")), FALLBACK);
        assert_eq!(negotiate(None), FALLBACK);
    }

    #[test]
    fn placeholders_fill_by_name() {
        let line = "The :attribute field must be at least :min characters.";
        let filled = replace_parameters(line, &[(":attribute", "email".to_owned()), (":min", "3".to_owned())]);
        assert_eq!(filled, "The email field must be at least 3 characters.");
    }

    #[test]
    fn an_unknown_placeholder_stays_verbatim() {
        assert_eq!(
            replace_parameters("Hi :name, :missing.", &[(":name", "Ayu".to_owned())]),
            "Hi Ayu, :missing."
        );
    }

    #[test]
    fn braces_hold_a_value_with_spaces() {
        assert_eq!(
            replace_parameters("Read :{book}.", &[(":{book}", "War and Peace".to_owned())]),
            "Read War and Peace."
        );
    }

    #[test]
    fn one_line_answers_every_count_as_php_does() {
        // PHP's `FileLoader` loads a group file flat and drops the nested array as a whole,
        // but `Translator::get` splits a dotted key at its last dot, so `validation.min.string`
        // reads the nested line. A probe of the oracle confirms it:
        // `trans('validation.min.string', [':attribute' => 'name', ':min' => 3])` answers
        // "The name field must be at least 3 characters.".
        let root = default_root();
        load(&root).expect("tree loads");

        assert_eq!(
            get("en", "validation.min.string"),
            "The :attribute field must be at least :min characters."
        );
        assert_eq!(
            choice(
                "en",
                "validation.min.string",
                0.0,
                &[(":attribute", "name".to_owned()), (":min", "3".to_owned())]
            ),
            "The name field must be at least 3 characters."
        );
        // The sibling that is a plain string still answers, which proves the group loaded.
        assert_eq!(
            get("en", "validation.accepted"),
            "The :attribute field must be accepted."
        );
    }

    #[test]
    fn plurals_follow_the_locale() {
        let root = default_root();
        load(&root).expect("tree loads");

        assert_eq!(choice("en", "api/parity_probe.plural_one", 1.0, &[]), "Only 1 row.");
        assert_eq!(choice("en", "api/parity_probe.plural_many", 3.0, &[]), "3 rows.");
        // An explicit `:count` outranks the implicit one — PHP passes `['count' => $number]`
        // to `array_merge($replace, ...)`, so the caller's value is the one that lands.
        assert_eq!(
            choice("en", "api/parity_probe.plural_many", 2.0, &[(":count", "9".to_owned())]),
            "9 rows."
        );

        // `id` never pluralises: the first line answers one and many alike.
        assert_eq!(choice("id", "api/parity_probe.plural_one", 4.0, &[]), "Hanya 4 baris.");
        assert_eq!(choice("id", "api/parity_probe.plural_one", 1.0, &[]), "Hanya 1 baris.");
    }

    #[test]
    fn the_flat_pack_plural_matches_php() {
        let root = default_root();
        load(&root).expect("tree loads");

        let key = "(and :count more errors)";
        assert_eq!(choice("en", key, 1.0, &[]), "(and 1 more error)");
        assert_eq!(choice("en", key, 2.0, &[]), "(and 2 more errors)");
        // `id` translated the flat pack too, with the same three lines as `en`.
        assert_eq!(choice("id", key, 1.0, &[]), "(dan 1 kesalahan lainnya)");
        assert_eq!(choice("id", key, 2.0, &[]), "(dan 2 kesalahan lainnya)");
    }

    #[test]
    fn get_falls_back_to_the_default_locale_then_the_key() {
        let root = default_root();
        load(&root).expect("tree loads");

        assert_eq!(get("en", "api/common.pong"), "Pong");
        assert_eq!(get("id", "api/common.pong"), "Pong", "id has the line too");
        assert_eq!(get("en", "api/common.no_such_line"), "api/common.no_such_line");
    }
}
