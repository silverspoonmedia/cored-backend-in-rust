//! `App\Domain\PaymentGateway`: the invoice list, its CSV export, the single-invoice read, and
//! the payment-income analytics the finance screen draws.
//!
//! | Rust | PHP |
//! | --- | --- |
//! | [`requests`] | `Http\Requests\{IndexInvoiceRequest,ExportInvoiceRequest,PaymentIncomeRequest}` |
//! | [`resources`] | `Http\Resources\{InvoiceResource,PaymentIncomeInvoiceResource,PaymentChannelRouteSnapshotResource}` |
//! | [`row_action`] | `Support\ListActions\InvoiceQueryRowActions` |
//! | [`service`] | `Services\InvoiceService` |
//! | [`csv_export`] | `Services\InvoiceCsvExportService` |
//! | [`analytics`] | `Services\PaymentIncomeAnalyticsService` |
//! | [`session`] | `Services\Payment\{InvoiceCheckoutInstructionResolver,PaymentInstructionNormalizer}` |

pub mod analytics;
pub mod authorizer;
pub mod checkout_service;
pub mod csv_export;
pub mod requests;
pub mod resources;
pub mod row_action;
pub mod service;
pub mod session;

use laravel::db::{self, FromRow};
use laravel::time::Timestamp;

use crate::payment_gateway::model::Invoice;

/// The columns the checkout-session resolver reads beside the plain projection: the two sealed
/// gateway payloads, which `InvoiceRow` leaves out because every list read would pay for them.
#[derive(FromRow)]
pub struct InvoicePayloadRow {
    pub id: String,
    pub invoiceable_id: String,
    pub invoiceable_type: String,
    pub payment_gateway_id: Option<String>,
    pub external_transaction_id: Option<String>,
    pub payment_channel_code: Option<String>,
    pub currency: String,
    pub status: String,
    pub gateway_request_payload: Option<String>,
    pub gateway_response_payload: Option<String>,
    pub expired_at: Option<Timestamp>,
}

/// `Invoice::query()->find($id)`, with the payload columns `InvoiceResource` decrypts.
pub async fn payload_row(id: &str) -> laravel::Result<Option<InvoicePayloadRow>> {
    db::table("invoices")
        .select([
            "id",
            "invoiceable_id",
            "invoiceable_type",
            "payment_gateway_id",
            "external_transaction_id",
            "payment_channel_code",
            "currency",
            "status",
            "gateway_request_payload",
            "gateway_response_payload",
            "expired_at",
        ])
        .filter(db::col("id").eq(id))
        .first()
        .await
}

/// `Invoice::query()->with('invoiceable')`: the polymorphic parent's own `status`, which the
/// resource surfaces as `invoiceable_status`.
pub async fn invoiceable_status(invoice: &Invoice) -> laravel::Result<Option<String>> {
    #[derive(FromRow)]
    struct Status {
        status: Option<String>,
    }

    let table = match invoice.invoiceable_type.as_str() {
        "service_purchase" | "App\\Domain\\Service\\Models\\ServicePurchase" => "service_purchases",
        "subscription" | "App\\Domain\\PaymentGateway\\Models\\Subscription" => "subscriptions",
        _ => return Ok(None),
    };

    let row: Option<Status> = db::table(table)
        .select(["status"])
        .filter(db::col("id").eq(invoice.invoiceable_id.as_str()))
        .first()
        .await?;

    Ok(row.and_then(|row| row.status).filter(|status| !status.is_empty()))
}
