//! `App\Domain\Identity\Services\Lookup\LookupService`: the SPA's two Select2 endpoints.
//!
//! The shapes are Select2's: one page of `{ id, text }` plus `{ more }`, with `ids[]`
//! rehydration answering `more: false` and the *same* visibility ladder as the users list —
//! so a lookup can never offer a row the list would hide. `text` is spelled here and nowhere
//! else: `Name (email)` for a user, the role's own name for a role.

use super::RoleService;
use super::repository::UserStore;
use super::resources::UserRow;
use super::role::{RbacStore, RoleRow, RoleSelection};

/// `config('lookup.per_page', 10)`.
pub const DEFAULT_PER_PAGE: i64 = 10;
/// `LookupRequest::perPage()` caps at 50.
pub const MAX_PER_PAGE: i64 = 50;

/// One select2 page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupPage {
    pub results: Vec<LookupResult>,
    pub more: bool,
}

/// `{ id, text }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupResult {
    pub id: String,
    pub text: String,
}

impl LookupPage {
    /// `emptyPage()`.
    pub fn empty(more: bool) -> Self {
        Self {
            results: Vec::new(),
            more,
        }
    }

    /// `['results' => …, 'pagination' => ['more' => …]]`.
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::json!({
            "results": self.results.iter().map(|result| {
                serde_json::json!({ "id": result.id, "text": result.text })
            }).collect::<Vec<_>>(),
            "pagination": { "more": self.more },
        })
    }
}

/// `LookupRequest`'s validated fields, before the service reads them.
#[derive(Debug, Clone, Default)]
pub struct LookupInput<'a> {
    /// `q`: trimmed, and an empty search is `null`.
    pub search: Option<&'a str>,
    pub page: i64,
    pub per_page: i64,
    pub ids: Vec<String>,
}

impl<'a> LookupInput<'a> {
    /// `searchTerm()`.
    pub fn search_term(&self) -> Option<&'a str> {
        self.search.map(str::trim).filter(|term| !term.is_empty())
    }

    /// `page()`: `max(1, (int) $page)`.
    pub fn page(&self) -> i64 {
        self.page.max(1)
    }

    /// `perPage()`: `min(50, max(1, (int) $per_page ?: config('lookup.per_page', 10)))`.
    pub fn per_page(&self) -> i64 {
        let per_page = if self.per_page > 0 {
            self.per_page
        } else {
            DEFAULT_PER_PAGE
        };

        per_page.clamp(1, MAX_PER_PAGE)
    }
}

/// `LookupService`.
pub struct LookupService<'a, U, R> {
    pub users: &'a U,
    pub roles: &'a RoleService<R>,
}

impl<'a, U, R> LookupService<'a, U, R>
where
    U: UserStore,
    R: RbacStore,
{
    pub fn new(users: &'a U, roles: &'a RoleService<R>) -> Self {
        Self { users, roles }
    }

    /// `users($actor, $search, $page, $perPage, $ids)`.
    pub async fn users(&self, actor_id: &str, input: &LookupInput<'_>) -> laravel::Result<LookupPage> {
        let Some(level) = self.roles.lowest_role_level(actor_id).await? else {
            return Ok(LookupPage::empty(false));
        };

        if !input.ids.is_empty() {
            let ids: Vec<&str> = input.ids.iter().map(String::as_str).collect();
            let rows = self.users.visible_by_ids(level, &ids).await?;

            return Ok(LookupPage {
                results: rows.iter().map(user_result).collect(),
                more: false,
            });
        }

        self.paginate_users(level, input).await
    }

    /// `roles($search, $page, $perPage, $ids)`.
    pub async fn roles(&self, input: &LookupInput<'_>) -> laravel::Result<LookupPage> {
        if !input.ids.is_empty() {
            let ids: Vec<&str> = input.ids.iter().map(String::as_str).collect();
            let roles = self
                .roles
                .store()
                .core_roles(RoleSelection {
                    ids: Some(&ids),
                    ..RoleSelection::default()
                })
                .await?;

            return Ok(LookupPage {
                results: roles.iter().map(role_result).collect(),
                more: false,
            });
        }

        let offset = (input.page() - 1) * input.per_page();
        let roles = self
            .roles
            .store()
            .core_roles(RoleSelection {
                search: input.search_term(),
                limit: Some(input.per_page().max(0) as u64 + 1),
                offset: offset.max(0) as u64,
                ids: None,
            })
            .await?;

        Ok(page_of_roles(roles, input.per_page() as usize))
    }

    /// `paginateUsers`.
    async fn paginate_users(&self, level: i64, input: &LookupInput<'_>) -> laravel::Result<LookupPage> {
        let offset = (input.page() - 1) * input.per_page();
        let rows = self
            .users
            .search_visible_to_actor_level(
                level,
                input.search_term(),
                input.per_page() as u64 + 1,
                offset.max(0) as u64,
            )
            .await?;

        Ok(page_of_users(rows, input.per_page() as usize))
    }
}

fn page_of_users(rows: Vec<UserRow>, per_page: usize) -> LookupPage {
    let more = rows.len() > per_page;

    LookupPage {
        results: rows.iter().take(per_page).map(user_result).collect(),
        more,
    }
}

fn page_of_roles(rows: Vec<RoleRow>, per_page: usize) -> LookupPage {
    let more = rows.len() > per_page;

    LookupPage {
        results: rows.iter().take(per_page).map(role_result).collect(),
        more,
    }
}

/// `userResult($user)`.
fn user_result(user: &UserRow) -> LookupResult {
    LookupResult {
        id: user.id.clone(),
        text: format!("{} ({})", user.name, user.email),
    }
}

/// The role map `hydrateRoles` and `roles` both spell.
fn role_result(role: &RoleRow) -> LookupResult {
    LookupResult {
        id: role.id.clone(),
        text: role.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lookup_input_reads_php_defaults() {
        let input = LookupInput::default();
        assert_eq!(input.search_term(), None);
        assert_eq!(input.page(), 1);
        assert_eq!(input.per_page(), DEFAULT_PER_PAGE);

        let blank = LookupInput {
            search: Some("   "),
            page: 0,
            per_page: 999,
            ids: Vec::new(),
        };
        assert_eq!(blank.search_term(), None, "a blank query is no query");
        assert_eq!(blank.page(), 1);
        assert_eq!(blank.per_page(), MAX_PER_PAGE);
    }

    #[test]
    fn a_lookup_page_spells_the_select2_shape() {
        let page = LookupPage {
            results: vec![LookupResult {
                id: "u1".to_owned(),
                text: "Ayu (ayu@example.com)".to_owned(),
            }],
            more: true,
        };

        assert_eq!(
            page.to_value(),
            serde_json::json!({
                "results": [{ "id": "u1", "text": "Ayu (ayu@example.com)" }],
                "pagination": { "more": true },
            })
        );
    }

    #[test]
    fn a_page_past_the_last_entry_reports_no_more() {
        let rows: Vec<UserRow> = (0..3)
            .map(|index| UserRow {
                id: format!("u{index}"),
                name: format!("User {index}"),
                email: format!("user{index}@example.com"),
                email_verified_at: None,
                created_at: None,
                updated_at: None,
                roles: Vec::new(),
            })
            .collect();

        let page = page_of_users(rows.clone(), 5);
        assert_eq!(page.results.len(), 3);
        assert!(!page.more);

        let page = page_of_users(rows, 2);
        assert_eq!(page.results.len(), 2, "the extra row is the `more` probe");
        assert!(page.more);
    }
}
