use laravel::db::Transaction;

/// `invoices`, as PHP's `2026_08_01_100003_create_invoices_table.php`.
///
/// One payable document per `(invoiceable_type, invoiceable_id)`. The three amounts are frozen
/// at creation (`subtotal`, `payment_channel_fee`, `customer_gross_total`), the route and its
/// snapshot are pinned by id, and the `disbursement_*` columns track the money after payment.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("invoices", |table| {
            table.uuid("id").primary();
            table.uuid("invoiceable_id");
            table.string("invoiceable_type");
            table.uuid("payment_gateway_id").nullable();
            table.string("invoice_number").unique();
            table.string("external_transaction_id").nullable();
            table.string("payment_method");
            table.string("payment_channel_code").length(64).nullable();
            table.uuid("payment_channel_route_id").nullable();
            table.uuid("payment_channel_route_snapshot_id").nullable();
            table.decimal("subtotal", 15, 2);
            table.decimal("payment_channel_fee", 15, 2).default(0);
            table.decimal("customer_gross_total", 15, 2);
            table.string("currency").length(3).default("IDR");
            table.string("status");
            table.text("gateway_request_payload").nullable();
            table.text("gateway_response_payload").nullable();
            table.timestamp("paid_at").nullable();
            table.timestamp("expired_at").nullable();
            table.timestamp("withdrawable_at").nullable();
            table.string("disbursement_status").length(32).default("none");
            table.timestamp("disbursement_processing_at").nullable();
            table.timestamp("disbursed_at").nullable();
            table.string("disbursement_reference").nullable();
            table.timestamp("funds_last_reconciled_at").nullable();
            table.timestamps();

            table.index("disbursement_status").name("invoices_disbursement_status_idx");
            table.index(["invoiceable_id", "invoiceable_type"]);
            table.index("payment_channel_code");
            table.unique(["payment_gateway_id", "external_transaction_id"]);
            table.index("status");
            table.index(["withdrawable_at", "disbursement_status"]).name("invoices_withdrawable_disbursement_idx");
            table
                .foreign("payment_channel_route_id").references("payment_channel_routes", "id")
                .null_on_delete();
            table
                .foreign("payment_channel_route_snapshot_id").references("payment_channel_route_snapshots", "id")
                .restrict_on_delete();
            table
                .foreign("payment_gateway_id").references("payment_gateways", "id")
                .restrict_on_delete();
        })
        .await
}
