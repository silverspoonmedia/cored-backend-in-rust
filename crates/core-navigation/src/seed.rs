//! `App\Domain\Navigation\Database\Seeders\MenuSeeder`: the canonical navigation tree.
//!
//! The seeder is authoritative — every run deletes all menu rows, trashed included, and rebuilds
//! the sidebar and navbar trees. The tree's shape is the package's; a product contributes nodes
//! through a contributor registry, and a placement group left empty (`Products`) drops out, so a
//! bare host seeds exactly the core tree.
//!
//! Order inside a group is the row's `order` (1-based, the position in the tree), and a group's
//! audience is derived from its roles: a node with roles is a `role` audience, one without is
//! `auth`, so a seeded node can never carry role pivots under a non-role audience.

use laravel::db::{self, col, values};
use serde_json::{Map, Value, json};

use core_platform::identity::GUARD;

/// One tree node, as the PHP seeder declares it.
pub struct Node {
    name_en: &'static str,
    name_id: &'static str,
    icon: Option<&'static str>,
    route: Option<&'static str>,
    kind: &'static str,
    roles: &'static [&'static str],
    children: &'static [Node],
}

const MANAGEMENT_ROLES: &[&str] = &["Root", "Admin", "Moderator", "Management"];
const ADMIN_ROLES: &[&str] = &["Root", "Admin"];

const fn leaf(
    name_en: &'static str,
    name_id: &'static str,
    icon: &'static str,
    route: &'static str,
    kind: &'static str,
    roles: &'static [&'static str],
) -> Node {
    Node {
        name_en,
        name_id,
        icon: Some(icon),
        route: Some(route),
        kind,
        roles,
        children: &[],
    }
}

const fn group(
    name_en: &'static str,
    name_id: &'static str,
    icon: &'static str,
    kind: &'static str,
    roles: &'static [&'static str],
    children: &'static [Node],
) -> Node {
    Node {
        name_en,
        name_id,
        icon: Some(icon),
        route: None,
        kind,
        roles,
        children,
    }
}

/// `sidebarTree()`, without the empty `Products` placement group the merge would drop anyway.
static SIDEBAR: [Node; 2] = [
    group(
        "Workspace",
        "Ruang Kerja",
        "",
        "h",
        &[],
        &[
            leaf("Dashboard", "Beranda", "bi bi-speedometer2", "dashboard", "p", &[]),
            leaf(
                "Notifications",
                "Notifikasi",
                "bi bi-bell",
                "notifications.index",
                "p",
                &[],
            ),
            leaf("Services", "Layanan", "bi bi-box-seam", "services.index", "p", &[]),
        ],
    ),
    group(
        "Administration",
        "Administrasi",
        "",
        "h",
        &[],
        &[
            group(
                "Access control",
                "Kontrol akses",
                "bi bi-people",
                "p",
                MANAGEMENT_ROLES,
                &[
                    leaf(
                        "User management",
                        "Manajemen Pengguna",
                        "bi bi-people",
                        "users.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                    leaf(
                        "Product activations",
                        "Aktivasi Produk",
                        "bi bi-toggle-on",
                        "product-activations.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                    leaf(
                        "Product domain access",
                        "Akses Domain Produk",
                        "bi bi-shield-lock",
                        "domain-access.index",
                        "c",
                        ADMIN_ROLES,
                    ),
                ],
            ),
            group(
                "Payments",
                "Pembayaran",
                "bi bi-credit-card",
                "p",
                MANAGEMENT_ROLES,
                &[
                    leaf(
                        "Payment income",
                        "Pendapatan pembayaran",
                        "bi bi-graph-up-arrow",
                        "payments.income.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                    leaf(
                        "Invoices",
                        "Invoice",
                        "bi bi-receipt",
                        "invoices.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                    leaf(
                        "Subscriptions",
                        "Langganan",
                        "bi bi-arrow-repeat",
                        "subscriptions.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                    leaf(
                        "Payment channels",
                        "Channel pembayaran",
                        "bi bi-credit-card-2-front",
                        "payment-channels.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                    leaf(
                        "Payment gateways",
                        "Payment gateway",
                        "bi bi-diagram-3",
                        "payment-gateways.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                ],
            ),
            group(
                "Inference",
                "Inferensi",
                "bi bi-cpu",
                "p",
                MANAGEMENT_ROLES,
                &[
                    leaf(
                        "Model catalog",
                        "Katalog model",
                        "bi bi-boxes",
                        "inference.model-cards.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                    leaf(
                        "Providers",
                        "Provider",
                        "bi bi-hdd-network",
                        "inference.providers.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                    leaf(
                        "Usage events",
                        "Event penggunaan",
                        "bi bi-graph-up",
                        "inference.usage-events.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                ],
            ),
            leaf(
                "AI connections",
                "Koneksi AI",
                "bi bi-plug",
                "ai.connections.index",
                "p",
                MANAGEMENT_ROLES,
            ),
            group(
                "Monitoring",
                "Pemantauan",
                "bi bi-activity",
                "p",
                ADMIN_ROLES,
                &[
                    leaf(
                        "Activity log",
                        "Log Aktivitas",
                        "bi bi-journal-text",
                        "activity-logs.index",
                        "c",
                        ADMIN_ROLES,
                    ),
                    leaf(
                        "Error log",
                        "Log Error",
                        "bi bi-bug",
                        "error-logs.index",
                        "c",
                        ADMIN_ROLES,
                    ),
                ],
            ),
            group(
                "Settings",
                "Pengaturan",
                "bi bi-gear",
                "p",
                ADMIN_ROLES,
                &[
                    leaf(
                        "Platform",
                        "Platform",
                        "bi bi-sliders",
                        "settings.platform",
                        "c",
                        ADMIN_ROLES,
                    ),
                    leaf(
                        "Notification audiences",
                        "Audiens notifikasi",
                        "bi bi-bell",
                        "notification-audiences.index",
                        "c",
                        ADMIN_ROLES,
                    ),
                    leaf(
                        "Currencies",
                        "Mata uang",
                        "bi bi-currency-exchange",
                        "currencies.index",
                        "c",
                        ADMIN_ROLES,
                    ),
                ],
            ),
            group(
                "Navigation",
                "Navigasi",
                "bi bi-list-nested",
                "p",
                MANAGEMENT_ROLES,
                &[
                    leaf(
                        "Menu list",
                        "Daftar Menu",
                        "bi bi-list-ul",
                        "menus.index",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                    leaf(
                        "Trashed menus",
                        "Menu Terhapus",
                        "bi bi-trash",
                        "menus.trashed",
                        "c",
                        MANAGEMENT_ROLES,
                    ),
                ],
            ),
        ],
    ),
];

/// `navbarTree()`: the single Home node.
static NAVBAR: [Node; 1] = [leaf("Home", "Beranda", "bi bi-house", "dashboard", "p", &[])];

/// `MenuSeeder::run()`: rebuild both layouts from the package tree.
pub async fn seed() -> laravel::Result<()> {
    let roles = role_ids().await?;

    db::table("menus").delete().await?;

    seed_tree(&SIDEBAR, "sidebar", &roles).await?;
    seed_tree(&NAVBAR, "navbar", &roles).await?;

    Ok(())
}

/// `Role::query()->where('guard_name', 'api')->pluck('id', 'name')`.
async fn role_ids() -> laravel::Result<Vec<(String, String)>> {
    #[derive(laravel::db::FromRow)]
    struct Named {
        name: String,
        id: String,
    }

    let rows: Vec<Named> = db::table("roles")
        .filter(col("guard_name").eq(GUARD))
        .select(["name", "id"])
        .get()
        .await?;

    Ok(rows.into_iter().map(|row| (row.name, row.id)).collect())
}

/// `seedTree()`: insert each node, sync its roles, then descend into its children.
///
/// PHP recurses; Rust walks a work list so the function stays `async fn` without boxing a
/// future per level. The order is the same depth-first order recursion gives: a node's subtree
/// is finished before its next sibling, because children are pushed onto the front.
async fn seed_tree(nodes: &[Node], layout: &str, roles: &[(String, String)]) -> laravel::Result<()> {
    let mut pending: Vec<(usize, &Node, Option<String>)> = nodes.iter().map(|node| (0, node, None)).collect();
    pending.reverse();

    while let Some((order, node, parent_id)) = pending.pop() {
        let id = laravel::str::uuid7().to_string();
        let now = core_platform::support::instant();
        let name = translations(node.name_en, node.name_id);

        db::table("menus")
            .insert(values! {
                id: id.as_str(),
                parent_id: parent_id.as_deref(),
                layout: layout,
                icon: node.icon,
                route: node.route,
                name: laravel::db::Json(name),
                description: laravel::db::Json(Value::Null),
                "type": node.kind,
                "order": order as i64 + 1,
                audience: if node.roles.is_empty() { "auth" } else { "role" },
                created_at: now,
                updated_at: now,
            })
            .await?;

        // `idsForRoles()`: a node naming an unseeded role is a wiring mistake, not a skip — the
        // node would render for nobody and nobody would notice.
        for role_name in node.roles {
            let Some((_, role_id)) = roles.iter().find(|(name, _)| name == role_name) else {
                return Err(laravel::Error::new(
                    500,
                    std::io::Error::other(format!(
                        "MenuSeeder references unseeded role(s): {role_name}. Seed RoleSeeder and \
                         the product role seeders (e.g. the product that owns the contributed node) \
                         before MenuSeeder."
                    )),
                ));
            };

            db::table("menu_roles")
                .insert(values! {
                    menu_id: id.as_str(),
                    role_id: role_id.as_str(),
                })
                .await?;
        }

        let mut children: Vec<(usize, &Node, Option<String>)> = node
            .children
            .iter()
            .enumerate()
            .map(|(order, child)| (order, child, Some(id.clone())))
            .collect();
        children.reverse();
        pending.extend(children);
    }

    Ok(())
}

/// `translations()`: `en` + `id`, filtered to the supported locales in order.
fn translations(english: &str, indonesian: &str) -> Value {
    let mut out = Map::new();
    for locale in core_platform::localization::SUPPORTED {
        let value = if locale == "id" { indonesian } else { english };
        out.insert(locale.to_owned(), json!(value));
    }

    if out.is_empty() {
        out.insert("en".to_owned(), json!(english));
    }

    Value::Object(out)
}
