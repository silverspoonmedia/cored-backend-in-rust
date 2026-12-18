//! `App\Support\Presentation\DatePresenter`: ISO-8601 raw, plus two companions.
//!
//! PHP answers `toIso8601String()` — seconds precision, with the offset, which on this install
//! is `+00:00` because `config('app.timezone')` is UTC — `d M Y H:i` in the request's locale,
//! and `diffForHumans()` in the same locale. The port keeps the ISO string byte-identical,
//! spells the absolute form with Carbon's `id` month abbreviations, and copies Carbon's
//! cascading relative phrase (`1 week`, `1 month`, `1 year`) rather than the framework
//! helper's English-only one.

use laravel::time::{Dates, Span, Timestamp, Unit, ZonedDateTime, tz};

const MONTHS_EN: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

const MONTHS_ID: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agt", "Sep", "Okt", "Nov", "Des",
];

/// `DatePresenter::iso()`.
pub fn iso(value: Option<Timestamp>) -> Option<String> {
    value.map(|value| format!("{}+00:00", value.format("%Y-%m-%dT%H:%M:%S")))
}

/// `DatePresenter::formatted()`: `05 Jan 2026 09:05`.
pub fn formatted(value: Option<Timestamp>, locale: &str) -> Option<String> {
    let value = value?;
    let months = match locale {
        "id" => &MONTHS_ID,
        _ => &MONTHS_EN,
    };
    let stamp = value.format("%Y-%m-%d %H:%M").to_string();
    let month = months[(stamp[5..7].parse::<usize>().ok()? - 1).min(11)];

    Some(format!("{} {month} {} {}", &stamp[8..10], &stamp[0..4], &stamp[11..16]))
}

/// `DatePresenter::human()`: `diffForHumans()`, cascading years to seconds.
pub fn human(value: Option<Timestamp>, locale: &str) -> Option<String> {
    value.map(|value| relative(value, locale))
}

/// `DatePresenter::pack()`: `[iso, formatted, human]`, or three nulls for a missing instant.
pub fn pack(value: Option<Timestamp>, locale: &str) -> (Option<String>, Option<String>, Option<String>) {
    match value {
        None => (None, None, None),
        Some(value) => (
            iso(Some(value)),
            formatted(Some(value), locale),
            human(Some(value), locale),
        ),
    }
}

/// `diffForHumans()`: the absolute calendar difference, then the largest unit present.
///
/// Carbon cascades differently from the framework helper: whole days become weeks from seven
/// days, and months and years come from calendar arithmetic (`61 days` is `2 months`, `364 days`
/// is `11 months`), which is exactly `DateTime::diff` read as years, months, days, then hours.
fn relative(value: Timestamp, locale: &str) -> String {
    let now = to_zoned(laravel::now().timestamp());
    let then = to_zoned(value);
    let (earlier, later, future) = if then <= now {
        (then, now, false)
    } else {
        (now, then, true)
    };

    let Ok(span) = earlier.until((Unit::Year, &later)) else {
        return String::new();
    };

    let count_unit = cascade(&span);
    phrase(count_unit, locale, future)
}

fn to_zoned(value: Timestamp) -> ZonedDateTime {
    value.to_zoned_datetime(tz::TimeZone::UTC)
}

/// `CarbonInterval::cascade()` for the units this presentation reaches: years, months, weeks,
/// days, hours, minutes, seconds.
fn cascade(span: &Span) -> (i64, Unit) {
    let years = i64::from(span.get_years());
    if years > 0 {
        return (years, Unit::Year);
    }

    let months = i64::from(span.get_months());
    if months > 0 {
        return (months, Unit::Month);
    }

    let days = i64::from(span.get_days());
    if days >= 7 {
        return (days / 7, Unit::Week);
    }
    if days > 0 {
        return (days, Unit::Day);
    }

    let hours = i64::from(span.get_hours());
    if hours > 0 {
        return (hours, Unit::Hour);
    }

    let minutes = span.get_minutes();
    if minutes > 0 {
        return (minutes, Unit::Minute);
    }

    (span.get_seconds(), Unit::Second)
}

fn phrase((count, unit): (i64, Unit), locale: &str, future: bool) -> String {
    let english = ["year", "month", "week", "day", "hour", "minute", "second"];
    let indonesian = ["tahun", "bulan", "minggu", "hari", "jam", "menit", "detik"];
    let index = match unit {
        Unit::Year => 0,
        Unit::Month => 1,
        Unit::Week => 2,
        Unit::Day => 3,
        Unit::Hour => 4,
        Unit::Minute => 5,
        _ => 6,
    };

    match locale {
        "id" => {
            let noun = indonesian[index];
            if future {
                format!("{count} {noun} dari sekarang")
            } else {
                format!("{count} {noun} yang lalu")
            }
        }
        _ => {
            let noun = english[index];
            let plural = if count == 1 { "" } else { "s" };
            if future {
                format!("{count} {noun}{plural} from now")
            } else {
                format!("{count} {noun}{plural} ago")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use laravel::time::ToSpan;

    use super::*;

    #[test]
    fn months_follow_the_locale() {
        let instant: Timestamp = "2026-05-05T09:05:00Z".parse().expect("instant");

        assert_eq!(formatted(Some(instant), "en").as_deref(), Some("05 May 2026 09:05"));
        assert_eq!(formatted(Some(instant), "id").as_deref(), Some("05 Mei 2026 09:05"));
        assert_eq!(formatted(Some(instant), "id").as_deref(), Some("05 Mei 2026 09:05"));
    }

    #[test]
    fn the_indonesian_august_abbreviation_is_carbons() {
        let instant: Timestamp = "2026-08-05T09:05:00Z".parse().expect("instant");

        assert_eq!(formatted(Some(instant), "id").as_deref(), Some("05 Agt 2026 09:05"));
        assert_eq!(formatted(Some(instant), "en").as_deref(), Some("05 Aug 2026 09:05"));
    }

    #[test]
    fn the_iso_string_carries_the_utc_offset() {
        let instant: Timestamp = "2026-05-05T09:05:00Z".parse().expect("instant");

        assert_eq!(iso(Some(instant)).as_deref(), Some("2026-05-05T09:05:00+00:00"));
    }

    #[test]
    fn a_missing_instant_packs_three_nulls() {
        assert_eq!(pack(None, "en"), (None, None, None));
    }

    #[test]
    fn the_relative_units_cascade_as_carbon_does() {
        assert_eq!(cascade(&1.hours()), (1, Unit::Hour));
        assert_eq!(cascade(&7.days()), (1, Unit::Week));
        assert_eq!(cascade(&6.days()), (6, Unit::Day), "six days stay days");
        assert_eq!(cascade(&1.months()), (1, Unit::Month));
        assert_eq!(cascade(&2.years()), (2, Unit::Year));
        assert_eq!(cascade(&90.seconds()), (90, Unit::Second));
    }
}
