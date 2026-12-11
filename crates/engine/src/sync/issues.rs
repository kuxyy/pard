//! The issues Reader: REST list with `since` and ETag (architecture.md › Sync).
//!
//! Covers title, body, state and labels. It does not see Project fields or links: changing them
//! does not move the issue's `updated_at` (API proof, part 1); other Readers cover them.
//!
//! - First read: no cursor, so every issue, page by page.
//! - Then: `since` = the latest `updated_at` listed, pull requests included. GitHub's `since` is
//!   inclusive, so the newest issue comes back once more; the Replica ignores a copy that is not
//!   newer, so it makes no event.
//! - `since` and the ETag kept (the last page's, sent back as `If-None-Match`) follow
//!   `sync::Listing`, shared with the comments Reader. Once `since` stops moving, every read is a
//!   free `304`.

use crate::db::Writer;
use crate::github::{Conditional, Github, ISSUES_PER_PAGE, IssuesQuery};
#[cfg(test)]
use crate::model::RemoteIssue;
use crate::model::RepoRef;
use crate::replica::{self, Cursor};

use super::{Listing, OnPage, Read, SoFar, SyncError};

pub(crate) const READER: &str = "issues";

/// Reads one repository's issues that changed since the last read. `on_page` hears after each
/// page.
pub(crate) async fn read(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let cursor = replica::load_cursor(cache, READER, repo.full_name())?;
    let mut result = Read::default();
    let mut listing = Listing::new(cursor.since.clone());
    let mut last_etag;
    // The page the kept ETag belongs to is asked first; if it changed, the read starts over
    // from page 1.
    let mut resume = cursor
        .etag
        .clone()
        .map(|e| (cursor.etag_page.unwrap_or(1), e));
    let mut page = resume.as_ref().map_or(1, |(p, _)| *p);
    let mut so_far = SoFar::default();
    loop {
        let answer = github
            .list_issues(IssuesQuery {
                repo: repo.clone(),
                since: cursor.since.clone(),
                page,
                etag: resume.as_ref().map(|(_, e)| e.clone()),
            })
            .await?;
        result.usage = result.usage.plus(answer.usage);
        let (issues_page, etag) = match answer.value {
            Conditional::NotModified => return Ok(result),
            Conditional::Modified { value, etag } => (value, etag),
        };
        if resume.take().is_some_and(|_| page > 1) {
            page = 1;
            continue;
        }
        last_etag = etag;
        let has_next = issues_page.has_next;
        listing.page(
            &issues_page.listed,
            issues_page.newest,
            has_next,
            ISSUES_PER_PAGE,
        );
        so_far.page(issues_page.issues.len(), issues_page.last_page, has_next);
        result
            .changed
            .extend(replica::apply_issues(cache, issues_page.issues)?);
        on_page(so_far);
        if !has_next {
            break;
        }
        page += 1;
    }
    let etag_page = listing.etag_page();
    let next = Cursor {
        since: listing.next_since(),
        etag: last_etag.filter(|_| etag_page.is_some()),
        etag_page: etag_page.filter(|&p| p > 1),
    };
    replica::save_cursor(cache, READER, repo.full_name(), next)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Storage;
    use crate::github::FakeGithub;
    use crate::github::Usage;
    use crate::github::fake::scenario::{at, issue, repo};
    use crate::replica::Changed;

    fn issue_count(storage: &Storage) -> i64 {
        storage
            .cache
            .call(|c| c.query_row("SELECT count(*) FROM issue", [], |r| r.get(0)))
            .unwrap()
    }

    fn github_with(issues: u64) -> FakeGithub {
        let github = FakeGithub::signed_in("octo");
        for n in 1..=issues {
            github.put_issue(issue(n, u32::try_from(n).unwrap()));
        }
        github
    }

    #[tokio::test]
    async fn the_first_read_pages_through_every_issue() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(250);

        let read = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();

        assert_eq!(read.changed.issues.len(), 250);
        assert_eq!(read.usage, Usage::rest(3), "three pages of 100");
        assert_eq!(issue_count(&storage), 250);
    }

    #[tokio::test]
    async fn with_nothing_new_a_read_settles_into_free_304s() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(5);
        read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();

        // `since` moved, so the newest issue comes back once, with no change and no event.
        let second = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        assert_eq!(
            second,
            Read {
                changed: Changed::default(),
                usage: Usage::rest(1)
            }
        );

        for _ in 0..3 {
            let steady = read(&github, &storage.cache, &repo(), &|_| {})
                .await
                .unwrap();
            assert_eq!(steady, Read::default(), "a 304 costs nothing");
        }
    }

    #[tokio::test]
    async fn an_edit_on_github_brings_only_that_issue() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(5);
        read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();

        let mut edited = issue(3, 60);
        edited.title = "Renamed".into();
        github.put_issue(edited);
        let after = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();

        assert_eq!(after.changed.issues, ["I_3"]);
        assert_eq!(after.usage, Usage::rest(1));
        let title: String = storage
            .cache
            .call(|c| c.query_row("SELECT title FROM issue WHERE number = 3", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(title, "Renamed");
    }

    #[tokio::test]
    async fn a_rebuilt_cache_reads_everything_again() {
        let dir = tempfile::tempdir().unwrap();
        let github = github_with(120);
        {
            let storage = Storage::open(dir.path()).unwrap();
            read(&github, &storage.cache, &repo(), &|_| {})
                .await
                .unwrap();
        }
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(dir.path().join(format!("cache.db{suffix}")));
        }
        let storage = Storage::open(dir.path()).unwrap();

        let read = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();

        assert_eq!(read.changed.issues.len(), 120);
        assert_eq!(issue_count(&storage), 120);
    }

    async fn read_once(github: &FakeGithub, storage: &Storage) -> Read {
        read(github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap()
    }

    /// Pull request `number`, updated at `minute`. GitHub lists it with the issues.
    fn pull_request(number: u64, minute: u32) -> RemoteIssue {
        let mut p = issue(number, minute);
        p.node_id = format!("PR_{number}");
        p
    }

    /// Regression: pull requests were dropped before `since` moved, and page 1's ETag was kept
    /// although the page was full. After 100 pull requests updated since the last issue, page 1
    /// kept its ETag while the new issue landed behind it, and every later read was a `304`.
    #[tokio::test]
    async fn a_full_page_of_pull_requests_does_not_hide_a_new_issue() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        github.put_issue(issue(1, 1));
        for n in 2..=120 {
            github.put_pull_request(pull_request(n, u32::try_from(n).unwrap()));
        }
        let first = read_once(&github, &storage).await;
        assert_eq!(first.changed.issues, ["I_1"], "pull requests are left out");
        let cursor = replica::load_cursor(&storage.cache, READER, repo().full_name()).unwrap();
        assert_eq!(
            (cursor.since, cursor.etag),
            (Some(at(120)), None),
            "they still move `since`, and a read of two pages keeps no ETag"
        );

        github.put_issue(issue(121, 200));
        let after = read_once(&github, &storage).await;

        assert_eq!(after.changed.issues, ["I_121"]);
        assert_eq!(after.usage, Usage::rest(1));
    }

    /// Regression: 100 issues updated in the same second fill page 1 at every `since` from that
    /// second, so its ETag never changes while new issues land on page 2. Such a page is read
    /// again each time instead, at one request: `since` is inclusive, so nothing is skipped.
    #[tokio::test]
    async fn a_full_page_updated_in_one_second_does_not_hide_the_issue_behind_it() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        for n in 1..=100 {
            github.put_issue(issue(n, 10));
        }
        read_once(&github, &storage).await;
        assert_eq!(
            read_once(&github, &storage).await,
            Read {
                changed: Changed::default(),
                usage: Usage::rest(1)
            },
            "the full page is read again, with no event"
        );

        github.put_issue(issue(101, 20));
        let after = read_once(&github, &storage).await;

        assert_eq!(after.changed.issues, ["I_101"]);
        assert_eq!(after.usage, Usage::rest(2), "page 1, then page 2");
        read_once(&github, &storage).await;
        assert_eq!(
            read_once(&github, &storage).await,
            Read::default(),
            "once `since` moves on, the reads settle into free 304s"
        );
    }

    /// 150 issues updated in one second hold `since` there, so every read lists two pages. The
    /// last page has room left, so its ETag is kept and the reads settle into free `304`s. Any
    /// change lands on that page; the read then starts over from page 1.
    #[tokio::test]
    async fn a_list_held_in_one_second_settles_into_free_304s_on_its_last_page() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        for n in 1..=150 {
            github.put_issue(issue(n, 10));
        }
        read_once(&github, &storage).await;
        assert_eq!(read_once(&github, &storage).await.usage, Usage::rest(2));
        let cursor = replica::load_cursor(&storage.cache, READER, repo().full_name()).unwrap();
        assert_eq!(cursor.etag_page, Some(2));
        assert_eq!(read_once(&github, &storage).await, Read::default());

        let mut edited = issue(5, 20);
        edited.title = "Edited".into();
        github.put_issue(edited);
        let after = read_once(&github, &storage).await;

        assert_eq!(after.changed.issues, ["I_5"]);
        assert_eq!(
            after.usage,
            Usage::rest(3),
            "page 2 changed, then pages 1 and 2 again"
        );
    }

    /// Pages are numbered over a list sorted by `updated_at`. An issue edited on a page already
    /// read moves to the end, the rest shift back by one, and the issue that opened the next page
    /// lands on the page already read: this read misses it. The edited issue shows up twice, so
    /// `since` stays at the newest issue of the page it was first on, and the next read gets the
    /// missed one.
    #[tokio::test]
    async fn an_issue_edited_during_a_read_does_not_hide_the_one_it_shifts() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(250);

        let first = read(&github, &storage.cache, &repo(), &|so_far| {
            if so_far.pages == 1 {
                let mut edited = issue(50, 300);
                edited.title = "Edited during the read".into();
                github.put_issue(edited);
            }
        })
        .await
        .unwrap();

        assert!(
            !first.changed.issues.contains(&"I_101".to_string()),
            "the shift hides issue 101 from this read"
        );
        let cursor = replica::load_cursor(&storage.cache, READER, repo().full_name()).unwrap();
        assert_eq!(cursor.since, Some(at(100)), "page 1's newest, not 300");

        let after = read_once(&github, &storage).await;

        assert!(after.changed.issues.contains(&"I_101".to_string()));
        assert_eq!(issue_count(&storage), 250);
    }

    #[tokio::test]
    async fn an_unknown_repository_fails_without_touching_the_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");

        let error = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            SyncError::Github(crate::github::GithubError::NotFound(_))
        ));
        let cursor = replica::load_cursor(&storage.cache, READER, repo().full_name()).unwrap();
        assert_eq!(cursor, Cursor::default());
    }
}
