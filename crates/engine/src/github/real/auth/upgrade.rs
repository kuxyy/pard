//! Asking for more scopes through the same device flow (ADR-0012): the signed-in user allows
//! pard to read their GitHub Projects, to copy planning from one.
//!
//! The flow never touches what is stored. It ends in an outcome, and only an approval by the
//! account that is signed in is a token to keep; a cancel, a refusal, an expired code or another
//! account leaves the app signed in as it was.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{AuthError, DeviceCode, Grant, SignIn, Token};
use crate::clock::Clock;
use crate::clock::Timestamp;
use crate::github::BoxFuture;

/// The calls of the device flow, so the wait for an approval can be driven without a network.
pub trait DeviceFlow: Send + Sync {
    /// One poll of the flow for `device_code`.
    fn poll(&self, device_code: &str, now: Timestamp) -> BoxFuture<'_, Result<Grant, AuthError>>;
    /// The login of the account `access_token` belongs to.
    fn login_of(&self, access_token: &str) -> BoxFuture<'_, Result<String, AuthError>>;
}

impl DeviceFlow for SignIn {
    fn poll(&self, device_code: &str, now: Timestamp) -> BoxFuture<'_, Result<Grant, AuthError>> {
        let device_code = device_code.to_string();
        Box::pin(async move { SignIn::poll(self, &device_code, now).await })
    }

    fn login_of(&self, access_token: &str) -> BoxFuture<'_, Result<String, AuthError>> {
        let access_token = access_token.to_string();
        Box::pin(async move { SignIn::login_of(self, &access_token).await })
    }
}

/// How asking for more scopes ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradeOutcome {
    /// The signed-in account approved: this token replaces the stored one.
    Approved(Token),
    /// The user cancelled.
    Cancelled,
    /// The code expired before anyone approved it.
    Expired,
    /// The user refused on GitHub.
    Denied,
    /// Someone else approved: nothing is stored.
    OtherAccount { signed_in: String, approved: String },
    /// GitHub or the network failed; the message says how.
    Failed(String),
}

/// Waits for the approval of `code` and says how it ended. `wait` sleeps the given milliseconds
/// (the caller's timer, so tests never sleep) and `cancelled` is set by whoever cancels.
/// `signed_in` is the login the stored token belongs to.
pub async fn upgrade(
    flow: &dyn DeviceFlow,
    clock: &dyn Clock,
    code: &DeviceCode,
    signed_in: &str,
    cancelled: &AtomicBool,
    wait: impl Fn(i64) -> BoxFuture<'static, ()>,
) -> UpgradeOutcome {
    let mut interval = code.interval_ms;
    loop {
        wait(interval).await;
        if cancelled.load(Ordering::SeqCst) {
            return UpgradeOutcome::Cancelled;
        }
        if clock.now() >= code.expires_at {
            return UpgradeOutcome::Expired;
        }
        match flow.poll(&code.device_code, clock.now()).await {
            Ok(Grant::Pending) => {}
            Ok(Grant::SlowDown { interval_ms }) => interval = interval_ms,
            Ok(Grant::Expired) => return UpgradeOutcome::Expired,
            Ok(Grant::Denied) => return UpgradeOutcome::Denied,
            Ok(Grant::Granted(token)) => {
                return match flow.login_of(&token.access_token).await {
                    Ok(approved) if approved.eq_ignore_ascii_case(signed_in) => {
                        UpgradeOutcome::Approved(token)
                    }
                    Ok(approved) => UpgradeOutcome::OtherAccount {
                        signed_in: signed_in.to_string(),
                        approved,
                    },
                    Err(error) => UpgradeOutcome::Failed(error.to_string()),
                };
            }
            Err(error) => return UpgradeOutcome::Failed(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::*;
    use crate::clock::FakeClock;

    const NOW: Timestamp = Timestamp(1_000_000);

    fn code() -> DeviceCode {
        DeviceCode {
            device_code: "dc".into(),
            user_code: "WDJB-MJHT".into(),
            verification_uri: "https://github.com/login/device".into(),
            expires_at: Timestamp(NOW.0 + 900_000),
            interval_ms: 5_000,
        }
    }

    fn token() -> Token {
        Token {
            access_token: "ghu_new".into(),
            expires_at: None,
            refresh_token: None,
            refresh_expires_at: None,
        }
    }

    /// Answers polls from a script; what is asked of it is kept.
    struct Scripted {
        polls: Mutex<VecDeque<Result<Grant, AuthError>>>,
        login: Result<String, String>,
        logins_asked: Mutex<Vec<String>>,
    }

    impl Scripted {
        fn new(polls: Vec<Result<Grant, AuthError>>, login: Result<&str, &str>) -> Scripted {
            Scripted {
                polls: Mutex::new(polls.into()),
                login: login.map(str::to_string).map_err(str::to_string),
                logins_asked: Mutex::new(Vec::new()),
            }
        }
    }

    impl DeviceFlow for Scripted {
        fn poll(&self, _: &str, _: Timestamp) -> BoxFuture<'_, Result<Grant, AuthError>> {
            let next = self.polls.lock().unwrap().pop_front();
            Box::pin(async move { next.unwrap_or(Ok(Grant::Pending)) })
        }

        fn login_of(&self, access_token: &str) -> BoxFuture<'_, Result<String, AuthError>> {
            self.logins_asked
                .lock()
                .unwrap()
                .push(access_token.to_string());
            let login = self.login.clone();
            Box::pin(async move { login.map_err(AuthError::Network) })
        }
    }

    /// Runs `upgrade` with a wait that never sleeps and records the waits asked, and a clock that
    /// moves by what was waited.
    async fn run(
        flow: &Scripted,
        cancelled: &AtomicBool,
        signed_in: &str,
    ) -> (UpgradeOutcome, Vec<i64>) {
        let clock = std::sync::Arc::new(FakeClock::at(NOW));
        let waits = std::sync::Arc::new(Mutex::new(Vec::new()));
        let (c, w) = (clock.clone(), waits.clone());
        let outcome = upgrade(
            flow,
            clock.as_ref(),
            &code(),
            signed_in,
            cancelled,
            move |ms| {
                c.advance(ms);
                w.lock().unwrap().push(ms);
                Box::pin(async {})
            },
        )
        .await;
        let waited = waits.lock().unwrap().clone();
        (outcome, waited)
    }

    #[tokio::test]
    async fn the_signed_in_account_approving_gives_the_token_to_keep() {
        let flow = Scripted::new(
            vec![Ok(Grant::Pending), Ok(Grant::Granted(token()))],
            Ok("Octo"),
        );

        let (outcome, waits) = run(&flow, &AtomicBool::new(false), "octo").await;

        assert_eq!(outcome, UpgradeOutcome::Approved(token()));
        assert_eq!(waits, [5_000, 5_000], "one wait before each poll");
        assert_eq!(
            *flow.logins_asked.lock().unwrap(),
            ["ghu_new"],
            "who approved is asked with the new token"
        );
    }

    #[tokio::test]
    async fn another_account_approving_is_refused_and_named() {
        let flow = Scripted::new(vec![Ok(Grant::Granted(token()))], Ok("mallory"));

        let (outcome, _) = run(&flow, &AtomicBool::new(false), "octo").await;

        assert_eq!(
            outcome,
            UpgradeOutcome::OtherAccount {
                signed_in: "octo".into(),
                approved: "mallory".into()
            }
        );
    }

    #[tokio::test]
    async fn not_knowing_who_approved_keeps_nothing() {
        let flow = Scripted::new(vec![Ok(Grant::Granted(token()))], Err("offline"));

        let (outcome, _) = run(&flow, &AtomicBool::new(false), "octo").await;

        assert!(
            matches!(&outcome, UpgradeOutcome::Failed(m) if m.contains("offline")),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn cancelling_ends_the_wait_without_asking_github() {
        let flow = Scripted::new(vec![Ok(Grant::Granted(token()))], Ok("octo"));

        let (outcome, _) = run(&flow, &AtomicBool::new(true), "octo").await;

        assert_eq!(outcome, UpgradeOutcome::Cancelled);
        assert!(
            flow.logins_asked.lock().unwrap().is_empty(),
            "a token that arrives after a cancel is never looked at"
        );
        assert_eq!(flow.polls.lock().unwrap().len(), 1, "not even polled");
    }

    #[tokio::test]
    async fn a_code_nobody_approved_expires() {
        let flow = Scripted::new(vec![], Ok("octo"));

        let (outcome, waits) = run(&flow, &AtomicBool::new(false), "octo").await;

        assert_eq!(outcome, UpgradeOutcome::Expired);
        assert_eq!(
            waits.len(),
            180,
            "900 s of 5 s waits, then the clock says so"
        );
    }

    #[tokio::test]
    async fn github_saying_the_code_expired_ends_it() {
        let flow = Scripted::new(vec![Ok(Grant::Expired)], Ok("octo"));

        let (outcome, _) = run(&flow, &AtomicBool::new(false), "octo").await;

        assert_eq!(outcome, UpgradeOutcome::Expired);
    }

    #[tokio::test]
    async fn refusing_on_github_is_denied() {
        let flow = Scripted::new(vec![Ok(Grant::Denied)], Ok("octo"));

        let (outcome, _) = run(&flow, &AtomicBool::new(false), "octo").await;

        assert_eq!(outcome, UpgradeOutcome::Denied);
    }

    #[tokio::test]
    async fn slow_down_lengthens_the_wait_from_then_on() {
        let flow = Scripted::new(
            vec![
                Ok(Grant::SlowDown {
                    interval_ms: 10_000,
                }),
                Ok(Grant::Denied),
            ],
            Ok("octo"),
        );

        let (_, waits) = run(&flow, &AtomicBool::new(false), "octo").await;

        assert_eq!(waits, [5_000, 10_000]);
    }

    #[tokio::test]
    async fn a_poll_that_fails_says_why() {
        let flow = Scripted::new(
            vec![Err(AuthError::Refused("the device flow is off".into()))],
            Ok("octo"),
        );

        let (outcome, _) = run(&flow, &AtomicBool::new(false), "octo").await;

        assert!(
            matches!(&outcome, UpgradeOutcome::Failed(m) if m.contains("device flow is off")),
            "{outcome:?}"
        );
    }

    #[test]
    fn sign_in_asks_for_the_usual_scopes_and_the_copy_adds_read_project() {
        assert_eq!(super::super::SCOPES, "repo read:org");
        assert_eq!(
            super::super::scopes_with_project_read(),
            "repo read:org read:project"
        );
    }

    #[test]
    fn the_account_that_approved_is_read_from_the_viewer_answer() {
        assert_eq!(
            super::super::parse_viewer_login(r#"{"data":{"viewer":{"login":"octo"}}}"#).unwrap(),
            "octo"
        );
        let bad = super::super::parse_viewer_login(r#"{"errors":[{"message":"Bad credentials"}]}"#);
        assert!(matches!(bad, Err(AuthError::Unexpected(_))), "{bad:?}");
    }
}
