//! The `advance` loop (ADR-0008 decision 1): the app drives the engine's time.
//!
//! The decisions are pure functions, tested here; `lib.rs` only wires them to Tauri.

use engine::clock::Timestamp;
use engine::github::GithubError;
use engine::github::real::auth::{AuthError, Grant};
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

/// How trading the refresh token ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refreshed {
    /// A new pair is in use.
    Renewed,
    /// GitHub refused it, or there is no refresh token to trade: only a new sign-in helps.
    Refused,
    /// GitHub could not be reached or answered something unexpected: the token may still be good.
    Unreachable,
}

/// Classifies what the sign-in client answered.
pub fn refreshed(answer: &Result<Grant, AuthError>) -> Refreshed {
    match answer {
        Ok(Grant::Granted(_)) => Refreshed::Renewed,
        Ok(Grant::Expired | Grant::Denied) | Err(AuthError::Refused(_)) => Refreshed::Refused,
        Ok(Grant::Pending | Grant::SlowDown { .. })
        | Err(AuthError::Network(_) | AuthError::Unexpected(_)) => Refreshed::Unreachable,
    }
}

/// What the loop does after a refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterRefresh {
    Advance,
    SignOut,
    /// Wait this long, unless something wakes the loop first.
    Wait {
        ms: i64,
    },
}

/// The wait after the first unreachable refresh; it doubles with each one in a row.
const FIRST_BACKOFF_MS: i64 = 30_000;
const MAX_BACKOFF_MS: i64 = 300_000;

/// `failures`: how many refreshes in a row were unreachable, this one included.
pub fn after_refresh(refreshed: Refreshed, failures: u32) -> AfterRefresh {
    match refreshed {
        Refreshed::Renewed => AfterRefresh::Advance,
        Refreshed::Refused => AfterRefresh::SignOut,
        Refreshed::Unreachable => {
            // Five doublings are already past the longest wait.
            let doublings = failures.clamp(1, 5) - 1;
            AfterRefresh::Wait {
                ms: (FIRST_BACKOFF_MS << doublings).min(MAX_BACKOFF_MS),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::github::Usage;
    use engine::github::real::auth::Token;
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

    fn granted() -> Grant {
        Grant::Granted(Token {
            access_token: "new".into(),
            refresh_token: Some("next".into()),
            expires_at: None,
            refresh_expires_at: None,
        })
    }

    #[test]
    fn only_an_answer_that_kills_the_refresh_token_counts_as_refused() {
        assert_eq!(refreshed(&Ok(granted())), Refreshed::Renewed);
        for dead in [
            Err(AuthError::Refused("bad_refresh_token".into())),
            Ok(Grant::Expired),
            Ok(Grant::Denied),
        ] {
            assert_eq!(refreshed(&dead), Refreshed::Refused);
        }
        for unsure in [
            Err(AuthError::Network("no route".into())),
            Err(AuthError::Unexpected("502".into())),
            Ok(Grant::Pending),
        ] {
            assert_eq!(refreshed(&unsure), Refreshed::Unreachable);
        }
    }

    /// Issue #37: a refused refresh looked like a network error, so the loop asked GitHub again
    /// at once, for ever, and the user was never told to sign in.
    #[test]
    fn a_refused_refresh_signs_out_and_an_unreachable_one_waits_longer_each_time() {
        assert_eq!(
            after_refresh(Refreshed::Renewed, 0),
            AfterRefresh::Advance,
            "a new token is tried at once"
        );
        for failures in [0, 1, 7] {
            assert_eq!(
                after_refresh(Refreshed::Refused, failures),
                AfterRefresh::SignOut
            );
        }
        let waits = [0, 1, 2, 3, 4, 5, 6, 40, u32::MAX].map(|failures| {
            match after_refresh(Refreshed::Unreachable, failures) {
                AfterRefresh::Wait { ms } => ms / 1_000,
                other => panic!("no network must not end in {other:?}"),
            }
        });
        assert_eq!(waits, [30, 30, 60, 120, 240, 300, 300, 300, 300]);
    }
}
