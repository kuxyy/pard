//! An in-memory GitHub for tests and the simulated day. No network, no real rate limit:
//! it charges each call what GitHub would and keeps the total.

use std::sync::Mutex;

use super::{BoxFuture, Github, GithubError, Metered, Usage, Viewer};

#[derive(Debug, Default)]
pub struct FakeGithub {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    viewer: Option<Viewer>,
    calls: Vec<(&'static str, Usage)>,
}

impl FakeGithub {
    /// A GitHub where the token belongs to `login`.
    pub fn signed_in(login: &str) -> FakeGithub {
        let fake = FakeGithub::default();
        fake.lock().viewer = Some(Viewer {
            login: login.to_string(),
        });
        fake
    }

    /// Everything spent so far.
    pub fn spent(&self) -> Usage {
        self.lock()
            .calls
            .iter()
            .fold(Usage::NONE, |total, (_, usage)| total.plus(*usage))
    }

    /// The calls made so far, in order, by name.
    pub fn calls(&self) -> Vec<&'static str> {
        self.lock().calls.iter().map(|(name, _)| *name).collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // A panic inside a fake call poisons the lock; the state is still usable for the test.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn charge(&self, name: &'static str, usage: Usage) {
        self.lock().calls.push((name, usage));
    }
}

impl Github for FakeGithub {
    fn viewer(&self) -> BoxFuture<'_, Result<Metered<Viewer>, GithubError>> {
        Box::pin(async move {
            let viewer = self.lock().viewer.clone();
            match viewer {
                Some(value) => {
                    let usage = Usage::graphql(1);
                    self.charge("viewer", usage);
                    Ok(Metered { value, usage })
                }
                // A refused token is not charged to the user's limit.
                None => {
                    self.charge("viewer", Usage::NONE);
                    Err(GithubError::Unauthorized)
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn viewer_returns_the_login_and_costs_one_point() {
        let github = FakeGithub::signed_in("octo");
        let viewer = github.viewer().await.unwrap();
        assert_eq!(viewer.value.login, "octo");
        assert_eq!(viewer.usage, Usage::graphql(1));
    }

    #[tokio::test]
    async fn spent_adds_up_every_call() {
        let github = FakeGithub::signed_in("octo");
        for _ in 0..3 {
            github.viewer().await.unwrap();
        }
        assert_eq!(github.spent(), Usage::graphql(3));
        assert_eq!(github.calls(), ["viewer", "viewer", "viewer"]);
    }

    #[tokio::test]
    async fn without_a_valid_token_the_call_is_refused_and_free() {
        let github = FakeGithub::default();
        assert_eq!(
            github.viewer().await.unwrap_err(),
            GithubError::Unauthorized
        );
        assert_eq!(github.spent(), Usage::NONE);
        assert_eq!(github.calls(), ["viewer"]);
    }

    #[tokio::test]
    async fn works_behind_dyn_github() {
        let github: std::sync::Arc<dyn Github> = std::sync::Arc::new(FakeGithub::signed_in("octo"));
        assert_eq!(github.viewer().await.unwrap().value.login, "octo");
    }
}
