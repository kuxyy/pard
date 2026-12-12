//! The rate-limit budget (ADR-0004, ADR-0011): the app aims to spend under 30% of each hourly
//! limit.
//!
//! It keeps what each read cost over the last hour. While the spend is under the target the
//! intervals stay as they are; above it, every interval is stretched in proportion.
//!
//! It also keeps the latest `x-ratelimit-*` reading of each limit, which covers the whole
//! account, agents included. When less than 30% of a limit is left, intervals stretch too; when
//! nothing is left, the work on that limit waits for its reset. And it keeps the app's reads under
//! half of each per-minute secondary limit. The spend and the readings are kept per hour in
//! `rate_usage` ([`save`]).

use std::collections::{BTreeMap, VecDeque};

use crate::clock::Timestamp;
use crate::db::{DbError, Writer};
use crate::github::{RateReading, RateResource, Usage};

pub(crate) const HOUR_MS: i64 = 60 * 60 * 1000;
pub(crate) const MINUTE_MS: i64 = 60 * 1000;

/// What the app's reads may spend in any minute: half of GitHub's secondary limits of 900 REST
/// points and 2,000 GraphQL points per minute (ADR-0011), as for writes. GraphQL is counted in
/// hourly points, which is never less than its secondary points for a query.
pub(crate) const REST_PER_MINUTE: u32 = 450;
pub(crate) const GRAPHQL_PER_MINUTE: u32 = 1_000;

/// GitHub's hourly limits per user: 5,000 GraphQL points and 5,000 REST requests.
pub(crate) const GRAPHQL_POINTS_PER_HOUR: u32 = 5_000;
pub(crate) const REST_REQUESTS_PER_HOUR: u32 = 5_000;

/// The share of each limit the app aims to stay under. A target, not a blocker: raise it with
/// a line in the decision log if the app needs more (docs/roadmap/01-read-engine.md).
pub(crate) const TARGET_PERCENT: u32 = 30;

/// The app's own writes (content-generating requests) in any minute and any hour: half of
/// GitHub's secondary limits of 80 and 500, so the owner's agents keep the other half
/// (ADR-0011 point 2). Every mutation counts, to be safe.
pub(crate) const WRITES_PER_MINUTE: usize = 40;
pub(crate) const WRITES_PER_HOUR: usize = 250;

/// What writes queued in the background (auto-add) may fill of those shares: 80%, 32 a minute
/// and 200 an hour, every write counted. The last 20% stays for the user's own writes (decision
/// log, 2026-12-11).
pub(crate) const BACKGROUND_WRITES_PER_MINUTE: usize = WRITES_PER_MINUTE * 4 / 5;
pub(crate) const BACKGROUND_WRITES_PER_HOUR: usize = WRITES_PER_HOUR * 4 / 5;

/// The most an interval is stretched, so nothing stops being read.
const MAX_STRETCH: i64 = 16;

#[derive(Debug, Default)]
pub(crate) struct Budget {
    spent: VecDeque<(Timestamp, Usage)>,
    readings: BTreeMap<RateResource, RateReading>,
    /// When each write of the last hour was sent, oldest first.
    writes: VecDeque<Timestamp>,
}

impl Budget {
    /// Counts one write sent at `at`, for the pacing of [`Budget::write_held_until`].
    pub(crate) fn record_write(&mut self, at: Timestamp) {
        self.writes.push_back(at);
    }

    /// Until when the next write must wait: the minute or the hour already holds the app's
    /// share of writes, or nothing is left of the GraphQL limit. `None` when it may go now.
    pub(crate) fn write_held_until(&mut self, now: Timestamp) -> Option<Timestamp> {
        self.writes_held_until(now, WRITES_PER_MINUTE, WRITES_PER_HOUR)
    }

    /// [`Budget::write_held_until`] for a write queued in the background: it stops at 80% of
    /// each share, so the user's writes always find room.
    pub(crate) fn background_write_held_until(&mut self, now: Timestamp) -> Option<Timestamp> {
        self.writes_held_until(
            now,
            BACKGROUND_WRITES_PER_MINUTE,
            BACKGROUND_WRITES_PER_HOUR,
        )
    }

    fn writes_held_until(
        &mut self,
        now: Timestamp,
        per_minute: usize,
        per_hour: usize,
    ) -> Option<Timestamp> {
        while self
            .writes
            .front()
            .is_some_and(|at| at.0 <= now.0 - HOUR_MS)
        {
            self.writes.pop_front();
        }
        // The window frees when enough of its oldest writes leave it.
        let frees = |window_ms: i64, share: usize| {
            let inside: Vec<&Timestamp> = self
                .writes
                .iter()
                .filter(|at| at.0 > now.0 - window_ms)
                .collect();
            let over = (inside.len() + 1).checked_sub(share)?;
            over.checked_sub(1)
                .and_then(|at| inside.get(at))
                .map(|at| Timestamp(at.0 + window_ms))
        };
        let minute = frees(MINUTE_MS, per_minute);
        let hour = frees(HOUR_MS, per_hour);
        minute
            .max(hour)
            .max(self.held_until(RateResource::Graphql, now))
    }

    pub(crate) fn record(&mut self, at: Timestamp, usage: Usage) {
        if usage != Usage::NONE {
            self.spent.push_back((at, usage));
        }
    }

    /// What was spent in the hour before `now`.
    pub(crate) fn last_hour(&mut self, now: Timestamp) -> Usage {
        while let Some((at, _)) = self.spent.front() {
            if at.0 <= now.0 - HOUR_MS {
                self.spent.pop_front();
            } else {
                break;
            }
        }
        self.spent
            .iter()
            .fold(Usage::NONE, |total, (_, usage)| total.plus(*usage))
    }

    /// The target for each limit: 30% of 5,000 is 1,500.
    pub(crate) fn target() -> Usage {
        Usage {
            graphql_points: GRAPHQL_POINTS_PER_HOUR * TARGET_PERCENT / 100,
            rest_requests: REST_REQUESTS_PER_HOUR * TARGET_PERCENT / 100,
        }
    }

    /// Keeps the latest reading of a limit. True when it says something new.
    pub(crate) fn observe(&mut self, reading: RateReading) -> bool {
        self.readings.insert(reading.resource, reading) != Some(reading)
    }

    /// How much to multiply every interval by: 1 under the target, then in proportion to how
    /// far over it the busiest limit is, up to 16. A reading with less than 30% of its limit
    /// left stretches in proportion too: half of that left is a stretch of 2.
    pub(crate) fn stretch(&mut self, now: Timestamp) -> i64 {
        let spent = self.last_hour(now);
        let target = Budget::target();
        let ratio = |spent: u32, target: u32| i64::from(spent.div_ceil(target.max(1)));
        let own = ratio(spent.graphql_points, target.graphql_points)
            .max(ratio(spent.rest_requests, target.rest_requests));
        let measured = self
            .readings
            .values()
            .filter(|r| r.reset_at > now)
            .map(|r| {
                let share = r.limit.saturating_mul(TARGET_PERCENT) / 100;
                if r.remaining < share {
                    ratio(share, r.remaining.max(1))
                } else {
                    1
                }
            })
            .max()
            .unwrap_or(1);
        own.max(measured).clamp(1, MAX_STRETCH)
    }

    /// Until when the work on `resource` must wait: nothing is left of the hourly limit until
    /// its reset, or the app's reads filled their share of the minute. `None` when it may run.
    pub(crate) fn held_until(&self, resource: RateResource, now: Timestamp) -> Option<Timestamp> {
        let exhausted = self
            .readings
            .get(&resource)
            .filter(|r| r.remaining == 0 && r.reset_at > now)
            .map(|r| r.reset_at);
        exhausted.max(self.minute_full_until(resource, now))
    }

    /// When the minute's spend on `resource` drops below the app's share again, if it is not
    /// below it now.
    fn minute_full_until(&self, resource: RateResource, now: Timestamp) -> Option<Timestamp> {
        let share = match resource {
            RateResource::Rest => REST_PER_MINUTE,
            RateResource::Graphql => GRAPHQL_PER_MINUTE,
        };
        let window: Vec<(Timestamp, u32)> = self
            .spent
            .iter()
            .filter(|(at, _)| at.0 > now.0 - MINUTE_MS)
            .map(|(at, usage)| (*at, resource.of(*usage)))
            .collect();
        let mut total: u32 = window.iter().map(|(_, spent)| spent).sum();
        if total < share {
            return None;
        }
        // Oldest first: each spend leaves the window a minute after it was made.
        for (at, spent) in window {
            total -= spent;
            if total < share {
                return Some(Timestamp(at.0 + MINUTE_MS));
            }
        }
        None
    }
}

/// Adds `spent` to the current hour's row of each limit in `rate_usage`, with the latest of
/// `readings` (oldest first). A limit with nothing spent and no reading is left alone.
pub(crate) fn save(
    cache: &Writer,
    now: Timestamp,
    spent: Usage,
    readings: Vec<RateReading>,
) -> Result<(), DbError> {
    let hour = now.0 - now.0.rem_euclid(HOUR_MS);
    let rows: Vec<(&'static str, u32, Option<RateReading>)> = RateResource::ALL
        .into_iter()
        .map(|resource| {
            let reading = readings
                .iter()
                .rev()
                .find(|r| r.resource == resource)
                .copied();
            (resource.name(), resource.of(spent), reading)
        })
        .filter(|(_, spent, reading)| *spent > 0 || reading.is_some())
        .collect();
    if rows.is_empty() {
        return Ok(());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        for (resource, spent, reading) in &rows {
            tx.execute(
                "INSERT INTO rate_usage (hour, resource, spent, limit_total, remaining, used, reset_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (hour, resource) DO UPDATE SET
                    spent = spent + excluded.spent,
                    limit_total = coalesce(excluded.limit_total, limit_total),
                    remaining = coalesce(excluded.remaining, remaining),
                    used = coalesce(excluded.used, used),
                    reset_at = coalesce(excluded.reset_at, reset_at)",
                (
                    hour,
                    resource,
                    spent,
                    reading.map(|r| r.limit),
                    reading.map(|r| r.remaining),
                    reading.map(|r| r.used),
                    reading.map(|r| r.reset_at.0),
                ),
            )?;
        }
        tx.commit()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spend_older_than_an_hour_no_longer_counts() {
        let mut budget = Budget::default();
        budget.record(Timestamp(0), Usage::rest(10));
        budget.record(Timestamp(HOUR_MS / 2), Usage::graphql(3));
        assert_eq!(
            budget.last_hour(Timestamp(HOUR_MS - 1)),
            Usage::rest(10).plus(Usage::graphql(3))
        );
        assert_eq!(budget.last_hour(Timestamp(HOUR_MS)), Usage::graphql(3));
    }

    #[test]
    fn intervals_stretch_only_above_the_target() {
        let mut budget = Budget::default();
        let now = Timestamp(HOUR_MS);
        budget.record(now, Usage::rest(1_500));
        assert_eq!(budget.stretch(now), 1, "at the target, no stretch");

        budget.record(now, Usage::rest(1));
        assert_eq!(budget.stretch(now), 2, "just over it");

        budget.record(now, Usage::graphql(40_000));
        assert_eq!(budget.stretch(now), 16, "never more than 16");
    }

    fn reading(resource: RateResource, remaining: u32, reset_at: i64) -> RateReading {
        RateReading {
            resource,
            limit: 5_000,
            remaining,
            used: 5_000 - remaining,
            reset_at: Timestamp(reset_at),
        }
    }

    #[test]
    fn a_limit_running_low_for_the_whole_account_stretches_intervals() {
        let mut budget = Budget::default();
        let now = Timestamp(HOUR_MS);
        budget.observe(reading(RateResource::Rest, 2_000, now.0 + 1));
        assert_eq!(budget.stretch(now), 1, "more than 30% left");

        budget.observe(reading(RateResource::Rest, 750, now.0 + 1));
        assert_eq!(budget.stretch(now), 2, "half of the app's share left");

        budget.observe(reading(RateResource::Graphql, 10, now.0 + 1));
        assert_eq!(budget.stretch(now), 16, "never more than 16");

        let after_reset = Timestamp(now.0 + 1);
        assert_eq!(budget.stretch(after_reset), 1, "the window started again");
    }

    #[test]
    fn an_empty_limit_holds_only_its_own_work_until_the_reset() {
        let mut budget = Budget::default();
        let now = Timestamp(HOUR_MS);
        let reset = now.0 + 10 * MINUTE_MS;
        assert!(budget.observe(reading(RateResource::Graphql, 0, reset)));
        assert!(
            !budget.observe(reading(RateResource::Graphql, 0, reset)),
            "the same reading again is nothing new"
        );
        assert_eq!(
            budget.held_until(RateResource::Graphql, now),
            Some(Timestamp(reset))
        );
        assert_eq!(budget.held_until(RateResource::Rest, now), None);
        assert_eq!(
            budget.held_until(RateResource::Graphql, Timestamp(reset)),
            None
        );
    }

    #[test]
    fn reads_fill_at_most_half_of_each_per_minute_limit() {
        let mut budget = Budget::default();
        let start = Timestamp(HOUR_MS);
        budget.record(start, Usage::rest(300));
        let later = Timestamp(start.0 + 30_000);
        budget.record(later, Usage::rest(149).plus(Usage::graphql(999)));
        assert_eq!(budget.held_until(RateResource::Rest, later), None, "449");
        assert_eq!(budget.held_until(RateResource::Graphql, later), None, "999");

        budget.record(later, Usage::rest(1));
        assert_eq!(
            budget.held_until(RateResource::Rest, later),
            Some(Timestamp(start.0 + MINUTE_MS)),
            "450: held until the first 300 leave the minute"
        );
        assert_eq!(budget.held_until(RateResource::Graphql, later), None);
        assert_eq!(
            budget.held_until(RateResource::Rest, Timestamp(start.0 + MINUTE_MS)),
            None
        );
    }

    #[test]
    fn the_target_is_30_percent_of_each_limit() {
        assert_eq!(
            Budget::target(),
            Usage {
                graphql_points: 1_500,
                rest_requests: 1_500
            }
        );
    }

    #[test]
    fn writes_stay_under_half_of_the_content_limits() {
        let mut budget = Budget::default();
        let start = Timestamp(HOUR_MS);
        for n in 0..39 {
            budget.record_write(Timestamp(start.0 + n));
        }
        assert_eq!(
            budget.write_held_until(Timestamp(start.0 + 39)),
            None,
            "39 sent, one more fits"
        );
        budget.record_write(Timestamp(start.0 + 39));
        assert_eq!(
            budget.write_held_until(Timestamp(start.0 + 40)),
            Some(Timestamp(start.0 + MINUTE_MS)),
            "40 in the minute: until the first leaves it"
        );
        assert_eq!(
            budget.write_held_until(Timestamp(start.0 + MINUTE_MS)),
            None
        );

        // 250 in the hour, spread so no minute is full.
        let mut budget = Budget::default();
        for n in 0..250 {
            budget.record_write(Timestamp(start.0 + n * 10_000));
        }
        let after = Timestamp(start.0 + 250 * 10_000);
        assert_eq!(
            budget.write_held_until(after),
            Some(Timestamp(start.0 + HOUR_MS)),
            "the hour holds 250: until the first leaves it"
        );
    }

    #[test]
    fn background_writes_stop_at_80_percent_of_each_share_while_user_writes_still_go() {
        assert_eq!(
            (BACKGROUND_WRITES_PER_MINUTE, BACKGROUND_WRITES_PER_HOUR),
            (32, 200)
        );
        let mut budget = Budget::default();
        let start = Timestamp(HOUR_MS);
        for n in 0..31 {
            budget.record_write(Timestamp(start.0 + n));
        }
        let now = Timestamp(start.0 + 31);
        assert_eq!(budget.background_write_held_until(now), None, "31 sent");
        budget.record_write(now);
        assert_eq!(
            budget.background_write_held_until(now),
            Some(Timestamp(start.0 + MINUTE_MS)),
            "32 in the minute: the background waits for the first to leave it"
        );
        assert_eq!(
            budget.write_held_until(now),
            None,
            "the user's writes still go"
        );

        // 200 in the hour, spread so no minute holds 32.
        let mut budget = Budget::default();
        for n in 0..200 {
            budget.record_write(Timestamp(start.0 + n * 10_000));
        }
        let after = Timestamp(start.0 + 200 * 10_000);
        assert_eq!(
            budget.background_write_held_until(after),
            Some(Timestamp(start.0 + HOUR_MS))
        );
        assert_eq!(budget.write_held_until(after), None);
    }

    #[test]
    fn writes_wait_while_the_graphql_limit_is_empty() {
        let mut budget = Budget::default();
        let now = Timestamp(HOUR_MS);
        let reset = Timestamp(now.0 + 600_000);
        budget.observe(RateReading {
            resource: RateResource::Graphql,
            limit: 5_000,
            remaining: 0,
            used: 5_000,
            reset_at: reset,
        });
        assert_eq!(budget.write_held_until(now), Some(reset));
    }
}
