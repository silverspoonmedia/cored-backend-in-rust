use laravel::db::Transaction;

/// `subscriptions`, as PHP's `2026_07_10_000002_create_subscriptions_table.php`.
///
/// The gateway's own recurring-agreement mirror (name, contact, plan, cycle) — an external
/// subscription, not the Service catalog's purchase or entitlement.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("subscriptions", |table| {
            table.uuid("id").primary();
            table.string("subscription_number").unique();
            table.string("subscriber_name");
            table.string("subscriber_email");
            table.string("subscriber_phone").nullable();
            table.string("plan_name");
            table.text("plan_description").nullable();
            table.string("billing_cycle").length(16);
            table.decimal("amount", 15, 2);
            table.string("currency").length(3).default("IDR");
            table.string("status").length(16).default("trial");
            table.timestamp("trial_ends_at").nullable();
            table.timestamp("started_at").nullable();
            table.timestamp("expires_at").nullable();
            table.boolean("auto_renew").default(true);
            table.timestamp("cancelled_at").nullable();
            table.text("cancellation_reason").nullable();
            table.json("metadata").nullable();
            table.timestamps();

            table.index("status");
        })
        .await
}
