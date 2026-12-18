//! `Services\InvoiceService`: the invoice list and one invoice, with the relation set the
//! resources read.
//!
//! PHP eager-loads `paymentGateway`, `paymentChannelRouteSnapshot.paymentGateway`, and the
//! polymorphic `invoiceable`. Rust loads the gateway rows in two batched queries keyed by id
//! and resolves the invoiceable's `status` per row through [`super::payload_row`]'s sibling,
//! [`super::invoiceable_status`] — the same answer `with('invoiceable')` gives the resource.
//!
//! The list is ordered `created_at DESC` exactly as the oracle's `orderByDesc('created_at')`
//! is; the identifier is the tie-breaker so two rows written in the same second keep a stable
//! order for the paginator.

use std::collections::HashMap;

use laravel::db::{self, FromRow};

use crate::payment_gateway::model::{self, Invoice, PaymentChannelRouteSnapshot, PaymentGateway};

/// One list row with what the resource reads beside it.
pub struct InvoiceRow {
    pub invoice: Invoice,
    pub gateway: Option<PaymentGateway>,
    pub route_snapshot: Option<PaymentChannelRouteSnapshot>,
    pub snapshot_gateway: Option<PaymentGateway>,
    pub invoiceable_status: Option<String>,
}

impl InvoiceRow {
    /// The `InvoiceRelations` borrow the resource takes.
    pub fn relations(&self) -> super::resources::InvoiceRelations<'_> {
        super::resources::InvoiceRelations {
            gateway: self.gateway.as_ref(),
            payment_gateway_loaded: true,
            route_snapshot: self.route_snapshot.as_ref(),
            snapshot_gateway: self.snapshot_gateway.as_ref(),
            invoiceable_status: self.invoiceable_status.clone(),
            checkout_session: None,
        }
    }
}

/// `list()`: every invoice, newest first, with its relations resolved.
pub async fn list() -> laravel::Result<Vec<InvoiceRow>> {
    let invoices = rows(db::table("invoices").latest("created_at").latest("id")).await?;
    hydrate(invoices).await
}

/// `get($id)`: one invoice or PHP's `404` from `findOrFail`.
pub async fn get(id: &str) -> laravel::Result<InvoiceRow> {
    let invoice = match model::invoice(id).await? {
        Some(invoice) => invoice,
        None => return Err(binding_miss()),
    };

    let mut rows = hydrate(vec![invoice]).await?;

    rows.pop().map_or_else(|| Err(binding_miss()), Ok)
}

/// The same projection `list()` reads, filtered by the export's own window.
pub(crate) fn query() -> db::Builder {
    db::table("invoices")
}

/// Read the rows behind a builder, keeping its ordering.
pub(crate) async fn rows(query: db::Builder) -> laravel::Result<Vec<Invoice>> {
    let records: Vec<model::InvoiceRow> = query
        .select([
            "id",
            "invoiceable_id",
            "invoiceable_type",
            "payment_gateway_id",
            "invoice_number",
            "external_transaction_id",
            "payment_method",
            "payment_channel_code",
            "payment_channel_route_id",
            "payment_channel_route_snapshot_id",
            "subtotal",
            "payment_channel_fee",
            "customer_gross_total",
            "currency",
            "status",
            "paid_at",
            "expired_at",
            "withdrawable_at",
            "disbursement_status",
            "disbursement_processing_at",
            "disbursed_at",
            "disbursement_reference",
            "funds_last_reconciled_at",
            "created_at",
            "updated_at",
        ])
        .get()
        .await?;

    Ok(records.into_iter().map(Invoice::from).collect())
}

/// Bind every relation in three batched reads, then resolve each invoiceable's status.
pub async fn hydrate(invoices: Vec<Invoice>) -> laravel::Result<Vec<InvoiceRow>> {
    if invoices.is_empty() {
        return Ok(Vec::new());
    }

    let gateway_ids = distinct(invoices.iter().filter_map(|invoice| invoice.payment_gateway_id.clone()));
    let gateways = gateways_by_id(&gateway_ids).await?;

    let snapshot_ids = distinct(
        invoices
            .iter()
            .filter_map(|invoice| invoice.payment_channel_route_snapshot_id.clone()),
    );
    let snapshots = snapshots_by_id(&snapshot_ids).await?;
    let snapshot_gateway_ids = distinct(
        snapshots
            .values()
            .map(|snapshot| snapshot.payment_gateway_id.clone()),
    );
    let snapshot_gateways = gateways_by_id(&snapshot_gateway_ids).await?;

    let mut rows = Vec::with_capacity(invoices.len());
    for invoice in invoices {
        let gateway = invoice
            .payment_gateway_id
            .as_ref()
            .and_then(|id| gateways.get(id).cloned());
        let route_snapshot = invoice
            .payment_channel_route_snapshot_id
            .as_ref()
            .and_then(|id| snapshots.get(id).cloned());
        let snapshot_gateway = route_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot_gateways.get(&snapshot.payment_gateway_id).cloned());
        let invoiceable_status = super::invoiceable_status(&invoice).await?;

        rows.push(InvoiceRow {
            invoice,
            gateway,
            route_snapshot,
            snapshot_gateway,
            invoiceable_status,
        });
    }

    Ok(rows)
}

/// `PaymentGateway::query()->whereIn('id', $ids)->get()->keyBy('id')`.
async fn gateways_by_id(ids: &[String]) -> laravel::Result<HashMap<String, PaymentGateway>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    #[derive(FromRow)]
    struct Row {
        id: String,
        name: String,
        display_name: String,
        is_active: bool,
        priority: i64,
        created_at: Option<laravel::time::Timestamp>,
        updated_at: Option<laravel::time::Timestamp>,
    }

    let rows: Vec<Row> = db::table("payment_gateways")
        .select(["id", "name", "display_name", "is_active", "priority", "created_at", "updated_at"])
        .filter(db::col("id").is_in(ids.to_vec()))
        .get()
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let gateway = PaymentGateway {
                id: row.id,
                name: row.name,
                display_name: row.display_name,
                is_active: row.is_active,
                priority: row.priority,
                created_at: row.created_at,
                updated_at: row.updated_at,
            };

            (gateway.id.clone(), gateway)
        })
        .collect())
}

/// `loadMissing('paymentChannelRouteSnapshot.paymentGateway')` for a whole page.
async fn snapshots_by_id(ids: &[String]) -> laravel::Result<HashMap<String, PaymentChannelRouteSnapshot>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    #[derive(FromRow)]
    struct Row {
        id: String,
        payment_channel_code: String,
        payment_gateway_id: String,
        provider_payment_type: String,
        provider_payment_channel: Option<String>,
        route_role: String,
        settlement_days: i64,
        fee_flat: Option<i64>,
        #[db(rename = "fee_percent")]
        fee_percent: Option<laravel::numeric::Decimal>,
        fee_vat_inclusive: bool,
        policy_tag: Option<String>,
        captured_at: Option<laravel::time::Timestamp>,
        created_at: Option<laravel::time::Timestamp>,
        updated_at: Option<laravel::time::Timestamp>,
    }

    let rows: Vec<Row> = db::table("payment_channel_route_snapshots")
        .select([
            "id",
            "payment_channel_code",
            "payment_gateway_id",
            "provider_payment_type",
            "provider_payment_channel",
            "route_role",
            "settlement_days",
            "fee_flat",
            "fee_percent",
            "fee_vat_inclusive",
            "policy_tag",
            "captured_at",
            "created_at",
            "updated_at",
        ])
        .filter(db::col("id").is_in(ids.to_vec()))
        .get()
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let snapshot = PaymentChannelRouteSnapshot {
                id: row.id,
                payment_channel_code: row.payment_channel_code,
                payment_gateway_id: row.payment_gateway_id,
                provider_payment_type: row.provider_payment_type,
                provider_payment_channel: row.provider_payment_channel,
                route_role: crate::payment_gateway::enums::PaymentRouteRole::parse(&row.route_role)
                    .unwrap_or(crate::payment_gateway::enums::PaymentRouteRole::Primary),
                settlement_days: row.settlement_days,
                fee_flat: row.fee_flat,
                fee_percent: row.fee_percent.and_then(|value| value.to_f64()),
                fee_vat_inclusive: row.fee_vat_inclusive,
                policy_tag: row.policy_tag,
                captured_at: row.captured_at,
                created_at: row.created_at,
                updated_at: row.updated_at,
            };

            (snapshot.id.clone(), snapshot)
        })
        .collect())
}

fn distinct(values: impl Iterator<Item = String>) -> Vec<String> {
    let mut values: Vec<String> = values.collect();
    values.sort();
    values.dedup();

    values
}

/// `findOrFail()`: the envelope the route-model binding answers.
fn binding_miss() -> laravel::Error {
    core_platform::support::envelope::error_of(
        core_platform::localization::get(core_platform::localization::FALLBACK, "api/common.data_not_found"),
        404,
        None,
    )
}
