//! `Support\ListActions\InvoiceQueryRowActions`: the invoice list's one action.
//!
//! Every reader gets the same link: an invoice is a document they already own or already
//! administer, so the row carries no permission-dependent variant — PHP returns `[]` for a
//! model that is not an `Invoice`, which Rust cannot construct here.

use std::collections::BTreeMap;

use serde_json::Value;

use core_platform::localization;
use core_platform::support::row_action::QueryRowAction;

use crate::payment_gateway::model::Invoice;

/// `resolve($model, $actor)`: `nav('view', …)` to `invoices.show`, in the request's locale.
pub fn resolve(invoice: &Invoice, locale: &str) -> Vec<QueryRowAction> {
    let mut params = BTreeMap::new();
    params.insert("id".to_owned(), Value::String(invoice.id.clone()));

    vec![QueryRowAction::nav(
        "view",
        localization::get(locale, "ui.datatable.view"),
        "eye",
        "primary",
        "invoices.show",
        params,
        BTreeMap::new(),
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::payment_gateway::enums::DisbursementStatus;

    fn invoice(id: &str) -> Invoice {
        Invoice {
            id: id.to_owned(),
            invoiceable_id: "purchase".to_owned(),
            invoiceable_type: "service_purchase".to_owned(),
            payment_gateway_id: None,
            invoice_number: "INV-20260101-AAAAAA".to_owned(),
            external_transaction_id: None,
            payment_method: "pending".to_owned(),
            payment_channel_code: None,
            payment_channel_route_id: None,
            payment_channel_route_snapshot_id: None,
            subtotal: 0.0,
            payment_channel_fee: 0.0,
            customer_gross_total: 0.0,
            currency: "IDR".to_owned(),
            status: "pending".to_owned(),
            paid_at: None,
            expired_at: None,
            withdrawable_at: None,
            disbursement_status: DisbursementStatus::None,
            disbursement_processing_at: None,
            disbursed_at: None,
            disbursement_reference: None,
            funds_last_reconciled_at: None,
            created_at: None,
            updated_at: None,
        }
    }

    #[test]
    fn every_row_links_to_the_invoice_screen() {
        let actions = resolve(&invoice("inv-1"), "en");
        let presented = actions[0].to_array();

        assert_eq!(presented["key"], serde_json::json!("view"));
        assert_eq!(presented["label"], serde_json::json!("View"));
        assert_eq!(presented["route"], serde_json::json!("invoices.show"));
        assert_eq!(presented["params"], serde_json::json!({ "id": "inv-1" }));
    }

    #[test]
    fn the_label_follows_the_request_locale() {
        let actions = resolve(&invoice("inv-1"), "id");

        assert_eq!(actions[0].to_array()["label"], serde_json::json!("Lihat"));
    }
}
