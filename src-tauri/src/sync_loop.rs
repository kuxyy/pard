//! The `advance` loop (ADR-0008 decision 1): the app drives the engine's time.
//!
//! The decisions are pure functions, tested here; `lib.rs` only wires them to Tauri.

use engine::clock::Timestamp;
use engine::github::GithubError;
use engine::{Advanced, FailureCause};

/// The longest sleep, so a sleeping laptop that wakes up does not wait out a stale timer.
pub const MAX_SLEEP_MS: i64 = 60_000;

/// What the loop does after one `advance`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// Sleep this long, unless a focus change or an action wakes the loop first.
    Sleep { ms: i64 },
    /// GitHub refused the token: refresh it and advance again.
    Refresh,
    /// Refused again right after a refresh: forget the token and ask the user to sign in.
    SignOut,
}

/// `just_refreshed`: this `advance` ran right after a refresh.
pub fn after_advance(advanced: &Advanced, now: Timestamp, just_refreshed: bool) -> Next {
    let refused = advanced
        .failed
        .iter()
        .any(|f| f.cause == FailureCause::Github(GithubError::Unauthorized));
    if refused {
        return if just_refreshed {
            Next::SignOut
        } else {
            Next::Refresh
        };
    }
    Next::Sleep {
        ms: (advanced.next_wake.0 - now.0).clamp(0, MAX_SLEEP_MS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::github::Usage;
    use engine::{Changed, Failure};

    fn advanced(next_wake: i64, failed: Vec<Failure>) -> Advanced {
        Advanced {
            next_wake: Timestamp(next_wake),
            spent: Usage::NONE,
            changed: Changed::default(),
            failed,
        }
    }

    fn failure(cause: FailureCause) -> Failure {
        Failure {
            what: "issues of kuxyy/pard".into(),
            cause,
        }
    }

    #[test]
    fn the_loop_sleeps_until_the_next_wake_within_bounds() {
        let now = Timestamp(1_000_000);
        assert_eq!(
            after_advance(&advanced(1_025_000, vec![]), now, false),
            Next::Sleep { ms: 25_000 }
        );
        assert_eq!(
            after_advance(&advanced(1_000_000 + 300_000, vec![]), now, false),
            Next::Sleep { ms: MAX_SLEEP_MS }
        );
        assert_eq!(
            after_advance(&advanced(999_000, vec![]), now, false),
            Next::Sleep { ms: 0 }
        );
    }

    #[test]
    fn a_refused_token_is_refreshed_once_then_the_user_signs_in_again() {
        let now = Timestamp(1_000_000);
        let refused = || failure(FailureCause::Github(GithubError::Unauthorized));
        assert_eq!(
            after_advance(&advanced(1_025_000, vec![refused()]), now, false),
            Next::Refresh
        );
        assert_eq!(
            after_advance(&advanced(1_025_000, vec![refused()]), now, true),
            Next::SignOut,
            "a refresh that did not help is not tried in a loop"
        );
        let missing = failure(FailureCause::Github(GithubError::NotFound("x".into())));
        assert_eq!(
            after_advance(&advanced(1_025_000, vec![missing]), now, false),
            Next::Sleep { ms: 25_000 },
            "other failures wait their interval"
        );
    }
}
