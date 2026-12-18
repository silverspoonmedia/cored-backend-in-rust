//! `Support\PlanChangeQuote` and `Services\MainPlanChangeCalculator`: classify a main
//! renew/upgrade/downgrade and compute the unused-gap credit.
//!
//! Credit base = last paid **list** price of the current plan period (not the net charge).
//! Period length comes from [`BillingClock`]: a fixed-day target bills exactly the period the
//! credit math uses.

use core_platform::support::{instant, unix_seconds};

use crate::service::enums::PurchaseChangeType;
use crate::service::fulfillment::BillingClock;
use crate::service::ledger::{self, EntitlementWithService};
use crate::service::model::Service;

/// `PlanChangeQuote`: immutable checkout quote for a main/addon change.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanChangeQuote {
    pub change_type: PurchaseChangeType,
    pub list_amount: f64,
    pub credit_amount: f64,
    pub charge_amount: f64,
    pub surplus_days: i64,
    pub previous_entitlement_id: Option<String>,
    pub period_days: i64,
}

impl PlanChangeQuote {
    /// `isZeroCharge()`.
    pub fn is_zero_charge(&self) -> bool {
        self.charge_amount <= 0.0
    }

    /// `fullPrice()`: no previous period to credit, so the list price is the charge.
    pub fn full_price(change_type: PurchaseChangeType, list_amount: f64, previous: Option<&EntitlementWithService>) -> Self {
        Self {
            change_type,
            list_amount,
            credit_amount: 0.0,
            charge_amount: list_amount,
            surplus_days: 0,
            previous_entitlement_id: previous.map(|row| row.entitlement.id.clone()),
            period_days: BillingClock::PERIOD_DAYS,
        }
    }

    /// `toArray()`: the quote block the checkout response carries.
    pub fn to_array(&self) -> serde_json::Value {
        serde_json::json!({
            "change_type": self.change_type.as_str(),
            "list_amount": round_to(self.list_amount, 2),
            "credit_amount": round_to(self.credit_amount, 2),
            "charge_amount": round_to(self.charge_amount, 2),
            "surplus_days": self.surplus_days,
            "previous_entitlement_id": self.previous_entitlement_id,
            "period_days": self.period_days,
        })
    }
}

/// `quote()`: an addon is a unit, a non-paid main is new, and a paid main compares against the
/// current one for the same target.
pub async fn quote(target: &Service, user_id: &str, list_amount: f64) -> laravel::Result<PlanChangeQuote> {
    if target.is_addon_plan() {
        return Ok(PlanChangeQuote::full_price(PurchaseChangeType::AddonUnit, list_amount, None));
    }

    if !target.is_paid_main_plan() {
        return Ok(PlanChangeQuote::full_price(PurchaseChangeType::New, list_amount, None));
    }

    let retired = crate::service::fulfillment::registry().free_codes();
    let current = ledger::current_paid_main(user_id, target.fulfillment_target.as_deref(), &retired).await?;

    let Some(current) = current else {
        return Ok(PlanChangeQuote::full_price(PurchaseChangeType::New, list_amount, None));
    };

    if current.entitlement.service_id == target.id {
        return Ok(PlanChangeQuote::full_price(PurchaseChangeType::Renew, list_amount, Some(&current)));
    }

    let change_type = if target.storage_bytes > current.storage_bytes {
        PurchaseChangeType::Upgrade
    } else {
        PurchaseChangeType::Downgrade
    };

    let period_days = BillingClock::credit_days(target.fulfillment_target.as_deref()).await;

    let unused_credit = unused_credit(&current, period_days).await?;
    let net = round_to(list_amount - unused_credit, 2);
    let charge = net.max(0.0);
    let surplus = (unused_credit - list_amount).max(0.0);
    let mut surplus_days = 0;

    if list_amount > 0.0 && surplus > 0.0 {
        surplus_days = ((surplus / list_amount) * period_days as f64).floor() as i64;
    }

    Ok(PlanChangeQuote {
        change_type,
        list_amount,
        credit_amount: round_to(unused_credit, 2),
        charge_amount: charge,
        surplus_days,
        previous_entitlement_id: Some(current.entitlement.id.clone()),
        period_days,
    })
}

/// `unusedCredit()`: the remaining fraction of the period times the last paid list value.
async fn unused_credit(current: &EntitlementWithService, period_days: i64) -> laravel::Result<f64> {
    let Some(ends_at) = current.entitlement.ends_at else {
        return Ok(0.0);
    };

    if period_days <= 0 {
        return Ok(0.0);
    }

    let now = instant();
    let remaining = unix_seconds(ends_at) - unix_seconds(now);

    if remaining <= 0 {
        return Ok(0.0);
    }

    let remaining_days = (remaining as f64) / 86_400.0;
    let period_value = last_paid_period_value(current).await?;

    if period_value <= 0.0 {
        return Ok(0.0);
    }

    Ok((remaining_days / period_days as f64) * period_value)
}

/// `lastPaidPeriodValue()`: the source purchase's list, then the latest paid list, then the
/// current main's USD catalog price.
async fn last_paid_period_value(current: &EntitlementWithService) -> laravel::Result<f64> {
    if let Some(source_id) = current.entitlement.source_purchase_id.as_deref() {
        if let Some(value) = ledger::paid_value_by_id(source_id).await? {
            let resolved = purchase_value(&value);
            if resolved > 0.0 {
                return Ok(resolved);
            }
        }
    }

    if let Some(value) =
        ledger::latest_paid_value(&current.entitlement.user_id, &current.entitlement.service_id).await?
    {
        let resolved = purchase_value(&value);
        if resolved > 0.0 {
            return Ok(resolved);
        }
    }

    Ok(crate::service::model::price_for(&current.entitlement.service_id, "USD")
        .await?
        .map(|price| price.amount)
        .unwrap_or(0.0))
}

/// `periodValueFromRow()`: the list when it is positive, else the net display amount on a
/// legacy row.
fn purchase_value(value: &ledger::PurchaseValue) -> f64 {
    if let Some(list_amount) = value.list_amount {
        if list_amount > 0.0 {
            return list_amount;
        }
    }

    if value.display_amount > 0.0 {
        return value.display_amount;
    }

    0.0
}

/// PHP's `round($value, $places)`: half away from zero.
pub fn round_to(value: f64, places: u32) -> f64 {
    let factor = 10f64.powi(places as i32);

    (value * factor).round() / factor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_charge_quote_is_free() {
        let quote = PlanChangeQuote::full_price(PurchaseChangeType::New, 0.0, None);

        assert!(quote.is_zero_charge());
        assert_eq!(quote.to_array()["list_amount"], serde_json::json!(0.0));
    }

    #[test]
    fn rounding_is_half_away_from_zero() {
        assert_eq!(round_to(1234.5, 2), 1234.5);
        assert_eq!(round_to(0.125, 2), 0.13);
        assert_eq!(round_to(-0.125, 2), -0.13);
    }
}
