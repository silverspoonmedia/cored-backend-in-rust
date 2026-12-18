//! `Http\Resources\{InvoiceResource,PaymentIncomeInvoiceResource,PaymentChannelRouteSnapshotResource}`.
//!
//! The invoice keeps PHP's frozen money split: `subtotal` is the merchant's sale,
//! `payment_channel_fee` the buyer's surcharge, and `customer_gross_total` the cash the
//! gateway collects. Each raw value stays under its own key as the `decimal:2` string PHP
//! casts it to, and the display companion sits beside it — `MoneyPresenter::formatted()`, in
//! the request's locale — exactly as `FormatsPresentation::moneyFields()` writes it.
//!
//! The fee basis is the second half: a flat route labels `Rp 4.000` with no basis sentence,
//! a percent route labels `0.7%` and explains itself as `0.7% of service price`.

use serde_json::{Map, Value};

use core_platform::localization;
use core_platform::support::presentation::{date, money};

use crate::payment_gateway::model::{Invoice, PaymentChannelRouteSnapshot, PaymentGateway};
use crate::payment_gateway::routing::{PaymentChannelFeeCalculator, RouteFee};

/// The relations `InvoiceResource` reads when the caller loaded them.
pub struct InvoiceRelations<'a> {
    /// `loadMissing('paymentGateway')`.
    pub gateway: Option<&'a PaymentGateway>,
    /// `whenLoaded('paymentGateway', ...)`: true when the relation was explicitly loaded.
    pub payment_gateway_loaded: bool,
    /// `loadMissing('paymentChannelRouteSnapshot.paymentGateway')`.
    pub route_snapshot: Option<&'a PaymentChannelRouteSnapshot>,
    pub snapshot_gateway: Option<&'a PaymentGateway>,
    /// `resolveInvoiceableStatus()`.
    pub invoiceable_status: Option<String>,
    /// `InvoiceCheckoutInstructionResolver::resolve($invoice, $request)`.
    pub checkout_session: Option<Value>,
}

/// `InvoiceResource::toArray()`.
///
/// `$staff` is `viewerIsInvoiceStaff()` (`view invoice`): the identifiers a reader should not
/// need — the morph type, the gateway and route ids, the payout columns — are omitted for a
/// buyer, so the key is absent rather than null.
pub fn invoice(invoice: &Invoice, relations: &InvoiceRelations<'_>, locale: &str, staff: bool) -> Value {
    let currency = invoice.currency.as_str();
    let mut object = Map::new();

    object.insert("id".to_owned(), Value::String(invoice.id.clone()));
    object.insert("invoiceable_id".to_owned(), Value::String(invoice.invoiceable_id.clone()));
    if staff {
        object.insert(
            "invoiceable_type".to_owned(),
            Value::String(invoice.invoiceable_type.clone()),
        );
    }
    object.insert(
        "invoiceable_status".to_owned(),
        option(relations.invoiceable_status.clone()),
    );
    if staff {
        object.insert(
            "payment_gateway_id".to_owned(),
            option(invoice.payment_gateway_id.clone()),
        );
    }
    if relations.payment_gateway_loaded {
        object.insert(
            "payment_gateway".to_owned(),
            relations
                .gateway
                .map(|gateway| gateway_pair(gateway, true))
                .unwrap_or(Value::Null),
        );
    }
    object.insert("invoice_number".to_owned(), Value::String(invoice.invoice_number.clone()));
    if staff {
        object.insert(
            "external_transaction_id".to_owned(),
            option(invoice.external_transaction_id.clone()),
        );
    }
    object.insert("payment_method".to_owned(), Value::String(invoice.payment_method.clone()));
    object.insert(
        "payment_channel_code".to_owned(),
        option(invoice.payment_channel_code.clone()),
    );
    if staff {
        object.insert(
            "payment_channel_route_id".to_owned(),
            option(invoice.payment_channel_route_id.clone()),
        );
        object.insert(
            "payment_channel_route_snapshot_id".to_owned(),
            option(invoice.payment_channel_route_snapshot_id.clone()),
        );
        object.insert(
            "payment_channel_route".to_owned(),
            match relations.route_snapshot {
                Some(snapshot) => snapshot_resource(snapshot, relations.snapshot_gateway, locale),
                None => Value::Null,
            },
        );
    }

    insert_money(&mut object, "subtotal", invoice.subtotal, currency, locale);
    insert_money(&mut object, "payment_channel_fee", invoice.payment_channel_fee, currency, locale);
    for (key, value) in fee_basis_fields(relations.route_snapshot, locale) {
        object.insert(key, value);
    }
    insert_money(
        &mut object,
        "customer_gross_total",
        invoice.customer_gross_total,
        currency,
        locale,
    );

    object.insert("currency".to_owned(), Value::String(invoice.currency.clone()));
    object.insert("status".to_owned(), Value::String(invoice.status.clone()));
    insert_dates(&mut object, "paid_at", invoice.paid_at, locale);
    insert_dates(&mut object, "expired_at", invoice.expired_at, locale);
    if staff {
        insert_dates(&mut object, "withdrawable_at", invoice.withdrawable_at, locale);
        object.insert(
            "disbursement_status".to_owned(),
            Value::String(invoice.disbursement_status.as_str().to_owned()),
        );
        insert_dates(&mut object, "disbursed_at", invoice.disbursed_at, locale);
    }
    insert_dates(&mut object, "created_at", invoice.created_at, locale);
    insert_dates(&mut object, "updated_at", invoice.updated_at, locale);
    object.insert(
        "checkout_session".to_owned(),
        relations.checkout_session.clone().unwrap_or(Value::Null),
    );

    Value::Object(object)
}

/// The relations `PaymentIncomeInvoiceResource` reads.
pub struct IncomeInvoiceRelations<'a> {
    pub gateway: Option<&'a PaymentGateway>,
    pub route_snapshot: Option<&'a PaymentChannelRouteSnapshot>,
}

/// `PaymentIncomeInvoiceResource::toArray()`: the finance table's row, plus the link back to
/// the SPA screen that owns the invoice.
pub fn payment_income_invoice(
    invoice: &Invoice,
    relations: &IncomeInvoiceRelations<'_>,
    locale: &str,
    show_url: &str,
) -> Value {
    let currency = invoice.currency.as_str();
    let mut object = Map::new();

    object.insert("id".to_owned(), Value::String(invoice.id.clone()));
    object.insert("invoice_number".to_owned(), Value::String(invoice.invoice_number.clone()));
    object.insert("status".to_owned(), Value::String(invoice.status.clone()));
    object.insert(
        "payment_channel_code".to_owned(),
        option(invoice.payment_channel_code.clone()),
    );
    if let Some(gateway) = relations.gateway {
        object.insert("payment_gateway".to_owned(), gateway_pair(gateway, false));
    }
    object.insert(
        "invoiceable_type".to_owned(),
        Value::String(invoice.invoiceable_type.clone()),
    );

    insert_money(&mut object, "subtotal", invoice.subtotal, currency, locale);
    insert_money(&mut object, "payment_channel_fee", invoice.payment_channel_fee, currency, locale);
    for (key, value) in fee_basis_fields(relations.route_snapshot, locale) {
        object.insert(key, value);
    }
    insert_money(
        &mut object,
        "customer_gross_total",
        invoice.customer_gross_total,
        currency,
        locale,
    );

    insert_dates(&mut object, "paid_at", invoice.paid_at, locale);
    insert_dates(&mut object, "withdrawable_at", invoice.withdrawable_at, locale);
    object.insert(
        "disbursement_status".to_owned(),
        Value::String(invoice.disbursement_status.as_str().to_owned()),
    );
    object.insert("show_url".to_owned(), Value::String(show_url.to_owned()));

    Value::Object(object)
}

/// `PaymentChannelRouteSnapshotResource::toArray()`: the fee picture the invoice pinned.
pub fn snapshot_resource(
    snapshot: &PaymentChannelRouteSnapshot,
    gateway: Option<&PaymentGateway>,
    locale: &str,
) -> Value {
    let mut object = Map::new();

    object.insert("id".to_owned(), Value::String(snapshot.id.clone()));
    object.insert(
        "payment_channel_code".to_owned(),
        Value::String(snapshot.payment_channel_code.clone()),
    );
    object.insert(
        "gateway".to_owned(),
        match gateway {
            Some(gateway) => gateway_pair(gateway, true),
            None => Value::Null,
        },
    );
    object.insert(
        "provider_payment_type".to_owned(),
        Value::String(snapshot.provider_payment_type.clone()),
    );
    object.insert(
        "provider_payment_channel".to_owned(),
        option(snapshot.provider_payment_channel.clone()),
    );
    object.insert(
        "route_role".to_owned(),
        Value::String(snapshot.route_role.as_str().to_owned()),
    );
    object.insert("settlement_days".to_owned(), Value::from(snapshot.settlement_days));
    object.insert(
        "settlement_label".to_owned(),
        match snapshot.settlement_days {
            days => Value::String(format!("H+{days}")),
        },
    );
    object.insert("fee_flat".to_owned(), option(snapshot.fee_flat));
    object.insert("fee_percent".to_owned(), option(snapshot.fee_percent));
    object.insert(
        "fee_label".to_owned(),
        Value::String(fee_label(snapshot)),
    );
    object.insert("fee_vat_inclusive".to_owned(), Value::Bool(snapshot.fee_vat_inclusive));
    object.insert("policy_tag".to_owned(), option(snapshot.policy_tag.clone()));

    let (iso, formatted, human) = date::pack(snapshot.captured_at, locale);
    object.insert("captured_at".to_owned(), option(iso));
    object.insert("captured_at_formatted".to_owned(), option(formatted));
    object.insert("captured_at_human".to_owned(), option(human));

    Value::Object(object)
}

/// `InvoiceChannelFeeService::feeBasisFields()`: the three keys the invoice list sorts by.
pub fn fee_basis_fields(snapshot: Option<&PaymentChannelRouteSnapshot>, locale: &str) -> Vec<(String, Value)> {
    let (fee_type, label, basis) = match snapshot {
        None => (None, None, None),
        Some(snapshot) => match (snapshot.fee_flat, snapshot.fee_percent) {
            (Some(_), _) => (Some("flat"), Some(fee_label(snapshot)), None),
            (None, Some(_)) => {
                let label = fee_label(snapshot);
                let basis = localization::get_with(
                    locale,
                    "web/payments.checkout.fee_percent_basis",
                    &[(":percent", label.clone())],
                );

                (Some("percent"), Some(label), Some(basis))
            }
            (None, None) => (None, None, None),
        },
    };

    vec![
        ("payment_channel_fee_type".to_owned(), option(fee_type)),
        ("payment_channel_fee_label".to_owned(), option(label)),
        ("payment_channel_fee_basis".to_owned(), option(basis)),
    ]
}

/// `PaymentChannelFeeCalculator::formatFeeLabelFromSnapshot()`.
pub fn fee_label(snapshot: &PaymentChannelRouteSnapshot) -> String {
    PaymentChannelFeeCalculator::format_fee_label(RouteFee {
        fee_flat: snapshot.fee_flat,
        fee_percent: snapshot.fee_percent,
    })
}

/// `FormatsPresentation::moneyFields()`: the cast string stays raw, the companion is display.
fn insert_money(object: &mut Map<String, Value>, key: &str, amount: f64, currency: &str, locale: &str) {
    object.insert(key.to_owned(), Value::String(format!("{amount:.2}")));

    let raw = Value::from(amount);
    object.insert(
        format!("{key}_formatted"),
        option(money::formatted(Some(&raw), Some(currency), locale)),
    );
}

/// `FormatsPresentation::dateFields()`: ISO raw, absolute and relative companions.
fn insert_dates(object: &mut Map<String, Value>, key: &str, value: Option<core_platform::support::Instant>, locale: &str) {
    let (iso, formatted, human) = date::pack(value, locale);
    object.insert(key.to_owned(), option(iso));
    object.insert(format!("{key}_formatted"), option(formatted));
    object.insert(format!("{key}_human"), option(human));
}

/// The gateway block; the invoice keeps its `id`, the income row does not.
fn gateway_pair(gateway: &PaymentGateway, with_id: bool) -> Value {
    let mut object = Map::new();
    if with_id {
        object.insert("id".to_owned(), Value::String(gateway.id.clone()));
    }
    object.insert("name".to_owned(), Value::String(gateway.name.clone()));
    object.insert("display_name".to_owned(), Value::String(gateway.display_name.clone()));

    Value::Object(object)
}

fn option<T: Into<Value>>(value: Option<T>) -> Value {
    value.map_or(Value::Null, Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::payment_gateway::enums::{DisbursementStatus, PaymentRouteRole};

    fn snapshot(fee_flat: Option<i64>, fee_percent: Option<f64>) -> PaymentChannelRouteSnapshot {
        PaymentChannelRouteSnapshot {
            id: "snap".to_owned(),
            payment_channel_code: "va_bca".to_owned(),
            payment_gateway_id: "gw".to_owned(),
            provider_payment_type: "bank_transfer".to_owned(),
            provider_payment_channel: Some("bca".to_owned()),
            route_role: PaymentRouteRole::Primary,
            settlement_days: 2,
            fee_flat,
            fee_percent,
            fee_vat_inclusive: false,
            policy_tag: None,
            captured_at: None,
            created_at: None,
            updated_at: None,
        }
    }

    fn sample() -> Invoice {
        Invoice {
            id: "inv".to_owned(),
            invoiceable_id: "purchase".to_owned(),
            invoiceable_type: "service_purchase".to_owned(),
            payment_gateway_id: Some("gw".to_owned()),
            invoice_number: "INV-20260101-AAAAAA".to_owned(),
            external_transaction_id: None,
            payment_method: "pending".to_owned(),
            payment_channel_code: Some("va_bca".to_owned()),
            payment_channel_route_id: None,
            payment_channel_route_snapshot_id: Some("snap".to_owned()),
            subtotal: 149_000.0,
            payment_channel_fee: 4_000.0,
            customer_gross_total: 153_000.0,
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
    fn a_buyer_sees_the_money_but_not_the_route_identifiers() {
        let model = sample();
        let relations = InvoiceRelations {
            gateway: None,
            payment_gateway_loaded: false,
            route_snapshot: None,
            snapshot_gateway: None,
            invoiceable_status: Some("pending".to_owned()),
            checkout_session: None,
        };

        let presented = invoice(&model, &relations, "en", false);
        let object = presented.as_object().expect("object");

        assert_eq!(object["subtotal"], serde_json::json!("149000.00"));
        assert_eq!(object["subtotal_formatted"], serde_json::json!("IDR 149,000.00"));
        assert_eq!(object["invoiceable_status"], serde_json::json!("pending"));
        assert!(!object.contains_key("invoiceable_type"));
        assert!(!object.contains_key("payment_channel_route"));
        assert!(!object.contains_key("disbursement_status"));
        assert_eq!(object["checkout_session"], serde_json::Value::Null);
    }

    #[test]
    fn staff_see_the_route_snapshot_and_the_payout_columns() {
        let model = sample();
        let snapshot = snapshot(Some(4_000), None);
        let relations = InvoiceRelations {
            gateway: None,
            payment_gateway_loaded: true,
            route_snapshot: Some(&snapshot),
            snapshot_gateway: None,
            invoiceable_status: None,
            checkout_session: None,
        };

        let presented = invoice(&model, &relations, "id", true);
        let object = presented.as_object().expect("object");

        assert_eq!(object["invoiceable_type"], serde_json::json!("service_purchase"));
        assert_eq!(object["payment_channel_fee_type"], serde_json::json!("flat"));
        assert_eq!(object["payment_channel_fee_label"], serde_json::json!("Rp 4.000"));
        assert_eq!(object["payment_channel_fee_basis"], serde_json::Value::Null);
        assert_eq!(object["disbursement_status"], serde_json::json!("none"));

        let route = &object["payment_channel_route"];
        assert_eq!(route["settlement_label"], serde_json::json!("H+2"));
        assert_eq!(route["fee_label"], serde_json::json!("Rp 4.000"));
        assert_eq!(route["captured_at"], serde_json::Value::Null);
    }

    #[test]
    fn a_percent_route_explains_its_basis_in_the_request_locale() {
        let snapshot = snapshot(None, Some(0.7));

        let english = fee_basis_fields(Some(&snapshot), "en");
        assert_eq!(english[0].1, serde_json::json!("percent"));
        assert_eq!(english[1].1, serde_json::json!("0.7%"));
        assert_eq!(english[2].1, serde_json::json!("0.7% of service price"));

        let indonesian = fee_basis_fields(Some(&snapshot), "id");
        assert_eq!(indonesian[2].1, serde_json::json!("0.7% dari harga layanan"));
    }

    #[test]
    fn an_invoice_without_a_snapshot_has_three_null_fee_keys() {
        let fields = fee_basis_fields(None, "en");

        assert!(fields.iter().all(|(_, value)| value.is_null()));
        assert_eq!(fee_label(&snapshot(None, None)), "—");
    }
}
