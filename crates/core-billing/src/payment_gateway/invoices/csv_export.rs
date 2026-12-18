//! `Services\InvoiceCsvExportService`: the finance download, streamed row by row.
//!
//! PHP writes with `fputcsv` on `php://output` and `chunkById(200)`; the port honours RFC 4180
//! the same way — a field that carries a comma, a quote, whitespace, or a line break is quoted,
//! and an inner quote is doubled. Every cell is written as the string PHP's cast produces:
//! `(float) '149000.00'` prints `149000`, and a null is the empty field `fputcsv` writes.
//!
//! The filename is `invoices-{Y-m-d-His}.csv` from the application clock, which tests travel.

use serde_json::Value;

use core_platform::support::instant;
use laravel::time::Dates;

use crate::payment_gateway::invoices::service;
use crate::payment_gateway::invoices::requests::ExportInvoice;
use crate::payment_gateway::model::Invoice;

/// `stream($filters)`: the CSV body and its filename, ready for `Download`.
pub async fn stream(filters: &ExportInvoice) -> laravel::Result<(String, String)> {
    let filename = format!("invoices-{}.csv", laravel::now().format("%Y-%m-%d-%H%M%S"));
    let mut body = String::from(csv_line(&headers()));

    for invoice in query(filters).await? {
        body.push_str(&csv_line(&row(&invoice)));
    }

    Ok((filename, body))
}

/// The rows the export writes: `created_at DESC`, the same order the list uses.
pub async fn query(filters: &ExportInvoice) -> laravel::Result<Vec<service::InvoiceRow>> {
    let mut builder = service::query()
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
        .latest("created_at")
        .latest("id");

    if let Some(status) = filters.status.as_deref().filter(|status| !status.is_empty()) {
        builder = builder.filter(laravel::db::col("status").eq(status));
    }
    if let Some(from) = filters.paid_from.as_deref().filter(|from| !from.is_empty()) {
        let bound = day_start(from).unwrap_or_else(instant);
        builder = builder.filter(laravel::db::col("paid_at").ge(bound));
    }
    if let Some(to) = filters.paid_to.as_deref().filter(|to| !to.is_empty()) {
        let bound = day_end(to).unwrap_or_else(instant);
        builder = builder.filter(laravel::db::col("paid_at").le(bound));
    }

    let invoices = service::rows(builder).await?;

    service::hydrate(invoices).await
}

/// `headers()`: the fifteen finance columns, verbatim.
fn headers() -> Vec<String> {
    [
        "invoice_number",
        "status",
        "created_at",
        "paid_at",
        "currency",
        "subtotal",
        "payment_channel_fee",
        "customer_gross_total",
        "payment_channel_code",
        "payment_gateway",
        "route_role",
        "settlement_days",
        "fee_label",
        "external_transaction_id",
        "invoiceable_type",
    ]
    .iter()
    .map(|header| (*header).to_owned())
    .collect()
}

/// `row($invoice)`: the same fifteen cells, each as a string the browser can open.
fn row(rows: &service::InvoiceRow) -> Vec<String> {
    let invoice = &rows.invoice;
    let route = rows.route_snapshot.as_ref();

    vec![
        invoice.invoice_number.clone(),
        invoice.status.clone(),
        timestamp(invoice.created_at),
        timestamp(invoice.paid_at),
        invoice.currency.clone(),
        amount(invoice.subtotal),
        amount(invoice.payment_channel_fee),
        amount(invoice.customer_gross_total),
        invoice.payment_channel_code.clone().unwrap_or_default(),
        gateway_name(rows, invoice),
        route.map_or_else(String::new, |route| route.route_role.as_str().to_owned()),
        route.map_or_else(String::new, |route| route.settlement_days.to_string()),
        route.map_or_else(String::new, |route| {
            crate::payment_gateway::invoices::resources::fee_label(route)
        }),
        invoice.external_transaction_id.clone().unwrap_or_default(),
        invoice.invoiceable_type.clone(),
    ]
}

/// `$invoice->paymentGateway->name ?? $route?->paymentGateway?->name`.
fn gateway_name(rows: &service::InvoiceRow, invoice: &Invoice) -> String {
    let _ = invoice;

    rows.gateway
        .as_ref()
        .or(rows.snapshot_gateway.as_ref())
        .map(|gateway| gateway.name.clone())
        .unwrap_or_default()
}

/// `$invoice->created_at?->toDateTimeString()`: `Y-m-d H:i:s`.
fn timestamp(value: Option<laravel::time::Timestamp>) -> String {
    value.map_or_else(String::new, |at| at.format("%Y-%m-%d %H:%M:%S").to_string())
}

/// `(float) $invoice->subtotal` as `fputcsv` prints it: PHP casts a float with `precision`
/// 14, so `149000.0` writes `149000`, not `149000.00`.
fn amount(value: f64) -> String {
    let value = if value == 0.0 { 0.0 } else { value };

    format!("{value}")
}

/// One CSV record: RFC 4180 quoting, then a `\r\n`-free `\n` terminator, as `fputcsv` defaults.
pub fn csv_line(fields: &[String]) -> String {
    let mut line = String::new();

    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            line.push(',');
        }
        line.push_str(&quote(field));
    }
    line.push('\n');

    line
}

/// `fputcsv`'s own rule: quote when the field holds the delimiter, the enclosure, or any
/// whitespace — a space included, which is why `"Rp 4.000"` and every timestamp are quoted.
fn quote(field: &str) -> String {
    let needs = field.contains([',', '"', '\n', '\r', '\t', ' ']);

    if !needs {
        return field.to_owned();
    }

    format!("\"{}\"", field.replace('"', "\"\""))
}

/// `whereDate('paid_at', '>=', $from)`: the day's start in the reporting timezone.
fn day_start(day: &str) -> Option<laravel::time::Timestamp> {
    day_boundary(day, false)
}

/// `whereDate('paid_at', '<=', $to)`: the last second of the day.
fn day_end(day: &str) -> Option<laravel::time::Timestamp> {
    day_boundary(day, true)
}

fn day_boundary(day: &str, end: bool) -> Option<laravel::time::Timestamp> {
    let mut parts = day.split('-');
    let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else {
        return None;
    };
    let (Ok(year), Ok(month), Ok(day)) = (year.parse::<i16>(), month.parse::<i8>(), day.parse::<i8>()) else {
        return None;
    };

    format!("{year:04}-{month:02}-{day:02}T00:00:00Z")
        .parse::<laravel::time::Timestamp>()
        .ok()
        .map(|start| {
            if end {
                start + std::time::Duration::from_secs(86_399)
            } else {
                start
            }
        })
}

/// The JSON twin of `row()`, for a parity case that checks the body instead of the file.
pub fn row_json(rows: &service::InvoiceRow) -> Value {
    Value::from(row(rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_record_is_a_comma_separated_line() {
        assert_eq!(
            csv_line(&["a".to_owned(), "b".to_owned(), "".to_owned()]),
            "a,b,\n"
        );
    }

    #[test]
    fn a_field_with_a_comma_or_a_quote_is_quoted_and_escaped() {
        assert_eq!(csv_line(&["IDR 4,000".to_owned()]), "\"IDR 4,000\"\n");
        assert_eq!(csv_line(&["say \"hi\"".to_owned()]), "\"say \"\"hi\"\"\"\n");
        assert_eq!(csv_line(&["two\nlines".to_owned()]), "\"two\nlines\"\n");
    }

    #[test]
    fn amounts_read_as_php_prints_a_float() {
        assert_eq!(amount(149_000.0), "149000");
        assert_eq!(amount(343.0), "343");
        assert_eq!(amount(0.5), "0.5");
        assert_eq!(amount(-0.0), "0");
    }

    #[test]
    fn the_headers_are_the_fifteen_finance_columns() {
        let headers = headers();

        assert_eq!(headers.len(), 15);
        assert_eq!(headers[0], "invoice_number");
        assert_eq!(headers[14], "invoiceable_type");
    }

    #[test]
    fn a_day_boundary_spans_the_whole_day() {
        let start = day_start("2026-01-31").expect("instant");
        let end = day_end("2026-01-31").expect("instant");

        assert_eq!(core_platform::support::unix_seconds(end) - core_platform::support::unix_seconds(start), 86_399);
    }

    #[test]
    fn an_unparseable_day_has_no_boundary() {
        assert_eq!(day_start("2026-01"), None);
        assert_eq!(day_end("nope"), None);
    }
}
