//! An in-memory GitHub for tests and the simulated day. No network, no real rate limit:
//! it charges each call what GitHub would and keeps the total.

use std::collections::BTreeMap;
use std::sync::Mutex;

use super::{
    BoxFuture, Conditional, Github, GithubError, ISSUES_PER_PAGE, IssuesPage, IssuesQuery, Metered,
    Usage, Viewer,
};
use crate::model::{RemoteIssue, RepoRef};

#[derive(Debug, Default)]
pub struct FakeGithub {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    viewer: Option<Viewer>,
    calls: Vec<(&'static str, Usage)>,
    repos: BTreeMap<RepoRef, Repo>,
}

#[derive(Debug, Default)]
struct Repo {
    issues: BTreeMap<u64, RemoteIssue>,
    /// Bumped on every change, so an ETag from before the change no longer matches.
    version: u64,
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

    /// Creates or replaces an issue, as if someone edited it on GitHub.
    pub fn put_issue(&self, issue: RemoteIssue) {
        let mut state = self.lock();
        let repo = state.repos.entry(issue.repo.clone()).or_default();
        repo.issues.insert(issue.number, issue);
        repo.version += 1;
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

fn etag(version: u64, query: &IssuesQuery) -> String {
    format!(
        "\"{version}:{}:{}\"",
        query.since.as_deref().unwrap_or(""),
        query.page
    )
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

    fn list_issues(
        &self,
        query: IssuesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<IssuesPage>>, GithubError>> {
        Box::pin(async move {
            let answer = {
                let state = self.lock();
                state.repos.get(&query.repo).map(|repo| {
                    let current = etag(repo.version, &query);
                    if query.etag.as_deref() == Some(current.as_str()) {
                        return Conditional::NotModified;
                    }
                    let mut matching: Vec<&RemoteIssue> = repo
                        .issues
                        .values()
                        .filter(|i| {
                            query
                                .since
                                .as_deref()
                                .is_none_or(|s| i.updated_at.as_str() >= s)
                        })
                        .collect();
                    matching
                        .sort_by(|a, b| (&a.updated_at, a.number).cmp(&(&b.updated_at, b.number)));
                    let page = usize::try_from(query.page.max(1) - 1).unwrap_or(usize::MAX);
                    let start = page.saturating_mul(ISSUES_PER_PAGE);
                    let issues: Vec<RemoteIssue> = matching
                        .iter()
                        .skip(start)
                        .take(ISSUES_PER_PAGE)
                        .map(|i| (*i).clone())
                        .collect();
                    let has_next = matching.len() > start.saturating_add(ISSUES_PER_PAGE);
                    Conditional::Modified {
                        value: IssuesPage { issues, has_next },
                        etag: Some(current),
                    }
                })
            };
            match answer {
                // GitHub answers 404 for a repository the token cannot see; it still counts.
                None => {
                    self.charge("list_issues", Usage::rest(1));
                    Err(GithubError::NotFound(query.repo.full_name()))
                }
                Some(Conditional::NotModified) => {
                    self.charge("list_issues", Usage::NONE);
                    Ok(Metered {
                        value: Conditional::NotModified,
                        usage: Usage::NONE,
                    })
                }
                Some(modified) => {
                    let usage = Usage::rest(1);
                    self.charge("list_issues", usage);
                    Ok(Metered {
                        value: modified,
                        usage,
                    })
                }
            }
        })
    }
}

/// Builders for test scenarios.
#[cfg(test)]
pub(crate) mod scenario {
    use crate::model::{IssueState, RemoteIssue, RepoRef};

    pub(crate) fn repo() -> RepoRef {
        RepoRef::new("kuxyy", "pard")
    }

    /// Issue `number`, updated `minute` minutes after 2026-12-09 00:00 UTC.
    pub(crate) fn issue(number: u64, minute: u32) -> RemoteIssue {
        RemoteIssue {
            node_id: format!("I_{number}"),
            repo: repo(),
            number,
            title: format!("Issue {number}"),
            body: String::new(),
            state: IssueState::Open,
            labels: vec![],
            updated_at: at(minute),
        }
    }

    pub(crate) fn at(minute: u32) -> String {
        format!("2026-12-09T{:02}:{:02}:00Z", minute / 60, minute % 60)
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

    fn query(since: Option<&str>, page: u32, etag: Option<String>) -> IssuesQuery {
        IssuesQuery {
            repo: scenario::repo(),
            since: since.map(str::to_string),
            page,
            etag,
        }
    }

    fn modified(answer: Conditional<IssuesPage>) -> (IssuesPage, Option<String>) {
        match answer {
            Conditional::Modified { value, etag } => (value, etag),
            Conditional::NotModified => panic!("expected a page"),
        }
    }

    #[tokio::test]
    async fn list_issues_pages_oldest_update_first_and_filters_by_since() {
        let github = FakeGithub::signed_in("octo");
        for n in 1..=150 {
            github.put_issue(scenario::issue(n, 200 - u32::try_from(n).unwrap()));
        }
        let first = github.list_issues(query(None, 1, None)).await.unwrap();
        let (page, _) = modified(first.value);
        assert_eq!(page.issues.len(), 100);
        assert!(page.has_next);
        assert_eq!(page.issues[0].number, 150, "oldest update first");
        assert_eq!(first.usage, Usage::rest(1));

        let (page, _) = modified(
            github
                .list_issues(query(None, 2, None))
                .await
                .unwrap()
                .value,
        );
        assert_eq!((page.issues.len(), page.has_next), (50, false));

        let since = scenario::at(195);
        let (page, _) = modified(
            github
                .list_issues(query(Some(&since), 1, None))
                .await
                .unwrap()
                .value,
        );
        let numbers: Vec<u64> = page.issues.iter().map(|i| i.number).collect();
        assert_eq!(numbers, [5, 4, 3, 2, 1], "since is inclusive");
    }

    #[tokio::test]
    async fn a_matching_etag_is_free_until_something_changes() {
        let github = FakeGithub::signed_in("octo");
        github.put_issue(scenario::issue(1, 0));
        let (_, etag) = modified(
            github
                .list_issues(query(None, 1, None))
                .await
                .unwrap()
                .value,
        );

        let again = github
            .list_issues(query(None, 1, etag.clone()))
            .await
            .unwrap();
        assert_eq!(again.value, Conditional::NotModified);
        assert_eq!(again.usage, Usage::NONE);

        github.put_issue(scenario::issue(1, 5));
        let after = github.list_issues(query(None, 1, etag)).await.unwrap();
        assert!(matches!(after.value, Conditional::Modified { .. }));
        assert_eq!(github.spent(), Usage::rest(2));
    }

    #[tokio::test]
    async fn an_unknown_repository_is_not_found() {
        let github = FakeGithub::signed_in("octo");
        let error = github.list_issues(query(None, 1, None)).await.unwrap_err();
        assert_eq!(error, GithubError::NotFound("kuxyy/pard".into()));
    }

    #[tokio::test]
    async fn works_behind_dyn_github() {
        let github: std::sync::Arc<dyn Github> = std::sync::Arc::new(FakeGithub::signed_in("octo"));
        assert_eq!(github.viewer().await.unwrap().value.login, "octo");
    }
}
