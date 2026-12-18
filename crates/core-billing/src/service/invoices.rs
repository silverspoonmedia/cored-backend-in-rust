//! The PaymentGateway seam the Service domain calls, kept to the one operation checkout and
//! the quantity edit need until F5c ports invoices.
//!
//! PHP injects `InvoiceAttachableServiceInterface` here. A host that has not wired an invoice
//! store yet gets a pending invoice row with no channel and no provider reference, which is
//! exactly what the SPA needs to show "pay this purchase".

use core_platform::support::instant;

use crate::service::quote::round_to;
use crate::service::model::ServicePurchase;

/// One `invoices` row as the attach path creates it.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingInvoice {
    pub id: String,
    pub invoiceable_id: String,
    pub invoiceable_type: String,
    pub currency: String,
    pub subtotal: f64,
    pub customer_gross_total: f64,
    pub status: String,
    pub payment_gateway_id: Option<String>,
}

/// `createPendingInvoiceForServicePurchase()`: `invoiceable_type = service_purchase`, the
/// settlement amount rounded at the currency's precision (`IDR` to the unit).
pub async fn create_pending_invoice_for_service_purchase(
    purchase: &ServicePurchase,
    payment_gateway_id: Option<&str>,
) -> laravel::Result<PendingInvoice> {
    let currency = if purchase.settlement_currency.trim().is_empty() {
        "IDR".to_owned()
    } else {
        purchase.settlement_currency.trim().to_uppercase()
    };
    let amount = if currency == "IDR" {
        round_to(purchase.settlement_amount, 0)
    } else {
        round_to(purchase.settlement_amount, 2)
    };

    let invoice = PendingInvoice {
        id: crate::currency::exchange_rates::uuid_v7(),
        invoiceable_id: purchase.id.clone(),
        invoiceable_type: "service_purchase".to_owned(),
        currency,
        subtotal: amount,
        customer_gross_total: amount,
        status: "pending".to_owned(),
        payment_gateway_id: payment_gateway_id.map(str::to_owned),
    };

    let now = instant();
    laravel::db::table("invoices")
        .insert(laravel::db::values! {
            id: invoice.id.as_str(),
            invoiceable_id: invoice.invoiceable_id.as_str(),
            invoiceable_type: invoice.invoiceable_type.as_str(),
            payment_gateway_id: invoice.payment_gateway_id.clone(),
            invoice_number: generate_invoice_number().await?,
            payment_method: "pending",
            currency: invoice.currency.as_str(),
            subtotal: crate::currency::model::decimal_bind(invoice.subtotal),
            customer_gross_total: crate::currency::model::decimal_bind(invoice.customer_gross_total),
            status: invoice.status.as_str(),
            created_at: now,
            updated_at: now,
        })
        .await?;

    Ok(invoice)
}

/// `Invoice::generateInvoiceNumber()`: `INV-{Ymd}-{6 upper alnum}`, five attempts.
pub async fn generate_invoice_number() -> laravel::Result<String> {
    for _ in 0..5 {
        let days = core_platform::support::unix_seconds(instant()).div_euclid(86_400);
        let (year, month, day) = crate::service::enums::civil_from_days(days);
        let candidate = format!("INV-{year:04}{month:02}{day:02}-{}", random_suffix());

        let taken: Option<u64> = laravel::db::table("invoices")
            .filter(laravel::db::col("invoice_number").eq(candidate.as_str()))
            .count()
            .await
            .ok();

        if taken == Some(0) {
            return Ok(candidate);
        }
    }

    Err(crate::service::ledger::data_not_found())
}

/// `strtoupper(Str::random(6))` from the process uuid, which is v7 and therefore unique per call.
fn random_suffix() -> String {
    const ALPHANUM: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

    let seed = crate::currency::exchange_rates::uuid_v7();
    seed.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|byte| ALPHANUM[(byte as usize) % ALPHANUM.len()] as char)
        .chain(ALPHANUM.iter().map(|byte| *byte as char))
        .take(6)
        .collect()
}
