//! The issues Reader: REST list with `since` and ETag (architecture.md › Sync).
//!
//! Covers title, body, state and labels. It does not see Project fields or links: changing them
//! does not move the issue's `updated_at` (API proof, part 1); other Readers cover them.
//!
//! - First read: no cursor, so every issue, page by page.
//! - Then: `since` = the latest `updated_at` seen. GitHub's `since` is inclusive, so the newest
//!   issue comes back once more; the Replica ignores a copy that is not newer, so it makes no event.
//! - The ETag of the first page is sent back as `If-None-Match`. Once `since` stops moving, every
//!   read is a free `304`.

use crate::db::Writer;
use crate::github::{Conditional, Github, IssuesQuery};
use crate::model::RepoRef;
use crate::replica::{self, Cursor};

use super::{OnPage, Read, SoFar, SyncError};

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
    let mut latest = cursor.since.clone();
    let mut first_etag = None;
    let mut page = 1;
    let mut so_far = SoFar::default();
    loop {
        let answer = github
            .list_issues(IssuesQuery {
                repo: repo.clone(),
                since: cursor.since.clone(),
                page,
                etag: if page == 1 { cursor.etag.clone() } else { None },
            })
            .await?;
        result.usage = result.usage.plus(answer.usage);
        let (issues_page, etag) = match answer.value {
            Conditional::NotModified => return Ok(result),
            Conditional::Modified { value, etag } => (value, etag),
        };
        if page == 1 {
            first_etag = etag;
        }
        if let Some(newest) = issues_page.issues.iter().map(|i| &i.updated_at).max()
            && latest.as_ref().is_none_or(|l| newest > l)
        {
            latest = Some(newest.clone());
        }
        let has_next = issues_page.has_next;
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
    let next = Cursor {
        since: latest,
        etag: first_etag,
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
    use crate::github::fake::scenario::{issue, repo};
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
