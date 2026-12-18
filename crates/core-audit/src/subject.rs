//! `App\Domain\ActivityLog\Support\SubjectTypeResolver`: short aliases to morph classes.
//!
//! PHP keeps this map as a registry so the audit package never imports a sibling package: it
//! seeds `user` (its own hub's model) and lets another domain declare `menu` from its own
//! provider. The port does the same with a fixed table, because the two consumers in this
//! workspace are known at compile time and a runtime registry with no callers would be dead
//! weight; the alias set the request rule accepts comes from [`SubjectAliases::supported`].

/// The alias → morph-class table, in registration order.
pub struct SubjectAliases;

impl SubjectAliases {
    /// `resolveMorphClass($alias)`: the morph class, or `None` for an alias nobody registered.
    pub fn resolve(alias: &str) -> Option<&'static str> {
        match alias {
            "user" => Some(crate::activity::USER_MORPH),
            "menu" => Some("App\\Domain\\Navigation\\Models\\Menu"),
            _ => None,
        }
    }

    /// `supportedAliases()`: what `?subject=` may name.
    pub fn supported() -> &'static [&'static str] {
        &["user", "menu"]
    }
}

#[cfg(test)]
mod tests {
    use super::SubjectAliases;

    #[test]
    fn every_supported_alias_resolves() {
        for alias in SubjectAliases::supported() {
            assert!(SubjectAliases::resolve(alias).is_some(), "{alias} must resolve");
        }
    }

    #[test]
    fn an_unknown_alias_does_not_resolve() {
        assert_eq!(SubjectAliases::resolve("bogus"), None);
        assert_eq!(SubjectAliases::resolve(""), None);
    }

    #[test]
    fn the_user_alias_is_the_identity_morph() {
        assert_eq!(SubjectAliases::resolve("user"), Some("App\\Models\\User"));
    }
}
