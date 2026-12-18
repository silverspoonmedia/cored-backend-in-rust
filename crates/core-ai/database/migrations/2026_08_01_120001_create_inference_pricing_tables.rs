use laravel::db::Transaction;

/// The inference catalog, as PHP's `2026_08_01_120001_create_inference_pricing_tables.php`.
///
/// Model cards are provider-independent slugs; provider rows name an inference vendor; and the
/// rate per (provider, card) is snapshotted whenever a sync observes a new price, so a usage
/// event can always be priced with the rate that was live when it ran.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("ai_model_cards", |table| {
            table.uuid("id").primary();
            table.string("slug").length(128).unique();
            table.string("display_name").nullable();
            table.boolean("is_active").default(true);
            table.boolean("needs_rate_classification").default(false);
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("ai_inference_providers", |table| {
            table.uuid("id").primary();
            table.string("slug").length(64).unique();
            table.string("name").length(128);
            table.boolean("is_active").default(true);
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("ai_provider_model_rates", |table| {
            table.uuid("id").primary();
            table.uuid("inference_provider_id");
            table.uuid("model_card_id");
            table.decimal("input_per_million_usd", 10, 4);
            table.decimal("output_per_million_usd", 10, 4);
            table.timestamps();

            table.unique(["inference_provider_id", "model_card_id"]).name("apmr_provider_card_unique");
            table
                .foreign("inference_provider_id").references("ai_inference_providers", "id")
                .cascade_on_delete();
            table
                .foreign("model_card_id").references("ai_model_cards", "id")
                .cascade_on_delete();
        })
        .await?;

    tx.schema()
        .create("ai_model_rate_snapshots", |table| {
            table.uuid("id").primary();
            table.uuid("model_card_id");
            table.string("model_slug").length(128);
            table.uuid("inference_provider_id").nullable();
            table.decimal("input_per_million_usd", 10, 4);
            table.decimal("output_per_million_usd", 10, 4);
            table.string("rate_source").length(32).default("known");
            table.timestamp("captured_at");
            table.timestamps();

            table
                .unique([
                    "inference_provider_id",
                    "model_slug",
                    "input_per_million_usd",
                    "output_per_million_usd",
                ])
                .name("amrs_provider_slug_rates_unique");
            table.index(["model_slug", "captured_at"]);
            table
                .foreign("model_card_id").references("ai_model_cards", "id")
                .restrict_on_delete();
            table
                .foreign("inference_provider_id").references("ai_inference_providers", "id")
                .null_on_delete();
        })
        .await
}
