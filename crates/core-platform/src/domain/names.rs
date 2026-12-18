//! `App\Support\DomainAccess\ProductNames`: the three spellings derived from a product key.
//!
//! One key writes three strings, and each is read on its own surface — the admin list shows
//! the label, the seeder creates the role, the gate asks the permission:
//!
//! * label — `Archivd`, `MediaLibrary` → `Media Library`
//! * beta role — `Beta tester Archivd`
//! * access permission — `access archivd product` (lowercased label)
//!
//! `Str::headline()` is the rule behind the label: split on `_`/`-`, camel boundary and digit
//! boundary, then title-case every word. A wrapper that only split on case would spell
//! `ApiV2` as `Api V2` on one side and `API V2` on the other, and the role would silently
//! differ between PHP and the port.

/// The naming helpers, as free functions so a caller that only has the key need not build
/// anything. PHP spells them `ProductNames::label()` and friends; the port keeps one module.
pub struct ProductNames;

impl ProductNames {
    /// `Str::headline($key)`: words title-cased, an acronym rule PHP does not apply here.
    pub fn label(product_key: &str) -> String {
        headline(product_key)
    }

    /// `'Beta tester '.label`.
    pub fn beta_role(product_key: &str) -> String {
        format!("Beta tester {}", Self::label(product_key))
    }

    /// `'access '.Str::lower(label).' product'`.
    pub fn access_permission(product_key: &str) -> String {
        format!("access {} product", Self::label(product_key).to_lowercase())
    }
}

/// `Str::headline()` for the keys a domain registry holds: `_`/`-` are word breaks, a
/// lower-or-digit followed by an upper starts a word, and an upper followed by upper+lower
/// keeps the last capital with the next word (`XMLHttp` → `XML Http`).
fn headline(value: &str) -> String {
    let separated = value.replace(['_', '-'], " ");
    let chars: Vec<char> = separated.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();

    for (index, &character) in chars.iter().enumerate() {
        if character == ' ' {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            continue;
        }

        let previous = index.checked_sub(1).and_then(|at| chars.get(at)).copied();
        let next = chars.get(index + 1).copied();

        let boundary = match previous {
            Some(previous) => {
                (previous.is_lowercase() || previous.is_ascii_digit()) && character.is_uppercase()
                    || previous.is_uppercase()
                        && character.is_uppercase()
                        && next.is_some_and(|next| next.is_lowercase())
                    || previous.is_ascii_digit() != character.is_ascii_digit() && character.is_ascii_digit()
            }
            None => false,
        };

        if boundary && !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }

        current.push(character);
    }

    if !current.is_empty() {
        words.push(current);
    }

    words
        .into_iter()
        .map(|word| {
            let mut letters = word.chars();
            match letters.next() {
                Some(first) => first.to_uppercase().collect::<String>() + &letters.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::ProductNames;

    #[test]
    fn a_plain_studly_key_stays_one_word() {
        assert_eq!(ProductNames::label("Archivd"), "Archivd");
    }

    #[test]
    fn underscores_and_kebab_case_become_spaces() {
        assert_eq!(ProductNames::label("media_library"), "Media Library");
        assert_eq!(ProductNames::label("media-library"), "Media Library");
    }

    #[test]
    fn a_camel_boundary_starts_a_new_word() {
        assert_eq!(ProductNames::label("mediaLibrary"), "Media Library");
    }

    #[test]
    fn the_role_and_permission_are_the_label_in_their_own_case() {
        assert_eq!(ProductNames::beta_role("Archivd"), "Beta tester Archivd");
        assert_eq!(ProductNames::access_permission("Archivd"), "access archivd product");
        assert_eq!(
            ProductNames::access_permission("MediaLibrary"),
            "access media library product"
        );
    }
}
