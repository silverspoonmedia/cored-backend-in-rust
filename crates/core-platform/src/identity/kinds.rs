//! `App\Domain\Identity\Enums\DomainKind`: which RBAC catalog a row belongs to.
//!
//! A **core** role is part of the platform ladder (Root … User) and its `level` is what
//! user management ranks against. A **product** role names a product's own audience and
//! stays out of that ladder, which is why only core roles ever answer a hierarchy question.

/// `DomainKind::Core` / `DomainKind::Product`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DomainKind {
    Core,
    Product,
}

impl DomainKind {
    /// `$kind->value`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Product => "product",
        }
    }

    /// The stored string read back. PHP's cast throws on an unknown case; the column's own
    /// default is `core`, so an unrecognisable value resolves there rather than failing a
    /// row read for a whole list page.
    pub fn parse(raw: &str) -> Self {
        match raw {
            "product" => Self::Product,
            _ => Self::Core,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_spelling_round_trips() {
        assert_eq!(DomainKind::parse("core"), DomainKind::Core);
        assert_eq!(DomainKind::parse("product"), DomainKind::Product);
        assert_eq!(DomainKind::Core.as_str(), "core");
    }
}
