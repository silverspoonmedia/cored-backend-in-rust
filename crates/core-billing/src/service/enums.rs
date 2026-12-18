//! `App\Domain\Service\Enums`: the six string enums the catalog, the purchase, and the
//! entitlement ledger cast to, plus the two period helpers the math leans on.

use serde_json::Value;

use core_platform::localization;

/// `ServiceStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceStatus {
    Draft,
    Active,
    Archived,
}

impl ServiceStatus {
    pub const VALUES: [&str; 3] = ["draft", "active", "archived"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "draft" => Some(Self::Draft),
            "active" => Some(Self::Active),
            "archived" => Some(Self::Archived),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Archived => "archived",
        }
    }
}

/// `PlanKind`: `main` or `addon`. `null` (a non-plan row) is not a variant, so callers keep
/// `Option<PlanKind>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanKind {
    Main,
    Addon,
}

impl PlanKind {
    pub const VALUES: [&str; 2] = ["main", "addon"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "main" => Some(Self::Main),
            "addon" => Some(Self::Addon),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Addon => "addon",
        }
    }
}

/// `BillingInterval` (`SubscriptionInterval`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BillingInterval {
    Monthly,
    Quarterly,
    Yearly,
    Once,
}

impl BillingInterval {
    pub const VALUES: [&str; 4] = ["monthly", "quarterly", "yearly", "once"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "monthly" => Some(Self::Monthly),
            "quarterly" => Some(Self::Quarterly),
            "yearly" => Some(Self::Yearly),
            "once" => Some(Self::Once),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Monthly => "monthly",
            Self::Quarterly => "quarterly",
            Self::Yearly => "yearly",
            Self::Once => "once",
        }
    }

    /// `isSubscription()`, true for every interval but `once`.
    pub fn is_subscription(self) -> bool {
        self != Self::Once
    }

    /// `isOneTime()`.
    pub fn is_one_time(self) -> bool {
        self == Self::Once
    }

    /// `addPeriod()`: "+1 month" / "+3 months" / "+1 year" / unchanged for `once`.
    pub fn add_period(self, from: core_platform::support::Instant) -> core_platform::support::Instant {
        add_months(from, self.months())
    }

    /// The calendar advance in months; `once` is zero.
    fn months(self) -> i64 {
        match self {
            Self::Monthly | Self::Once => 0,
            Self::Quarterly => 3,
            Self::Yearly => 12,
        }
    }
}

/// `EntitlementStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntitlementStatus {
    Active,
    Grace,
    Expired,
    Cancelled,
}

impl EntitlementStatus {
    pub const VALUES: [&str; 4] = ["active", "grace", "expired", "cancelled"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "grace" => Some(Self::Grace),
            "expired" => Some(Self::Expired),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Grace => "grace",
            Self::Expired => "expired",
            Self::Cancelled => "cancelled",
        }
    }
}

/// `PurchaseStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurchaseStatus {
    Pending,
    Paid,
    Cancelled,
    Failed,
}

impl PurchaseStatus {
    pub const VALUES: [&str; 4] = ["pending", "paid", "cancelled", "failed"];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "paid" => Some(Self::Paid),
            "cancelled" => Some(Self::Cancelled),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Paid => "paid",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }
}

/// `PurchaseChangeType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurchaseChangeType {
    New,
    Renew,
    Upgrade,
    Downgrade,
    AddonUnit,
    AddonRenewal,
}

impl PurchaseChangeType {
    pub const VALUES: [&str; 6] = [
        "new",
        "renew",
        "upgrade",
        "downgrade",
        "addon_unit",
        "addon_renewal",
    ];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "new" => Some(Self::New),
            "renew" => Some(Self::Renew),
            "upgrade" => Some(Self::Upgrade),
            "downgrade" => Some(Self::Downgrade),
            "addon_unit" => Some(Self::AddonUnit),
            "addon_renewal" => Some(Self::AddonRenewal),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Renew => "renew",
            Self::Upgrade => "upgrade",
            Self::Downgrade => "downgrade",
            Self::AddonUnit => "addon_unit",
            Self::AddonRenewal => "addon_renewal",
        }
    }

    /// `isMainSwitch()`: only an upgrade or downgrade replaces the current main.
    pub fn is_main_switch(self) -> bool {
        matches!(self, Self::Upgrade | Self::Downgrade)
    }
}

/// A JSON list of the enum's values, for `options()`.
pub fn values(values: &[&str]) -> Value {
    Value::Array(values.iter().map(|value| Value::String((*value).to_owned())).collect())
}

/// `Carbon::addMonths($n)`: calendar months, clamped to the last day of the target month the
/// way Carbon is (Jan 31 → Feb 28/29). A negative or zero count returns the instant unchanged.
pub fn add_months(from: core_platform::support::Instant, months: i64) -> core_platform::support::Instant {
    if months == 0 {
        return from;
    }

    let seconds = core_platform::support::unix_seconds(from);
    let days = seconds.div_euclid(86_400);
    let of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);

    let total = (year * 12 + i64::from(month) - 1) + months;
    let new_year = total.div_euclid(12);
    let new_month = u32::try_from(total.rem_euclid(12) + 1).unwrap_or(1);
    let new_day = day.min(days_in_month(new_year, new_month));

    let target_days = days_from_civil(new_year, new_month, new_day);

    laravel::time::Timestamp::UNIX_EPOCH
        + std::time::Duration::from_secs(target_days.unsigned_abs() * 86_400 + of_day as u64)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

/// Day count since the Unix epoch for a civil date (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (i64::from(month) + if month > 2 { -3 } else { 9 }) + 2) / 5
        + i64::from(day)
        - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;

    era * 146_097 + day_of_era - 719_468
}

/// The inverse of [`days_from_civil`].
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted + 2) / 5 + 1) as u32;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 } as u32;
    let year = if month <= 2 { year + 1 } else { year };

    (year, month, day)
}

/// `__('ui.…')`, kept because the traits below share it.
#[allow(dead_code)]
pub(crate) fn ui(locale: &str, key: &str) -> String {
    localization::get(locale, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_round_trips() {
        assert_eq!(ServiceStatus::parse("active"), Some(ServiceStatus::Active));
        assert_eq!(BillingInterval::parse("once").map(BillingInterval::is_one_time), Some(true));
        assert_eq!(PurchaseChangeType::parse("upgrade").map(PurchaseChangeType::is_main_switch), Some(true));
        assert_eq!(PurchaseChangeType::parse("new").map(PurchaseChangeType::is_main_switch), Some(false));
        assert_eq!(PlanKind::parse("addon"), Some(PlanKind::Addon));
    }

    #[test]
    fn months_clamp_to_the_last_day() {
        let jan: core_platform::support::Instant =
            "2026-01-31T00:00:00Z".parse().expect("instant");
        let feb = add_months(jan, 1);

        assert_eq!(
            core_platform::support::presentation::date::iso(Some(feb)).as_deref(),
            Some("2026-02-28T00:00:00+00:00")
        );
    }

    #[test]
    fn quarter_and_year_advance() {
        let start: core_platform::support::Instant =
            "2026-05-05T09:00:00Z".parse().expect("instant");

        assert_eq!(
            core_platform::support::presentation::date::iso(Some(BillingInterval::Quarterly.add_period(start)))
                .as_deref(),
            Some("2026-08-05T09:00:00+00:00")
        );
        assert_eq!(
            core_platform::support::presentation::date::iso(Some(BillingInterval::Yearly.add_period(start)))
                .as_deref(),
            Some("2027-05-05T09:00:00+00:00")
        );
    }
}


