//! The links Reader: sub-issues and dependencies of open issues (architecture.md › Sync).
//!
//! Linking moves no date on GitHub (API proof, part 1), so there is no `since`: every read pages
//! through all open issues, on a long interval. A closed issue keeps the links it had when it
//! closed.
//!
//! One read covers every chosen repository in aliased GraphQL queries (Issue #31 Proof C):
//! GitHub charges `ceil(sum(first) / 50)` points per query, whatever the number of
//! repositories, so each repository asks for as many issues as the cache says it has open. A
//! repository with no open issue in the cache, once the issues Reader has read it in full,
//! costs nothing. Before that first full issues read the cache says nothing, so a full page is
//! asked for. An issue opened since the issues read comes on a follow-up page.

use crate::db::Writer;
use crate::github::{Github, GithubError, LINKS_ISSUES_PER_POINT, LINKS_PER_PAGE, LinksBatchItem};
use crate::model::RepoRef;
use crate::replica::{self, Cursor};

use super::{OnPage, PartialRead, Read, SoFar, SyncError, issues};

/// Links have no `since`; the cursor only records that a full read finished once.
pub(crate) const READER: &str = "links";

/// Open issues one batched query asks for at most, all repositories together: 2 points, as an
/// unbatched page of 100 cost, so no single query grows large or slow on GitHub.
const ISSUES_PER_QUERY: usize = LINKS_PER_PAGE;

/// A repository still to read, from `after`.
struct Pending {
    repo: RepoRef,
    after: Option<String>,
    /// Open issues the cache expects past `after`; `None` before the first full issues read.
    left: Option<usize>,
}

impl Pending {
    /// How many issues to ask for: the open issues the cache expects, a full page when it does
    /// not know, and when the cache fell behind (an issue opened since the issues read) as many
    /// as one point reads.
    fn first(&self) -> usize {
        match self.left {
            None => LINKS_PER_PAGE,
            Some(0) => LINKS_ISSUES_PER_POINT as usize,
            Some(left) => left.min(LINKS_PER_PAGE),
        }
    }
}

/// Reads the links of every open issue of `repos`, batched across repositories. `on_page`
/// hears after each query. A repository that fails alone (gone, hidden) does not stop the
/// others: the read then fails with its error, keeping what the others spent and changed.
pub(crate) async fn read(
    github: &dyn Github,
    cache: &Writer,
    repos: &[RepoRef],
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let mut result = Read::default();
    let failure = match read_into(github, cache, repos, on_page, &mut result).await {
        Ok(None) => return Ok(result),
        Ok(Some(error)) => SyncError::Github(error),
        Err(error) => error,
    };
    if result.usage == crate::github::Usage::NONE && result.changed.is_empty() {
        return Err(failure);
    }
    result.changed.dedup();
    Err(SyncError::Partial(Box::new(PartialRead {
        error: failure,
        read: result,
        poll_interval_secs: None,
    })))
}

/// The read itself, adding to `result` as it goes. Answers the first error of a repository that
/// failed alone; the others were read in full.
async fn read_into(
    github: &dyn Github,
    cache: &Writer,
    repos: &[RepoRef],
    on_page: OnPage<'_>,
    result: &mut Read,
) -> Result<Option<GithubError>, SyncError> {
    // Sorted and without duplicates, so the batches are the same from one read to the next.
    let mut repos = repos.to_vec();
    repos.sort();
    repos.dedup();
    let mut pending = Vec::new();
    for repo in repos {
        // The issues Reader runs first in every round, so its count is fresh.
        let left = if replica::has_cursor(cache, issues::READER, repo.full_name())? {
            Some(replica::open_issue_count(cache, repo.full_name())?)
        } else {
            None
        };
        if left == Some(0) {
            replica::save_cursor(cache, READER, repo.full_name(), Cursor::default())?;
            continue;
        }
        pending.push(Pending {
            repo,
            after: None,
            left,
        });
    }
    let mut failure = None;
    let mut so_far = SoFar::default();
    while !pending.is_empty() {
        let batch = take_batch(&mut pending);
        let queries = batch
            .iter()
            .map(|p| LinksBatchItem {
                repo: p.repo.clone(),
                first: u32::try_from(p.first()).unwrap_or(u32::MAX),
                after: p.after.clone(),
            })
            .collect();
        let answer = github.list_issue_links_batch(queries).await?;
        result.usage = result.usage.plus(answer.usage);
        let mut items = 0;
        for (asked, (_, page)) in batch.into_iter().zip(answer.value) {
            let page = match page {
                Ok(page) => page,
                Err(error) => {
                    failure.get_or_insert(error);
                    continue;
                }
            };
            let read = page.issues.len();
            items += read;
            result
                .changed
                .extend(replica::apply_links(cache, page.issues)?);
            match page.end_cursor {
                Some(next) => pending.push(Pending {
                    repo: asked.repo,
                    after: Some(next),
                    left: asked.left.map(|left| left.saturating_sub(read)),
                }),
                None => {
                    replica::save_cursor(cache, READER, asked.repo.full_name(), Cursor::default())?
                }
            }
        }
        so_far.page(items, None, !pending.is_empty());
        on_page(so_far);
    }
    Ok(failure)
}

/// Takes from `pending`, in order, every repository that still fits in one query of
/// [`ISSUES_PER_QUERY`] issues; the first one always goes, so each query asks for something.
fn take_batch(pending: &mut Vec<Pending>) -> Vec<Pending> {
    let mut batch = Vec::new();
    let mut total = 0;
    let mut rest = Vec::new();
    for p in pending.drain(..) {
        let first = p.first();
        if batch.is_empty() || total + first <= ISSUES_PER_QUERY {
            total += first;
            batch.push(p);
        } else {
            rest.push(p);
        }
    }
    *pending = rest;
    batch
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Storage;
    use crate::github::fake::scenario::{issue, links, repo};
    use crate::github::{FakeGithub, GithubError, LINKS_PAGE_POINTS, Usage};
    use crate::model::{IssueState, RemoteIssueLinks};

    #[tokio::test]
    async fn reads_every_open_issue_and_reports_only_changed_links() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        for n in 1..=150 {
            github.put_issue(issue(n, 0));
        }
        let mut closed = issue(151, 0);
        closed.state = IssueState::Closed;
        github.put_issue(closed);
        github.put_links(&repo(), links(1, &[2, 3], &[]));

        let first = read(&github, &storage.cache, &[repo()], &|_| {})
            .await
            .unwrap();
        assert_eq!(first.changed.links, ["I_1"]);
        assert_eq!(
            first.usage,
            Usage::graphql(2 * LINKS_PAGE_POINTS),
            "150 open issues, two full pages before the issues read; the closed one is not read"
        );

        github.put_links(&repo(), links(9, &[], &[1]));
        let second = read(&github, &storage.cache, &[repo()], &|_| {})
            .await
            .unwrap();
        assert_eq!(second.changed.links, ["I_9"]);

        let third = read(&github, &storage.cache, &[repo()], &|_| {})
            .await
            .unwrap();
        assert!(third.changed.is_empty());
    }

    fn links_calls(github: &FakeGithub) -> usize {
        github
            .calls()
            .into_iter()
            .filter(|name| *name == "list_issue_links_batch")
            .count()
    }

    /// Issue #31: a repository used only for PRs or Actions, or whose issues are all closed,
    /// spent 2 GraphQL points on every links read for nothing.
    #[tokio::test]
    async fn skips_a_repository_with_no_open_issue_and_resumes_when_one_opens() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        github.put_issue(issue(1, 0));
        github.put_links(&repo(), links(1, &[], &[]));

        issues::read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        let open = read(&github, &storage.cache, &[repo()], &|_| {})
            .await
            .unwrap();
        assert_eq!(open.usage, Usage::graphql(1), "one open issue: first: 1");
        assert_eq!(links_calls(&github), 1);

        let mut closed = issue(1, 5);
        closed.state = IssueState::Closed;
        github.put_issue(closed);
        issues::read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        let none_open = read(&github, &storage.cache, &[repo()], &|_| {})
            .await
            .unwrap();
        assert_eq!(none_open.usage, Usage::NONE, "every issue is closed");
        assert!(none_open.changed.is_empty());
        assert_eq!(links_calls(&github), 1, "no GraphQL call was made");
        assert!(replica::has_cursor(&storage.cache, READER, repo().full_name()).unwrap());

        github.put_issue(issue(2, 10));
        issues::read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        let reopened = read(&github, &storage.cache, &[repo()], &|_| {})
            .await
            .unwrap();
        assert_eq!(reopened.usage, Usage::graphql(1));
        assert_eq!(
            links_calls(&github),
            2,
            "an open issue arrived: links are read again"
        );
    }

    /// An empty cache before the first full issues read says nothing about open issues.
    #[tokio::test]
    async fn reads_links_until_the_issues_reader_finished_a_full_read() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        let mut closed = issue(1, 0);
        closed.state = IssueState::Closed;
        github.put_issue(closed);

        let before = read(&github, &storage.cache, &[repo()], &|_| {})
            .await
            .unwrap();
        assert_eq!(before.usage, Usage::graphql(LINKS_PAGE_POINTS));
        assert_eq!(links_calls(&github), 1);

        issues::read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        let after = read(&github, &storage.cache, &[repo()], &|_| {})
            .await
            .unwrap();
        assert_eq!(after.usage, Usage::NONE);
        assert_eq!(links_calls(&github), 1);
    }

    fn repo_n(r: usize) -> RepoRef {
        RepoRef::new("kuxyy", &format!("repo-{r}"))
    }

    /// Opens issues `numbers` in repository `r`.
    fn open_issues(github: &FakeGithub, r: usize, numbers: std::ops::RangeInclusive<u64>) {
        for n in numbers {
            let mut i = issue(n, 0);
            i.repo = repo_n(r);
            i.node_id = format!("I_{r}_{n}");
            github.put_issue(i);
        }
    }

    /// Issue `n` of repository `r` gets issue 1 as a sub-issue.
    fn link(github: &FakeGithub, r: usize, n: u64) {
        github.put_links(
            &repo_n(r),
            RemoteIssueLinks {
                node_id: format!("I_{r}_{n}"),
                sub_issues: vec![format!("I_{r}_1")],
                blocked_by: vec![],
            },
        );
    }

    async fn read_issues(github: &FakeGithub, storage: &Storage, repos: &[RepoRef]) {
        for repo in repos {
            issues::read(github, &storage.cache, repo, &|_| {})
                .await
                .unwrap();
        }
    }

    fn links_read(storage: &Storage, r: usize) -> bool {
        replica::has_cursor(&storage.cache, READER, repo_n(r).full_name()).unwrap()
    }

    /// What one links read of `repos` repositories of `open` open issues each costs, once the
    /// issues Reader has read them, and in how many calls.
    async fn one_read(repos: usize, open: u64) -> (Usage, usize) {
        let storage = Storage::open_in_memory().unwrap();
        let github = FakeGithub::signed_in("octo");
        for r in 0..repos {
            open_issues(&github, r, 1..=open);
            link(&github, r, 2);
        }
        let chosen: Vec<RepoRef> = (0..repos).map(repo_n).collect();
        read_issues(&github, &storage, &chosen).await;
        let read = read(&github, &storage.cache, &chosen, &|_| {})
            .await
            .unwrap();
        assert_eq!(read.changed.links.len(), repos, "every repository's link");
        assert!((0..repos).all(|r| links_read(&storage, r)));
        (read.usage, links_calls(&github))
    }

    /// Issue #31 Proof C: GitHub charges an aliased query `ceil(sum(first) / 50)` points. Ten
    /// repositories of 20 open issues: two queries of 100 issues, 2 points each. Unbatched,
    /// each repository cost 2 points (120 an hour while focused); batched, 24.
    #[tokio::test]
    async fn ten_repositories_of_twenty_open_issues_cost_four_points_a_read() {
        assert_eq!(one_read(10, 20).await, (Usage::graphql(4), 2));
    }

    #[tokio::test]
    async fn ten_repositories_of_five_open_issues_cost_one_point_a_read() {
        assert_eq!(one_read(10, 5).await, (Usage::graphql(1), 1));
    }

    /// A repository with no open issue is left out of the query; one whose issue opened after
    /// the issues read gets it on a follow-up page, as many issues as one point reads.
    #[tokio::test]
    async fn an_issue_opened_since_the_issues_read_comes_on_a_follow_up_page() {
        let storage = Storage::open_in_memory().unwrap();
        let github = FakeGithub::signed_in("octo");
        let mut closed = issue(1, 0);
        closed.repo = repo_n(0);
        closed.node_id = "I_0_1".into();
        closed.state = IssueState::Closed;
        github.put_issue(closed);
        open_issues(&github, 1, 1..=20);
        read_issues(&github, &storage, &[repo_n(0), repo_n(1)]).await;
        open_issues(&github, 1, 21..=21);
        link(&github, 1, 21);

        let read = read(&github, &storage.cache, &[repo_n(0), repo_n(1)], &|_| {})
            .await
            .unwrap();
        assert_eq!(read.changed.links, ["I_1_21"]);
        assert_eq!(
            read.usage,
            Usage::graphql(1 + 1),
            "first: 20 for the 20 the cache knows, then first: 50; repo-0 asks for nothing"
        );
        assert_eq!(links_calls(&github), 2);
        assert!(links_read(&storage, 0) && links_read(&storage, 1));
    }

    #[tokio::test]
    async fn a_repository_over_a_hundred_open_issues_pages_across_queries() {
        let storage = Storage::open_in_memory().unwrap();
        let github = FakeGithub::signed_in("octo");
        open_issues(&github, 0, 1..=250);
        link(&github, 0, 250);
        open_issues(&github, 1, 1..=10);
        link(&github, 1, 10);
        read_issues(&github, &storage, &[repo_n(0), repo_n(1)]).await;

        let pages = std::sync::Mutex::new(Vec::new());
        let read = read(
            &github,
            &storage.cache,
            &[repo_n(1), repo_n(0)],
            &|so_far| {
                pages.lock().unwrap().push(so_far);
            },
        )
        .await
        .unwrap();
        let mut changed = read.changed.links.clone();
        changed.sort();
        assert_eq!(changed, ["I_0_250", "I_1_10"]);
        assert_eq!(
            read.usage,
            Usage::graphql(2 + 1 + 2 + 1),
            "repo-0's 100, repo-1's 10, repo-0's next 100, then its last 50"
        );
        let pages = pages.into_inner().unwrap();
        assert_eq!(pages.len(), 4);
        let last = pages[3];
        assert_eq!(
            (last.pages, last.pages_total, last.items),
            (4, Some(4), 260)
        );
        assert!(links_read(&storage, 0) && links_read(&storage, 1));
    }

    /// A gone repository fails its own alias; the others in the same query are read and kept.
    #[tokio::test]
    async fn a_gone_repository_fails_alone_and_the_others_are_read() {
        let storage = Storage::open_in_memory().unwrap();
        let github = FakeGithub::signed_in("octo");
        open_issues(&github, 1, 1..=20);
        link(&github, 1, 5);
        read_issues(&github, &storage, &[repo_n(1)]).await;
        let gone = GithubError::NotFound(repo_n(0).full_name());
        github.fail_reads_of(&repo_n(0), Some(gone.clone()));

        let Err(SyncError::Partial(partial)) =
            read(&github, &storage.cache, &[repo_n(0), repo_n(1)], &|_| {}).await
        else {
            panic!("the read should fail part way");
        };
        assert!(matches!(&partial.error, SyncError::Github(e) if *e == gone));
        assert_eq!(partial.read.changed.links, ["I_1_5"]);
        assert_eq!(
            partial.read.usage,
            Usage::graphql(2 + 1),
            "repo-0, never read by the issues Reader, asks for 100; repo-1 for its 20"
        );
        assert!(!links_read(&storage, 0));
        assert!(links_read(&storage, 1));
    }

    /// A rate limit fails the whole query, as on GitHub: nothing is spent or kept.
    #[tokio::test]
    async fn a_rate_limit_fails_the_whole_read() {
        let storage = Storage::open_in_memory().unwrap();
        let github = FakeGithub::signed_in("octo");
        open_issues(&github, 1, 1..=20);
        let limited = GithubError::RateLimited {
            retry_after_secs: Some(60),
            reset_at: None,
        };
        github.fail_reads_of(&repo_n(0), Some(limited.clone()));

        let result = read(&github, &storage.cache, &[repo_n(0), repo_n(1)], &|_| {}).await;
        assert!(matches!(result, Err(SyncError::Github(e)) if e == limited));
        assert!(!links_read(&storage, 1));
    }
}
