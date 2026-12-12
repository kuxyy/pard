//! Time is injected (architecture rule 9). Nothing else in the engine reads the system clock.

use std::sync::atomic::{AtomicI64, Ordering};

/// Milliseconds since the Unix epoch, UTC.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct Timestamp(pub i64);

impl Timestamp {
    /// GitHub's ISO 8601 UTC text to the second, `2026-12-09T10:00:00Z`, so text order is time
    /// order like `updated_at` in the cache.
    pub fn to_iso(self) -> String {
        let secs = self.0.div_euclid(1000);
        let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
        // Civil date from days since 1970-01-01 (Howard Hinnant's `civil_from_days`).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            rest / 3600,
            rest % 3600 / 60,
            rest % 60
        )
    }
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

impl Timestamp {
    /// Reads GitHub's ISO 8601 UTC text, `2026-12-09T10:00:00Z` (fractions of a second are
    /// dropped). `None` when it is not one.
    pub fn from_iso(text: &str) -> Option<Timestamp> {
        let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
        let mut d = date.split('-').map(str::parse::<i64>);
        let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
        let time = time.split('.').next()?;
        let mut t = time.split(':').map(str::parse::<i64>);
        let (h, min, s) = (t.next()?.ok()?, t.next()?.ok()?, t.next()?.ok()?);
        if d.next().is_some()
            || t.next().is_some()
            || !(1..=12).contains(&m)
            || !(1..=31).contains(&day)
            || !(0..24).contains(&h)
            || !(0..60).contains(&min)
            || !(0..61).contains(&s)
        {
            return None;
        }
        let secs = days_from_civil(y, m, day) * 86_400 + h * 3600 + min * 60 + s;
        Some(Timestamp(secs.checked_mul(1000)?))
    }
}

/// A `YYYY-MM-DD` date plus `days`; `None` when `date` is not one.
pub fn add_days(date: &str, days: u32) -> Option<String> {
    let mut parts = date.split('-').map(str::parse::<i64>);
    let (y, m, d) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Days from the civil date, then back with `to_iso`.
    let epoch_days = days_from_civil(y, m, d) + i64::from(days);
    Timestamp(epoch_days * 86_400_000)
        .to_iso()
        .get(..10)
        .map(str::to_string)
}

impl Timestamp {
    /// The Monday of this time's week (UTC), as `YYYY-MM-DD`: where pard starts a new Project's
    /// first cycle.
    pub fn week_start(self) -> String {
        let days = self.0.div_euclid(86_400_000);
        // 1970-01-01 was a Thursday: three days after a Monday.
        let monday = days - (days + 3).rem_euclid(7);
        Timestamp(monday * 86_400_000).to_iso()[..10].to_string()
    }
}

pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

/// The real clock. The only place allowed to call `SystemTime::now`.
#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    #[expect(
        clippy::disallowed_methods,
        reason = "SystemClock is the one adapter that reads the system time (architecture rule 9)"
    )]
    fn now(&self) -> Timestamp {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(0);
        Timestamp(millis)
    }
}

/// A clock that only moves when told to. For tests and the simulated day.
#[derive(Debug)]
pub struct FakeClock(AtomicI64);

impl FakeClock {
    pub fn at(start: Timestamp) -> Self {
        FakeClock(AtomicI64::new(start.0))
    }

    pub fn advance(&self, millis: i64) {
        self.0.fetch_add(millis, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        Timestamp(self.0.load(Ordering::SeqCst))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_clock_moves_only_when_advanced() {
        let clock = FakeClock::at(Timestamp(1_000));
        assert_eq!(clock.now(), Timestamp(1_000));
        clock.advance(250);
        assert_eq!(clock.now(), Timestamp(1_250));
    }

    #[test]
    fn a_timestamp_reads_as_githubs_iso_text() {
        assert_eq!(Timestamp(0).to_iso(), "1970-01-01T00:00:00Z");
        assert_eq!(
            Timestamp(1_796_774_400_000).to_iso(),
            "2026-12-09T00:00:00Z"
        );
        assert_eq!(
            Timestamp(1_796_774_400_000 + 37_230_999).to_iso(),
            "2026-12-09T10:20:30Z"
        );
        assert_eq!(Timestamp(951_782_400_000).to_iso(), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn githubs_iso_text_reads_back_as_the_same_timestamp() {
        for ms in [0, 951_782_400_000, 1_796_774_400_000 + 37_230_000] {
            assert_eq!(
                Timestamp::from_iso(&Timestamp(ms).to_iso()),
                Some(Timestamp(ms))
            );
        }
        assert_eq!(
            Timestamp::from_iso("2026-12-09T10:20:30.123Z"),
            Some(Timestamp(1_796_774_400_000 + 37_230_000))
        );
        for bad in [
            "",
            "2026-12-09",
            "2026-12-09T10:20:30",
            "2026-13-09T10:20:30Z",
            "x",
        ] {
            assert_eq!(Timestamp::from_iso(bad), None, "{bad}");
        }
    }

    #[test]
    fn days_are_added_across_months_years_and_leap_days() {
        assert_eq!(add_days("2026-12-21", 14).as_deref(), Some("2027-01-04"));
        assert_eq!(add_days("2028-02-28", 1).as_deref(), Some("2028-02-29"));
        assert_eq!(add_days("2026-02-28", 1).as_deref(), Some("2026-03-01"));
        assert_eq!(add_days("2026-12-07", 0).as_deref(), Some("2026-12-07"));
        assert_eq!(add_days("no date", 1), None);
        assert_eq!(add_days("2026-13-01", 1), None);
    }

    #[test]
    fn a_week_starts_on_monday() {
        // 2026-12-09 was a Wednesday.
        assert_eq!(Timestamp(1_796_774_400_000).week_start(), "2026-12-07");
        assert_eq!(
            Timestamp(1_796_774_400_000 - 2 * 86_400_000).week_start(),
            "2026-12-07"
        );
        assert_eq!(
            Timestamp(1_796_774_400_000 - 3 * 86_400_000).week_start(),
            "2026-11-30"
        );
    }
}
