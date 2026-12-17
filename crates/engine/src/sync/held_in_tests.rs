//! What holds on-demand reads in the tests of the release and Actions demands, so both hubs
//! are held the same ways.

use crate::Engine;
use crate::clock::Timestamp;
use crate::github::{FakeGithub, GithubError, RateReading, RateResource, Usage};

/// What holds on-demand reads, and for which limit.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Held {
    /// Nothing is left of the hourly limit until its reset.
    Hour(RateResource),
    /// The app's reads filled their share of the minute.
    Minute(RateResource),
}

impl Held {
    /// Puts the hold on, as of `now`, and says when it frees.
    pub(crate) async fn put_on(
        self,
        github: &FakeGithub,
        engine: &Engine,
        now: Timestamp,
    ) -> Timestamp {
        match self {
            Held::Hour(resource) => {
                let reset_at = Timestamp(now.0 + 20_000);
                github.set_rate_limit(RateReading {
                    resource,
                    limit: 5_000,
                    remaining: 0,
                    used: 5_000,
                    reset_at,
                });
                reset_at
            }
            Held::Minute(resource) => {
                let share = match resource {
                    RateResource::Rest => Usage::rest(450),
                    RateResource::Graphql => Usage::graphql(1_000),
                };
                engine
                    .scheduler
                    .lock()
                    .await
                    .budget_mut()
                    .record(now, share);
                Timestamp(now.0 + 60_000)
            }
        }
    }
}

/// GitHub's answer when a rate limit was hit and says to wait `retry_after_secs`.
pub(crate) fn rate_limited(retry_after_secs: i64) -> GithubError {
    GithubError::RateLimited {
        retry_after_secs: Some(retry_after_secs),
        reset_at: None,
    }
}
