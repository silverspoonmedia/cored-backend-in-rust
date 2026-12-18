//! `Services\PaymentIncomeAnalyticsService`: the finance screen's overview, its three
//! breakdowns, the daily series, and the drill-down list behind them.
//!
//! The one filter that matters is the **basis**: every read walks invoices whose `paid_at`
//! (default) or `withdrawable_at` sits inside the reporting window, and only the two settled
//! statuses — `paid` and `partially_refunded`. The window is a calendar day in
//! `payment.reporting_timezone` (`Asia/Jakarta` here), so `from` opens at that zone's midnight
//! and `to` closes on its last second; the raw column still stores UTC.
//!
//! The pipeline splits the same set by where the money is: no `withdrawable_at` yet
//! (`awaiting_settlement`), withdrawable and unpaid-or-failed (`ready_to_disburse`), in a
//! payout (`in_payout`), `completed` (`disbursed`), and `failed` (`failed_payout`) — a bucket
//! that overlaps the second one on purpose, exactly as PHP's `whereIn` does.
//!
//! Every money figure is the raw number PHP casts plus a `*_formatted` companion from
//! `MoneyPresenter`, always in `IDR`: the reports are settlement-only.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use core_platform::settings::{DatabaseSettingsTable, setting_config};
use core_platform::support::instant;
use laravel::time::Dates;

use crate::payment_gateway::enums::DisbursementStatus;
use crate::payment_gateway::invoices::requests::IncomeFilters;
use crate::payment_gateway::invoices::service::{self, InvoiceRow};
use crate::payment_gateway::model::Invoice;

/// `PaymentIncomeAnalyticsService::PAID_STATUSES`.
pub const PAID_STATUSES: [&str; 2] = ["paid", "partially_refunded"];

/// `MoneyPresenter` is always asked for `IDR`, whatever the invoice's own currency is.
pub const REPORT_CURRENCY: &str = "IDR";

/// The page the drill-down defaults to.
pub const DEFAULT_PER_PAGE: u32 = 20;
pub const MAX_PER_PAGE: u32 = 100;

/// `overview($filters)`: the whole dashboard body in one answer.
pub async fn overview(filters: &IncomeFilters) -> laravel::Result<Value> {
    let basis = filters.resolved_basis().to_owned();
    let timezone = reporting_timezone().await;
    let scoped = paid_invoices(filters, &timezone).await?;

    let mut object = Map::new();
    object.insert("filters".to_owned(), filters_json(filters, &basis));
    object.insert("summary".to_owned(), summary(&scoped));
    object.insert("pipeline".to_owned(), pipeline(&scoped));
    object.insert(
        "by_gateway".to_owned(),
        breakdown(&scoped, Breakdown::Gateway),
    );
    object.insert("by_channel".to_owned(), breakdown(&scoped, Breakdown::Channel));
    object.insert(
        "by_invoiceable_type".to_owned(),
        breakdown(&scoped, Breakdown::InvoiceableType),
    );
    object.insert("daily".to_owned(), daily(&scoped, &basis));

    Ok(Value::Object(object))
}

/// `invoicesPaginated($filters, $perPage)`: one page of the drill-down.
pub async fn invoices_paginated(filters: &IncomeFilters, per_page: u32, page: u32) -> laravel::Result<IncomePage> {
    let basis = filters.resolved_basis().to_owned();
    let timezone = reporting_timezone().await;
    let mut scoped = paid_invoices(filters, &timezone).await?;

    sort_by_basis(&mut scoped, &basis);

    let total = scoped.len();
    let per_page = per_page.clamp(1, MAX_PER_PAGE);
    let last_page = ((total as u32).div_ceil(per_page)).max(1);
    let page = page.max(1);
    let offset = ((page - 1) as usize) * per_page as usize;

    let rows: Vec<InvoiceRow> = scoped.into_iter().skip(offset).take(per_page as usize).collect();

    let mut pagination = Map::new();
    pagination.insert("current_page".to_owned(), Value::from(page));
    pagination.insert("last_page".to_owned(), Value::from(last_page));
    pagination.insert("per_page".to_owned(), Value::from(per_page));
    pagination.insert("total".to_owned(), Value::from(total));

    Ok(IncomePage {
        rows,
        pagination: Value::Object(pagination),
    })
}

/// The drill-down's rows, kept beside the page body for the handler to render.
pub struct IncomePage {
    pub rows: Vec<InvoiceRow>,
    pub pagination: Value,
}

impl IncomePage {
    /// The `{ items: [...], pagination: {...} }` body, once the handler rendered each row.
    pub fn body(self, items: Vec<Value>) -> Value {
        let mut object = Map::new();
        object.insert("items".to_owned(), Value::Array(items));
        object.insert("pagination".to_owned(), self.pagination);

        Value::Object(object)
    }
}

/// `paidInvoicesQuery($filters)`: settled invoices with a basis date inside the window.
///
/// The rows arrive unsorted; [`sort_by_basis`] is what the drill-down calls, while the
/// overview's aggregates do not depend on order.
pub async fn paid_invoices(filters: &IncomeFilters, timezone: &str) -> laravel::Result<Vec<InvoiceRow>> {
    let basis = filters.resolved_basis();
    let column = if basis == "withdrawable_at" {
        "withdrawable_at"
    } else {
        "paid_at"
    };

    let invoices = service::rows(service::query().select(INVOICE_COLUMNS).filter(
        laravel::db::col("status").is_in(PAID_STATUSES.to_vec()) & laravel::db::col(column).is_not_null(),
    ))
    .await?;

    let from = filters.from.as_deref().and_then(|from| day_start(from, timezone));
    let to = filters.to.as_deref().and_then(|to| day_end(to, timezone));

    let filtered: Vec<Invoice> = invoices
        .into_iter()
        .filter(|invoice| {
            let Some(at) = basis_at(invoice, column) else {
                return false;
            };

            from.is_none_or(|from| at >= from) && to.is_none_or(|to| at <= to)
        })
        .collect();

    let rows = service::hydrate(filtered).await?;

    Ok(match filters.gateway.as_deref().filter(|gateway| !gateway.is_empty()) {
        Some(gateway) => rows
            .into_iter()
            .filter(|row| row.gateway.as_ref().is_some_and(|found| found.name == gateway))
            .collect(),
        None => rows,
    })
}

/// `orderByDesc($basis)->orderByDesc('created_at')`, with the id as a stable tie-breaker.
pub fn sort_by_basis(rows: &mut [InvoiceRow], basis: &str) {
    rows.sort_by(|left, right| {
        let column = if basis == "withdrawable_at" {
            "withdrawable_at"
        } else {
            "paid_at"
        };

        let left_basis = basis_at(&left.invoice, column);
        let right_basis = basis_at(&right.invoice, column);

        right_basis
            .cmp(&left_basis)
            .then_with(|| right.invoice.created_at.cmp(&left.invoice.created_at))
            .then_with(|| right.invoice.id.cmp(&left.invoice.id))
    });
}

fn basis_at(invoice: &Invoice, column: &str) -> Option<laravel::time::Timestamp> {
    if column == "withdrawable_at" {
        invoice.withdrawable_at
    } else {
        invoice.paid_at
    }
}

/// The projections the aggregate path reads.
const INVOICE_COLUMNS: [&str; 25] = [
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
];

/// `filters` echo: the values the request asked for, and the basis actually applied.
fn filters_json(filters: &IncomeFilters, basis: &str) -> Value {
    let mut object = Map::new();
    object.insert("from".to_owned(), optional(filters.from.clone()));
    object.insert("to".to_owned(), optional(filters.to.clone()));
    object.insert("basis".to_owned(), Value::String(basis.to_owned()));
    object.insert("gateway".to_owned(), optional(filters.gateway.clone()));

    Value::Object(object)
}

/// `moneySummary()`: five numbers, each with its `formatted` twin, and the currency.
fn summary(rows: &[InvoiceRow]) -> Value {
    let count = rows.len();
    let service_revenue: f64 = rows.iter().map(|row| row.invoice.subtotal).sum();
    let buyer_fees: f64 = rows.iter().map(|row| row.invoice.payment_channel_fee).sum();
    let cash_collected: f64 = rows.iter().map(|row| row.invoice.customer_gross_total).sum();
    let avg_order_value = if count == 0 {
        0.0
    } else {
        service_revenue / count as f64
    };

    let mut object = Map::new();
    object.insert("invoice_count".to_owned(), Value::from(count));
    insert_money(&mut object, "service_revenue", service_revenue);
    insert_money(&mut object, "buyer_fees", buyer_fees);
    insert_money(&mut object, "cash_collected", cash_collected);
    insert_money(&mut object, "avg_order_value", avg_order_value);
    object.insert("currency".to_owned(), Value::String(REPORT_CURRENCY.to_owned()));

    Value::Object(object)
}

/// `pipelineBuckets($filters)`: five buckets, each a count and a revenue.
fn pipeline(rows: &[InvoiceRow]) -> Value {
    let awaiting: Vec<&InvoiceRow> = rows
        .iter()
        .filter(|row| row.invoice.withdrawable_at.is_none())
        .collect();
    let ready: Vec<&InvoiceRow> = rows
        .iter()
        .filter(|row| {
            row.invoice.withdrawable_at.is_some()
                && matches!(
                    row.invoice.disbursement_status,
                    DisbursementStatus::None | DisbursementStatus::Eligible | DisbursementStatus::Failed
                )
        })
        .collect();
    let in_payout: Vec<&InvoiceRow> = rows
        .iter()
        .filter(|row| row.invoice.disbursement_status == DisbursementStatus::Processing)
        .collect();
    let disbursed: Vec<&InvoiceRow> = rows
        .iter()
        .filter(|row| row.invoice.disbursement_status == DisbursementStatus::Completed)
        .collect();
    let failed: Vec<&InvoiceRow> = rows
        .iter()
        .filter(|row| row.invoice.disbursement_status == DisbursementStatus::Failed)
        .collect();

    let mut object = Map::new();
    object.insert("awaiting_settlement".to_owned(), bucket(awaiting));
    object.insert("ready_to_disburse".to_owned(), bucket(ready));
    object.insert("in_payout".to_owned(), bucket(in_payout));
    object.insert("disbursed".to_owned(), bucket(disbursed));
    object.insert("failed_payout".to_owned(), bucket(failed));

    Value::Object(object)
}

fn bucket(rows: Vec<&InvoiceRow>) -> Value {
    let revenue: f64 = rows.iter().map(|row| row.invoice.subtotal).sum();

    let mut object = Map::new();
    object.insert("invoice_count".to_owned(), Value::from(rows.len()));
    object.insert("service_revenue".to_owned(), Value::from(revenue));
    object.insert(
        "service_revenue_formatted".to_owned(),
        formatted(Some(revenue)),
    );

    Value::Object(object)
}

/// Which column the breakdown groups by.
#[derive(Clone, Copy)]
enum Breakdown {
    Gateway,
    Channel,
    InvoiceableType,
}

/// `breakdownBy{Gateway,Channel,InvoiceableType}()`: rows by revenue, the channel list capped
/// at PHP's `limit(15)`.
fn breakdown(rows: &[InvoiceRow], by: Breakdown) -> Value {
    let mut groups: BTreeMap<String, Vec<&InvoiceRow>> = BTreeMap::new();

    for row in rows {
        let label = match by {
            Breakdown::Gateway => row
                .gateway
                .as_ref()
                .map_or_else(|| "unknown".to_owned(), |gateway| gateway.name.clone()),
            Breakdown::Channel => row
                .invoice
                .payment_channel_code
                .clone()
                .filter(|code| !code.is_empty())
                .unwrap_or_else(|| "unknown".to_owned()),
            Breakdown::InvoiceableType => {
                let value = row.invoice.invoiceable_type.clone();
                if value.is_empty() { "unknown".to_owned() } else { value }
            }
        };

        groups.entry(label).or_default().push(row);
    }

    let mut described: Vec<(String, f64, Value)> = groups
        .into_iter()
        .map(|(label, rows)| {
            let revenue: f64 = rows.iter().map(|row| row.invoice.subtotal).sum();

            (label.clone(), revenue, breakdown_row(&label, &rows))
        })
        .collect();

    // `orderByDesc('service_revenue')`, then the label so ties keep a stable order.
    described.sort_by(|left, right| {
        right
            .1
            .partial_cmp(&left.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| left.0.cmp(&right.0))
    });

    if matches!(by, Breakdown::Channel) {
        described.truncate(15);
    }

    Value::Array(described.into_iter().map(|(_, _, row)| row).collect())
}

fn breakdown_row(label: &str, rows: &[&InvoiceRow]) -> Value {
    let service_revenue: f64 = rows.iter().map(|row| row.invoice.subtotal).sum();
    let buyer_fees: f64 = rows.iter().map(|row| row.invoice.payment_channel_fee).sum();
    let cash_collected: f64 = rows.iter().map(|row| row.invoice.customer_gross_total).sum();

    let mut object = Map::new();
    object.insert("label".to_owned(), Value::String(label.to_owned()));
    object.insert("invoice_count".to_owned(), Value::from(rows.len()));
    insert_money(&mut object, "service_revenue", service_revenue);
    insert_money(&mut object, "buyer_fees", buyer_fees);
    insert_money(&mut object, "cash_collected", cash_collected);

    Value::Object(object)
}

/// `dailySeries($query, $basis, $currency)`: one row per calendar day, ascending.
fn daily(rows: &[InvoiceRow], basis: &str) -> Value {
    let mut days: BTreeMap<String, Vec<&InvoiceRow>> = BTreeMap::new();

    for row in rows {
        let Some(at) = basis_at(&row.invoice, if basis == "withdrawable_at" { "withdrawable_at" } else { "paid_at" })
        else {
            continue;
        };

        days.entry(at.format("%Y-%m-%d").to_string()).or_default().push(row);
    }

    let series: Vec<Value> = days
        .into_iter()
        .map(|(day, rows)| {
            let service_revenue: f64 = rows.iter().map(|row| row.invoice.subtotal).sum();
            let cash_collected: f64 = rows.iter().map(|row| row.invoice.customer_gross_total).sum();

            let mut object = Map::new();
            object.insert("day".to_owned(), Value::String(day));
            object.insert("invoice_count".to_owned(), Value::from(rows.len()));
            insert_money(&mut object, "service_revenue", service_revenue);
            insert_money(&mut object, "cash_collected", cash_collected);

            Value::Object(object)
        })
        .collect();

    Value::Array(series)
}

/// `'service_revenue' => (float) …` beside `'service_revenue_formatted' => …`.
fn insert_money(object: &mut Map<String, Value>, key: &str, amount: f64) {
    object.insert(key.to_owned(), Value::from(amount));
    object.insert(format!("{key}_formatted"), formatted(Some(amount)));
}

/// `MoneyPresenter::formatted($amount, 'IDR')`, always the fallback locale: a report is money
/// in the settlement currency, and PHP renders it with `en` grouping whatever the request is.
fn formatted(amount: Option<f64>) -> Value {
    amount.map_or(Value::Null, |amount| {
        Value::String(
            core_platform::support::presentation::money::formatted(
                Some(&Value::from(amount)),
                Some(REPORT_CURRENCY),
                core_platform::localization::FALLBACK,
            )
            .unwrap_or_default(),
        )
    })
}

fn optional(value: Option<String>) -> Value {
    value.map_or(Value::Null, Value::String)
}

/// `setting_config('payment.reporting_timezone', 'Asia/Jakarta')`.
pub async fn reporting_timezone() -> String {
    let store = core_platform::settings::CachedSettingsStore {
        table: DatabaseSettingsTable,
    };

    setting_config(&store, "payment.reporting_timezone", Some(Value::String("Asia/Jakarta".to_owned())))
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_str().map(str::to_owned))
        .filter(|zone| !zone.trim().is_empty())
        .unwrap_or_else(|| "Asia/Jakarta".to_owned())
}

/// `Carbon::parse($value, $tz)->startOfDay()`: that zone's midnight, as a UTC instant.
pub fn day_start(day: &str, timezone: &str) -> Option<laravel::time::Timestamp> {
    civil_midnight(day, timezone)
}

/// `Carbon::parse($value, $tz)->endOfDay()`: the last second of that zone's day.
pub fn day_end(day: &str, timezone: &str) -> Option<laravel::time::Timestamp> {
    civil_midnight(day, timezone).map(|start| start + std::time::Duration::from_secs(86_399))
}

fn civil_midnight(day: &str, timezone: &str) -> Option<laravel::time::Timestamp> {
    use laravel::time::tz::TimeZone;

    let trimmed = day.trim();
    let date = trimmed.split(['T', ' ']).next().unwrap_or(trimmed);
    let mut parts = date.split('-');
    let year: i16 = parts.next()?.parse().ok()?;
    let month: i8 = parts.next()?.parse().ok()?;
    let day: i8 = parts.next()?.parse().ok()?;

    let zone = TimeZone::get(timezone)
        .or_else(|_| TimeZone::get("Asia/Jakarta"))
        .ok()?;
    let civil = laravel::time::civil::Date::new(year, month, day).ok()?;

    civil
        .to_zoned_datetime(zone)
        .ok()
        .map(|zoned| zoned.timestamp())
}

/// The last write the module does: nothing. The analytics path is read-only, so the clock
/// only shows up in the empty-window default the handler asks for.
pub fn default_window() -> (String, String) {
    let now = instant();
    let to = now.format("%Y-%m-%d").to_string();
    let from = (now - std::time::Duration::from_secs(29 * 86_400))
        .format("%Y-%m-%d")
        .to_string();

    (from, to)
}

#[cfg(test)]
mod tests {
    use laravel::testing::prelude::*;

    use super::*;

    /// `#[laravel::test]` boots the application from this crate, so `laravel::now()` — which
    /// the default window reads — has the clock it needs.
    fn create() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create()
    }

    #[laravel::test(app = create)]
    fn the_default_window_spans_thirty_days() {
        let (from, to) = default_window();

        assert!(from < to, "{from} < {to}");
    }

    #[test]
    fn a_day_boundary_is_the_reporting_zones_midnight() {
        // `Asia/Jakarta` is UTC+7: 2026-01-31T00:00 local is 2026-01-30T17:00 UTC.
        let start = day_start("2026-01-31", "Asia/Jakarta").expect("instant");
        assert_eq!(start.format("%Y-%m-%dT%H:%M:%SZ").to_string(), "2026-01-30T17:00:00Z");

        let end = day_end("2026-01-31", "Asia/Jakarta").expect("instant");
        assert_eq!(end.format("%Y-%m-%dT%H:%M:%SZ").to_string(), "2026-01-31T16:59:59Z");
    }

    #[test]
    fn an_unknown_zone_falls_back_to_jakarta() {
        assert_eq!(
            day_start("2026-01-31", "Mars/Olympus"),
            day_start("2026-01-31", "Asia/Jakarta")
        );
    }

    #[test]
    fn a_report_money_figure_is_idr_with_en_grouping() {
        assert_eq!(formatted(Some(198_000.0)), serde_json::json!("IDR 198,000.00"));
        assert_eq!(formatted(Some(0.0)), serde_json::json!("IDR 0.00"));
    }
}
