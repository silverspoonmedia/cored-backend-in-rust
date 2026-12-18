//! `Support\MenuLayout`: the layout identifiers a tree is scoped to.
//!
//! Each layout is its own ordered tree, so the sidebar and any future shell region order
//! independently. `config/navigation.php` holds the same two lists (`layouts`,
//! `default_layout`), so a host that adds a shell region edits [`LAYOUTS`] and the config
//! together — the constants here are the values the oracle's config ships.

/// `MenuLayout::SIDEBAR`.
pub const SIDEBAR: &str = "sidebar";

/// `MenuLayout::NAVBAR`.
pub const NAVBAR: &str = "navbar";

/// `MenuLayout::all()`.
pub const LAYOUTS: [&str; 2] = [SIDEBAR, NAVBAR];

/// `MenuLayout::default()`.
pub const DEFAULT_LAYOUT: &str = SIDEBAR;

/// `MenuLayout::all()`.
pub fn all() -> &'static [&'static str] {
    &LAYOUTS
}

/// `MenuLayout::default()`.
pub fn default_layout() -> &'static str {
    DEFAULT_LAYOUT
}

/// `MenuLayout::isValid()`.
pub fn is_valid(layout: &str) -> bool {
    LAYOUTS.contains(&layout)
}
