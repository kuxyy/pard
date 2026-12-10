//! The rate-limit budget (ADR-0004): the app aims to spend under 30% of each hourly limit.
//!
//! It keeps what each read cost over the last hour. While the spend is under the target the
//! intervals stay as they are; above it, every interval is stretched in proportion.
//! Persisting the spend (`rate_usage`), the real usage from headers and the secondary limits
//! of ADR-0011 arrive with the real adapter.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the facade's advance wires the Scheduler once the real adapter exists, later in milestone 1"
    )
)]

use std::collections::VecDeque;

use crate::clock::Timestamp;
use crate::github::Usage;

pub(crate) const HOUR_MS: i64 = 60 * 60 * 1000;

/// GitHub's hourly limits per user: 5,000 GraphQL points and 5,000 REST requests.
pub(crate) const GRAPHQL_POINTS_PER_HOUR: u32 = 5_000;
pub(crate) const REST_REQUESTS_PER_HOUR: u32 = 5_000;

/// The share of each limit the app aims to stay under. A target, not a blocker: raise it with
/// a line in the decision log if the app needs more (docs/roadmap/01-read-engine.md).
pub(crate) const TARGET_PERCENT: u32 = 30;

/// The most an interval is stretched, so nothing stops being read.
const MAX_STRETCH: i64 = 16;

#[derive(Debug, Default)]
pub(crate) struct Budget {
    spent: VecDeque<(Timestamp, Usage)>,
}

impl Budget {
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

    /// How much to multiply every interval by: 1 under the target, then in proportion to how
    /// far over it the busiest limit is, up to 16.
    pub(crate) fn stretch(&mut self, now: Timestamp) -> i64 {
        let spent = self.last_hour(now);
        let target = Budget::target();
        let ratio = |spent: u32, target: u32| i64::from(spent.div_ceil(target.max(1)));
        ratio(spent.graphql_points, target.graphql_points)
            .max(ratio(spent.rest_requests, target.rest_requests))
            .clamp(1, MAX_STRETCH)
    }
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
}
