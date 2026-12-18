//! `InvoiceChannelFeeService`'s quoting half: what a channel would cost a buyer, and the
//! three fee-basis keys the invoice resource reads back off a snapshot.
//!
//! The charging half (`applyBeforeCharge`, `resetForFreshCheckout`, `moneyBreakdown`) lands with
//! the checkout flow; the arithmetic below is shared by both, so it lives here.

use serde_json::Value;

use crate::payment_gateway::model::{PaymentChannelRoute, PaymentChannelRouteSnapshot};
use crate::payment_gateway::routing::{PaymentChannelFeeCalculator, RouteFee};

/// `estimate($route, $subtotal, $currency)`.
pub fn estimate(route: &PaymentChannelRoute, subtotal: f64, currency: &str) -> f64 {
    PaymentChannelFeeCalculator::estimate(
        RouteFee {
            fee_flat: route.fee_flat,
            fee_percent: route.fee_percent,
        },
        subtotal,
        currency,
    )
}

/// `estimateFromSnapshot($snapshot, $subtotal, $currency)`.
pub fn estimate_from_snapshot(snapshot: &PaymentChannelRouteSnapshot, subtotal: f64, currency: &str) -> f64 {
    PaymentChannelFeeCalculator::estimate(
        RouteFee {
            fee_flat: snapshot.fee_flat,
            fee_percent: snapshot.fee_percent,
        },
        subtotal,
        currency,
    )
}

/// `feeBasisFromRoute()`: `fee_type`, `fee_label`, `fee_percent`, and the percent sentence a
/// percent route explains itself with.
pub fn fee_basis_from_route(route: Option<&PaymentChannelRoute>, locale: &str) -> Vec<(String, Value)> {
    let Some(route) = route else {
        return empty_basis();
    };

    match (route.fee_flat, route.fee_percent) {
        (Some(_), _) => vec![
            ("fee_type".to_owned(), Value::String("flat".to_owned())),
            ("fee_label".to_owned(), Value::String(route_label(route))),
            ("fee_percent".to_owned(), Value::Null),
            ("fee_basis".to_owned(), Value::Null),
        ],
        (None, Some(percent)) => percent_basis(route_label(route), percent, locale),
        (None, None) => empty_basis(),
    }
}

/// `feeBasisFromSnapshot()`.
pub fn fee_basis_from_snapshot(snapshot: Option<&PaymentChannelRouteSnapshot>, locale: &str) -> Vec<(String, Value)> {
    let Some(snapshot) = snapshot else {
        return empty_basis();
    };

    match (snapshot.fee_flat, snapshot.fee_percent) {
        (Some(_), _) => vec![
            ("fee_type".to_owned(), Value::String("flat".to_owned())),
            ("fee_label".to_owned(), Value::String(snapshot_label(snapshot))),
            ("fee_percent".to_owned(), Value::Null),
            ("fee_basis".to_owned(), Value::Null),
        ],
        (None, Some(percent)) => percent_basis(snapshot_label(snapshot), percent, locale),
        (None, None) => empty_basis(),
    }
}

/// `formatFeeLabelFromSnapshot()`.
pub fn snapshot_label(snapshot: &PaymentChannelRouteSnapshot) -> String {
    PaymentChannelFeeCalculator::format_fee_label(RouteFee {
        fee_flat: snapshot.fee_flat,
        fee_percent: snapshot.fee_percent,
    })
}

/// `formatFeeLabel($route)`.
pub fn route_label(route: &PaymentChannelRoute) -> String {
    PaymentChannelFeeCalculator::format_fee_label(RouteFee {
        fee_flat: route.fee_flat,
        fee_percent: route.fee_percent,
    })
}

fn percent_basis(label: String, percent: f64, locale: &str) -> Vec<(String, Value)> {
    let basis = core_platform::localization::get_with(
        locale,
        "web/payments.checkout.fee_percent_basis",
        &[(":percent", label.clone())],
    );

    vec![
        ("fee_type".to_owned(), Value::String("percent".to_owned())),
        ("fee_label".to_owned(), Value::String(label)),
        ("fee_percent".to_owned(), crate::payment_gateway::channels::resources::number(percent)),
        ("fee_basis".to_owned(), Value::String(basis)),
    ]
}

/// The shape PHP's `array_merge` produces for an unset basis: all four keys present, all null.
fn empty_basis() -> Vec<(String, Value)> {
    vec![
        ("fee_type".to_owned(), Value::Null),
        ("fee_label".to_owned(), Value::Null),
        ("fee_percent".to_owned(), Value::Null),
        ("fee_basis".to_owned(), Value::Null),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(fee_flat: Option<i64>, fee_percent: Option<f64>) -> PaymentChannelRoute {
        PaymentChannelRoute {
            id: "r".to_owned(),
            payment_channel_id: "c".to_owned(),
            payment_gateway_id: "g".to_owned(),
            provider_payment_type: "va".to_owned(),
            provider_payment_channel: Some("bca".to_owned()),
            priority: 10,
            route_role: crate::payment_gateway::enums::PaymentRouteRole::Primary,
            settlement_days: 2,
            fee_flat,
            fee_percent,
            fee_vat_inclusive: false,
            policy_tag: None,
            is_policy_managed: true,
            is_active: true,
            created_at: None,
            updated_at: None,
        }
    }

    #[test]
    fn a_flat_route_quotes_its_rupiah_and_has_no_basis_sentence() {
        let route = route(Some(3500), None);
        assert_eq!(estimate(&route, 100_000.0, "IDR"), 3500.0);

        let basis = fee_basis_from_route(Some(&route), "en");
        assert_eq!(basis[0].1, serde_json::json!("flat"));
        assert_eq!(basis[1].1, serde_json::json!("Rp 3.500"));
        assert_eq!(basis[2], ("fee_percent".to_owned(), serde_json::Value::Null));
        assert_eq!(basis[3], ("fee_basis".to_owned(), serde_json::Value::Null));
    }

    #[test]
    fn a_percent_route_rounds_to_the_unit_in_rupiah_and_explains_itself() {
        let route = route(None, Some(0.7));
        assert_eq!(estimate(&route, 100_000.0, "IDR"), 700.0);

        let basis = fee_basis_from_route(Some(&route), "en");
        assert_eq!(basis[1].1, serde_json::json!("0.7%"));
        assert_eq!(basis[2].1, serde_json::json!(0.7));
        assert_eq!(basis[3].1, serde_json::json!("0.7% of service price"));
    }

    #[test]
    fn a_route_without_a_fee_keeps_four_null_keys() {
        let basis = fee_basis_from_route(Some(&route(None, None)), "en");
        assert_eq!(basis.len(), 4);
        assert!(basis.iter().all(|(_, value)| value.is_null()));
    }
}
