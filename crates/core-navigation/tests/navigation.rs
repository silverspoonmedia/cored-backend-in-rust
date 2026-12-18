//! Navigation over the real tables: the tree, the admin lists, every mutation, and the rules
//! the requests enforce.
//!
//! Each test boots the crate's own migrations against in-memory SQLite, inserts the rows the
//! scenario needs, and drives the same service the handler will: `MenuService` over
//! `DatabaseMenuStore` and a realtime publisher with no broadcast configured (a host without a
//! websocket server must never fail an edit).

use core_navigation::database::{DatabaseMenuStore, MenuRepositoryOver};
use core_navigation::events::NavigationRealtime;
use core_navigation::lookup::MenuLookupService;
use core_navigation::model::MenuAudience;
use core_navigation::repository::{NoProducts, Viewer};
use core_navigation::requests::{
    IndexMenuList, LookupMenus, MenuRuleCatalog, StoreMenu, UpdateMenu, MenuTarget,
};
use core_navigation::resources;
use core_navigation::service::{MenuInput, MenuPatch, MenuService};
use core_navigation::store::{MenuScope, MenuStore};
use laravel::config::broadcasting::Broadcasting;
use laravel::db::{self, values};
use laravel::Application;
use serde_json::json;

use core_platform::settings::Incoming;

/// The `users` table the menu pivots point at is the host's (`app/database/migrations`), so a
/// crate test creates the columns those foreign keys need rather than reaching into the host.
async fn create_users_table() {
    db::query!("CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT, email TEXT UNIQUE, password TEXT, created_at TEXT, updated_at TEXT, deleted_at TEXT)")
        .statement()
        .await
        .expect("the users table");
}

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_providers(|providers| {
            providers.add(core_platform::PlatformServiceProvider);
            providers.add(core_navigation::NavigationServiceProvider);
        })
        .refresh_database()
        .create()
}

/// The snapshot and the presented trees outlive a process (PHP caches them forever), so every
/// test starts by dropping them the way `php artisan cache:clear` would.
async fn clear_navigation_cache() {
    laravel::cache::forget(core_navigation::repository::CACHE_KEY).await.ok();
    laravel::cache::forget(core_navigation::repository::TREE_EPOCH_KEY).await.ok();
}

/// The store seam the requests read: every question a `FormRequest` rule asks of `menus`.
struct Catalog(DatabaseMenuStore);

#[async_trait::async_trait]
impl MenuRuleCatalog for Catalog {
    async fn parent_type(&self, menu_id: &str) -> laravel::Result<Option<String>> {
        db::table("menus").filter(db::col("id").eq(menu_id)).value("type").await
    }

    async fn parent_layout(&self, menu_id: &str) -> laravel::Result<Option<String>> {
        db::table("menus").filter(db::col("id").eq(menu_id)).value("layout").await
    }

    async fn child_pairs(&self) -> laravel::Result<Vec<(String, Option<String>)>> {
        Ok(self
            .0
            .all(MenuScope::Active)
            .await?
            .into_iter()
            .map(|row| (row.id, row.parent_id))
            .collect())
    }

    async fn has_roles(&self, menu_id: &str) -> laravel::Result<bool> {
        <DatabaseMenuStore as MenuStore>::has_roles(&self.0, menu_id).await
    }

    async fn existing_menu_ids(&self, ids: &[String]) -> laravel::Result<Vec<String>> {
        <DatabaseMenuStore as MenuStore>::existing_menu_ids(&self.0, ids).await
    }

    async fn existing_user_ids(&self, ids: &[String]) -> laravel::Result<Vec<String>> {
        <DatabaseMenuStore as MenuStore>::existing_user_ids(&self.0, ids).await
    }
}

fn service<'a>(realtime: &'a Broadcasting) -> (DatabaseMenuStore, MenuRepositoryOver<'a>) {
    static STORE: DatabaseMenuStore = DatabaseMenuStore;
    let repository = MenuRepositoryOver::new(&STORE);
    let _ = realtime;

    (STORE, repository)
}

fn input() -> Incoming {
    Incoming::Json(json!({}))
}

fn menu_name(en: &str, id: &str) -> serde_json::Value {
    json!({ "en": en, "id": id })
}

async fn insert_menu(
    id: &str,
    parent: Option<&str>,
    kind: &str,
    order: Option<i64>,
    name: serde_json::Value,
) -> laravel::Result<()> {
    db::table("menus")
        .insert(values! {
            id: id,
            parent_id: parent,
            layout: "sidebar",
            name: name,
            "type": kind,
            "order": order,
            audience: "auth",
            created_at: core_platform::support::instant(),
            updated_at: core_platform::support::instant(),
        })
        .await
        .map(|_| ())
}

#[laravel::test(app = create)]
async fn describe(_app: Application) -> laravel::Result<()> {
    clear_navigation_cache().await;
    create_users_table().await;
    let realtime = Broadcasting::default();
    let (_store, repository) = service(&realtime);
    let service = MenuService::new(repository, NavigationRealtime::new(&realtime));

    let mut input = input();
    input.merge("name", menu_name("Dashboard", "Beranda"));
    input.merge("type", serde_json::json!("h"));

    let catalog = Catalog(DatabaseMenuStore);
    let store = StoreMenu::validate(&mut input, &catalog, "en").await.expect("a header validates");

    assert_eq!(store.kind, "h");
    assert_eq!(store.layout, "sidebar");

    let created = service
        .create(&MenuInput {
            name: store.name.clone(),
            kind: Some(store.kind.clone()),
            layout: Some(store.layout.clone()),
            ..MenuInput::default()
        })
        .await
        .expect("a header creates");

    assert_eq!(created.audience, MenuAudience::Auth);
    assert_eq!(created.order, Some(1));

    Ok(())
}

#[laravel::test(app = create)]
async fn a_tree_presents_only_the_leaves_a_viewer_may_see(_app: Application) -> laravel::Result<()> {
    clear_navigation_cache().await;
    create_users_table().await;
    insert_menu("h1", None, "h", Some(1), menu_name("Dashboard", "Beranda")).await?;
    insert_menu("p1", Some("h1"), "p", Some(1), menu_name("Users", "Pengguna")).await?;
    insert_menu("p2", Some("h1"), "p", Some(2), menu_name("Settings", "Pengaturan")).await?;
    insert_menu("c1", Some("p1"), "c", Some(1), menu_name("Create", "Buat")).await?;

    let realtime = Broadcasting::default();
    let (_store, repository) = service(&realtime);
    let service = MenuService::new(repository, NavigationRealtime::new(&realtime));

    let tree = service
        .navigation_tree(
            &Viewer::signed_in("u-1", vec!["Admin".to_owned()]),
            None,
            None,
            "id",
            "en",
            &NoProducts,
        )
        .await?;

    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0]["name"], "Beranda");
    assert_eq!(tree[0]["type"], "h");

    let groups = tree[0]["children"].as_array().expect("groups");
    assert_eq!(groups.len(), 1, "a childless group is pruned, as PHP does");
    assert_eq!(groups[0]["name"], "Pengguna");
    assert_eq!(groups[0]["route"], "#", "a group with children never navigates");
    assert_eq!(groups[0]["children"][0]["name"], "Buat");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_admin_list_is_depth_first_and_carries_the_child_count(_app: Application) -> laravel::Result<()> {
    clear_navigation_cache().await;
    create_users_table().await;
    insert_menu("h1", None, "h", Some(1), menu_name("Dashboard", "Beranda")).await?;
    insert_menu("p1", Some("h1"), "p", Some(1), menu_name("Users", "Pengguna")).await?;
    insert_menu("c1", Some("p1"), "c", Some(1), menu_name("Create", "Buat")).await?;
    insert_menu("p2", Some("h1"), "p", Some(2), menu_name("Settings", "Pengaturan")).await?;

    let realtime = Broadcasting::default();
    let (_store, repository) = service(&realtime);
    let service = MenuService::new(repository, NavigationRealtime::new(&realtime));

    let rows = service.admin_list(None, None).await?;
    let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();

    assert_eq!(ids, vec!["h1", "p1", "c1", "p2"]);

    let presented = resources::list_rows(&rows);
    assert_eq!(presented[0]["children_count"], 2);
    assert_eq!(presented[1]["children_count"], 1);
    assert_eq!(presented[2]["children_count"], 0);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_create_appends_and_a_before_pair_splices(_app: Application) -> laravel::Result<()> {
    clear_navigation_cache().await;
    create_users_table().await;
    insert_menu("p1", None, "h", Some(1), menu_name("One", "Satu")).await?;
    insert_menu("p2", None, "h", Some(2), menu_name("Two", "Dua")).await?;

    let realtime = Broadcasting::default();
    let (_store, repository) = service(&realtime);
    let service = MenuService::new(repository, NavigationRealtime::new(&realtime));

    let appended = service
        .create(&MenuInput {
            name: menu_name("Three", "Tiga"),
            kind: Some("h".to_owned()),
            ..MenuInput::default()
        })
        .await
        .expect("a create");
    assert_eq!(appended.order, Some(3));

    let spliced = service
        .create(&MenuInput {
            name: menu_name("Zero", "Nol"),
            kind: Some("h".to_owned()),
            position: Some("before".to_owned()),
            reference_id: Some("p1".to_owned()),
            ..MenuInput::default()
        })
        .await
        .expect("a create");
    assert_eq!(spliced.order, Some(1));

    let rows: Vec<(String, Option<i64>)> = db::table("menus")
        .select(["id", "order"])
        .order_by("order")
        .get()
        .await?;
    assert_eq!(
        rows,
        vec![
            (spliced.id.clone(), Some(1)),
            ("p1".to_owned(), Some(2)),
            ("p2".to_owned(), Some(3)),
            (appended.id.clone(), Some(4)),
        ]
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_branch_delete_without_cascade_is_409(_app: Application) -> laravel::Result<()> {
    insert_menu("h1", None, "h", Some(1), menu_name("Dashboard", "Beranda")).await?;
    insert_menu("p1", Some("h1"), "p", Some(1), menu_name("Users", "Pengguna")).await?;

    let realtime = Broadcasting::default();
    let (_store, repository) = service(&realtime);
    let service = MenuService::new(repository, NavigationRealtime::new(&realtime));

    let header = service.detail("h1").await.expect("a row");
    let refusal = service.delete(&header, false).await.expect_err("a branch refuses");

    assert_eq!(refusal.status(), 409);

    service.delete(&header, true).await.expect("a cascade delete");

    let trashed = service.trashed_list(None, None).await?;
    assert_eq!(trashed.len(), 2, "the branch and its child are in the bin");
    assert!(trashed[0].deleted_at.is_some());

    Ok(())
}

#[laravel::test(app = create)]
async fn a_restore_appends_the_returned_subtree(_app: Application) -> laravel::Result<()> {
    clear_navigation_cache().await;
    create_users_table().await;
    insert_menu("h1", None, "h", Some(1), menu_name("Dashboard", "Beranda")).await?;
    insert_menu("p1", Some("h1"), "p", Some(1), menu_name("Users", "Pengguna")).await?;
    insert_menu("p2", Some("h1"), "p", Some(2), menu_name("Settings", "Pengaturan")).await?;

    let realtime = Broadcasting::default();
    let (_store, repository) = service(&realtime);
    let service = MenuService::new(repository, NavigationRealtime::new(&realtime));

    let header = service.detail("h1").await.expect("a row");
    service.delete(&header, true).await.expect("a cascade delete");

    let trashed = service.detail("h1").await.expect("a row");
    service.restore(&trashed).await.expect("a restore");

    let rows = service.admin_list(None, None).await?;
    let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, vec!["h1", "p1", "p2"]);
    assert_eq!(rows[0].order, Some(1));
    assert_eq!(rows[1].order, Some(1));
    assert_eq!(rows[2].order, Some(2));

    Ok(())
}

#[laravel::test(app = create)]
async fn an_update_clears_the_role_pivots_when_the_audience_stops_using_them(
    _app: Application,
) -> laravel::Result<()> {
    db::table("roles")
        .insert(values! { id: "r-admin", name: "Admin", guard_name: "api" })
        .await?;
    insert_menu("h1", None, "h", Some(1), menu_name("Dashboard", "Beranda")).await?;
    db::table("menu_roles")
        .insert(values! { menu_id: "h1", role_id: "r-admin" })
        .await?;
    db::table("menus")
        .filter(db::col("id").eq("h1"))
        .update(values! { audience: "role" })
        .await?;

    let realtime = Broadcasting::default();
    let (store, repository) = service(&realtime);
    let service = MenuService::new(repository, NavigationRealtime::new(&realtime));

    let row = service.detail("h1").await.expect("a row");
    assert!(<DatabaseMenuStore as MenuStore>::has_roles(&store, "h1").await?);

    let patch = MenuPatch {
        audience: Some(MenuAudience::Auth),
        ..MenuPatch::default()
    };
    let updated = service.update(row, &patch).await.expect("an update");

    assert_eq!(updated.audience, MenuAudience::Auth);
    assert!(!<DatabaseMenuStore as MenuStore>::has_roles(&store, "h1").await?, "a stale pivot must never contradict the audience");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_lookup_paginates_roots_and_hydrates_ids(_app: Application) -> laravel::Result<()> {
    clear_navigation_cache().await;
    create_users_table().await;
    insert_menu("h1", None, "h", Some(1), menu_name("Dashboard", "Beranda")).await?;
    insert_menu("p1", Some("h1"), "p", Some(1), menu_name("Users", "Pengguna")).await?;
    insert_menu("h2", None, "h", Some(2), menu_name("Settings", "Pengaturan")).await?;

    let store = DatabaseMenuStore;
    let lookup = MenuLookupService::new(&store, "en", "en");

    let page = lookup.menus(None, 1, 1, "sidebar", None, &[]).await?;
    assert_eq!(page.results.len(), 1);
    assert!(page.more, "the second root is on the next page");
    assert_eq!(page.results[0]["id"], "h1");
    assert_eq!(page.results[0]["children"][0]["id"], "p1");

    let hydrated = lookup.menus(None, 1, 10, "sidebar", None, &["p1".to_owned()]).await?;
    assert!(!hydrated.more);
    assert_eq!(hydrated.results[0]["id"], "p1");
    assert_eq!(hydrated.results[0]["group"], "Dashboard · h");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_requests_hold_the_hierarchy_and_the_audience_pair(_app: Application) -> laravel::Result<()> {
    clear_navigation_cache().await;
    create_users_table().await;
    insert_menu("h1", None, "h", Some(1), menu_name("Dashboard", "Beranda")).await?;

    let catalog = Catalog(DatabaseMenuStore);

    let mut broken = input();
    broken.merge("name", menu_name("Users", "Pengguna"));
    broken.merge("type", serde_json::json!("p"));
    let errors = StoreMenu::validate(&mut broken, &catalog, "en").await.expect_err("a parent needs a header");
    assert!(errors.to_array()["parent"].is_array());

    let mut addressed = input();
    addressed.merge("name", menu_name("Users", "Pengguna"));
    addressed.merge("type", serde_json::json!("p"));
    addressed.merge("parent", serde_json::json!("h1"));
    let store = StoreMenu::validate(&mut addressed, &catalog, "en").await.expect("a parent under a header");
    assert_eq!(store.parent.as_deref(), Some("h1"));

    let mut role_less = input();
    role_less.merge("name", menu_name("Dashboard", "Beranda"));
    role_less.merge("type", serde_json::json!("h"));
    role_less.merge("audience", serde_json::json!("role"));
    let errors = StoreMenu::validate(&mut role_less, &catalog, "en").await.expect_err("role needs roles");
    assert!(errors.to_array()["roles"].is_array());

    let target = MenuTarget {
        id: "h1".to_owned(),
        kind: "h".to_owned(),
        parent_id: None,
        layout: "sidebar".to_owned(),
        audience: MenuAudience::Auth,
    };
    let mut self_parent = input();
    self_parent.merge("parent", serde_json::json!("h1"));
    let errors = UpdateMenu::validate(&mut self_parent, &target, &catalog, "en")
        .await
        .expect_err("a menu cannot be its own parent");
    assert!(errors.to_array()["parent"].is_array());

    Ok(())
}

#[laravel::test(app = create)]
async fn the_list_request_bounds_its_pagination(_app: Application) -> laravel::Result<()> {
    clear_navigation_cache().await;
    create_users_table().await;
    let mut list_request = input();
    list_request.merge("per_page", serde_json::json!(101));
    list_request.merge("display_mode", serde_json::json!("paginate"));

    let errors = IndexMenuList::validate(&mut list_request, "en").expect_err("both rules refuse");
    let body = errors.to_array();
    assert!(body["per_page"].is_array());
    assert!(body["display_mode"].is_array());

    let mut lookup = input();
    lookup.merge("per_page", serde_json::json!(500));
    lookup.merge("ids", serde_json::json!(["not-a-uuid"]));
    let errors = LookupMenus::validate(&mut lookup, "en").expect_err("both rules refuse");
    let body = errors.to_array();
    assert!(body["per_page"].is_array());
    assert!(body["ids.0"].is_array());

    Ok(())
}

#[laravel::test(app = create)]
async fn a_trashed_row_carries_the_ancestor_breadcrumb(_app: Application) -> laravel::Result<()> {
    clear_navigation_cache().await;
    create_users_table().await;
    insert_menu("h1", None, "h", Some(1), menu_name("Dashboard", "Beranda")).await?;
    insert_menu("p1", Some("h1"), "p", Some(1), menu_name("Users", "Pengguna")).await?;

    let realtime = Broadcasting::default();
    let (_store, repository) = service(&realtime);
    let service = MenuService::new(repository, NavigationRealtime::new(&realtime));

    let header = service.detail("h1").await.expect("a row");
    service.delete(&header, true).await.expect("a cascade delete");

    let trashed = service.trashed_list(None, None).await?;
    assert_eq!(trashed.len(), 2);

    let catalog: Vec<_> = DatabaseMenuStore.all(MenuScope::Active).await?;
    let mut all = catalog;
    all.extend(DatabaseMenuStore.all(MenuScope::Trashed).await?);

    let presented = resources::trashed_rows(&trashed, &all, "en", "en");
    let child = presented.iter().find(|row| row["id"] == "p1").expect("the child row");
    assert_eq!(child["ancestor_path"], "Dashboard");
    assert_eq!(child["ancestor_chain"][0]["name"], "Dashboard");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_row_actions_carry_the_named_confirmation(_app: Application) -> laravel::Result<()> {
    clear_navigation_cache().await;
    create_users_table().await;
    insert_menu("h1", None, "h", Some(1), menu_name("Dashboard", "Beranda")).await?;

    let row = DatabaseMenuStore.find("h1").await?.expect("a row");

    let actions = resources::menu_row_actions(&row, "sidebar", "en");
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0].to_array()["route"], "menus.edit");
    assert_eq!(actions[1].to_array()["method"], "DELETE");
    assert_eq!(actions[1].to_array()["confirm"]["title"], "Delete \"Dashboard\"");

    let trashed_actions = resources::trashed_row_actions(&row, true, "en");
    assert_eq!(trashed_actions[0].to_array()["path"], "navigation/menus/h1/restore");
    assert!(resources::trashed_row_actions(&row, false, "en").is_empty());

    Ok(())
}
