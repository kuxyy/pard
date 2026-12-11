//! The comments Reader: one REST list per repository with `since` and ETag (architecture.md ›
//! Sync).
//!
//! `GET /repos/{owner}/{repo}/issues/comments?sort=updated&direction=asc&since=…` lists every
//! issue comment of the repository, so one read covers all its issues: 1 request per 100
//! comments the first time, then 1 request per read while comments move, and a free `304` once
//! they stop. Reading per issue would cost 1 request per issue on the first read and could not
//! tell which issues to read again (an edited comment does not move its issue's `updated_at`).
//!
//! - First read: no cursor, so every comment, page by page.
//! - Then: `since` = the latest `updated_at` listed, inclusive, so the newest comment comes back
//!   once more; the Replica ignores a copy that is not newer, so it makes no event. Comments on
//!   pull requests are left out but still move `since`, or a run of them would be listed again on
//!   every read.
//! - The first page's ETag is sent back as `If-None-Match` only when the last read fit in that
//!   page with room left. GitHub's ETag covers the page's content only: a full page keeps it when
//!   a comment lands on the page behind it, and a `304` would then hide that comment for good.
//!   The Project items Reader follows the same rule.
//!
//! Known gap: a deleted comment leaves no trace in the list, so it stays in the cache until the
//! cache is rebuilt.

use crate::db::Writer;
use crate::github::{COMMENTS_PER_PAGE, CommentsQuery, Conditional, Github};
use crate::model::RepoRef;
use crate::replica::{self, Cursor};

use super::{OnPage, Read, SoFar, SyncError};

pub(crate) const READER: &str = "comments";

/// Reads one repository's comments that changed since the last read. `on_page` hears after each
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
    let mut kept_etag;
    let mut page = 1;
    let mut so_far = SoFar::default();
    loop {
        let answer = github
            .list_issue_comments(CommentsQuery {
                repo: repo.clone(),
                since: cursor.since.clone(),
                page,
                etag: if page == 1 { cursor.etag.clone() } else { None },
            })
            .await?;
        result.usage = result.usage.plus(answer.usage);
        let (comments_page, etag) = match answer.value {
            Conditional::NotModified => return Ok(result),
            Conditional::Modified { value, etag } => (value, etag),
        };
        let has_next = comments_page.has_next;
        let fits_one_page = page == 1 && !has_next && comments_page.listed < COMMENTS_PER_PAGE;
        kept_etag = etag.filter(|_| fits_one_page);
        if let Some(newest) = comments_page.newest
            && latest.as_ref().is_none_or(|l| &newest > l)
        {
            latest = Some(newest);
        }
        so_far.page(
            comments_page.comments.len(),
            comments_page.last_page,
            has_next,
        );
        result
            .changed
            .extend(replica::apply_comments(cache, comments_page.comments)?);
        on_page(so_far);
        if !has_next {
            break;
        }
        page += 1;
    }
    let next = Cursor {
        since: latest,
        etag: kept_etag,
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
    use crate::github::fake::scenario::{at, comment, repo};
    use crate::replica::Changed;

    fn bodies(storage: &Storage) -> Vec<(String, String)> {
        storage
            .cache
            .call(|c| {
                let mut stmt =
                    c.prepare("SELECT node_id, body FROM comment ORDER BY database_id")?;
                stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect()
            })
            .unwrap()
    }

    /// `count` comments spread over issues 1 to 10, written one minute apart.
    fn github_with(count: u64) -> FakeGithub {
        let github = FakeGithub::signed_in("octo");
        github.put_repo(repo());
        for id in 1..=count {
            github.put_comment(comment(id, id % 10 + 1, u32::try_from(id).unwrap()));
        }
        github
    }

    async fn read_once(github: &FakeGithub, storage: &Storage) -> Read {
        read(github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_first_read_pages_through_every_comment_of_the_repository() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(250);
        let pages = std::sync::Mutex::new(Vec::new());

        let first = read(&github, &storage.cache, &repo(), &|so_far| {
            pages.lock().unwrap().push(so_far);
        })
        .await
        .unwrap();

        assert_eq!(first.changed.comments.len(), 250);
        assert_eq!(
            first.usage,
            Usage::rest(3),
            "three pages of 100, for every issue"
        );
        assert_eq!(bodies(&storage).len(), 250);
        let pages = pages.into_inner().unwrap();
        assert_eq!(
            pages
                .iter()
                .map(|p| (p.pages, p.pages_total, p.items))
                .collect::<Vec<_>>(),
            [(1, Some(3), 100), (2, Some(3), 200), (3, Some(3), 250)],
            "the total is known from the first page"
        );
        assert!(
            replica::has_cursor(&storage.cache, READER, repo().full_name()).unwrap(),
            "the cursor is saved once the read ends"
        );
    }

    #[tokio::test]
    async fn the_next_read_asks_only_for_what_changed_since() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(150);
        read_once(&github, &storage).await;

        github.put_comment(comment(151, 4, 200));
        let after = read_once(&github, &storage).await;

        assert_eq!(after.changed.comments, ["IC_151"]);
        assert_eq!(after.usage, Usage::rest(1), "one page, not two");
        let cursor = replica::load_cursor(&storage.cache, READER, repo().full_name()).unwrap();
        assert_eq!(cursor.since, Some(at(200)));
    }

    #[tokio::test]
    async fn with_nothing_new_a_read_settles_into_free_304s() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(5);
        read_once(&github, &storage).await;

        // `since` moved, so the newest comment comes back once, with no change and no event.
        let second = read_once(&github, &storage).await;
        assert_eq!(
            second,
            Read {
                changed: Changed::default(),
                usage: Usage::rest(1)
            }
        );
        for _ in 0..3 {
            assert_eq!(
                read_once(&github, &storage).await,
                Read::default(),
                "a 304 costs nothing"
            );
        }
        assert_eq!(github.spent(), Usage::rest(2));
    }

    #[tokio::test]
    async fn a_comment_edited_later_is_updated_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(5);
        read_once(&github, &storage).await;
        read_once(&github, &storage).await;

        let mut edited = comment(2, 3, 2);
        edited.body = "Edited on GitHub".into();
        edited.updated_at = at(90);
        github.put_comment(edited);
        let after = read_once(&github, &storage).await;

        assert_eq!(after.changed.comments, ["IC_2"]);
        let stored = bodies(&storage);
        assert_eq!(stored.len(), 5, "replaced, not added");
        assert_eq!(
            stored[1],
            ("IC_2".to_string(), "Edited on GitHub".to_string())
        );
    }

    /// A comment on pull request 900, at `minute`. GitHub lists it with the issue comments.
    fn pull_request_comment(id: u64, minute: u32) -> crate::model::Comment {
        let mut c = comment(id, 900, minute);
        c.node_id = format!("PRC_{id}");
        c
    }

    /// Regression: a full first page of pull request comments left `since` where it was and kept
    /// the page's ETag. The new issue comment landed on page 2, page 1 kept its ETag, and every
    /// later read was a `304`: the repository's comments were never read again.
    #[tokio::test]
    async fn a_full_page_of_pull_request_comments_does_not_hide_a_new_issue_comment() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        github.put_repo(repo());
        for id in 1..=100 {
            github.put_pull_request_comment(pull_request_comment(id, u32::try_from(id).unwrap()));
        }
        let first = read_once(&github, &storage).await;
        assert!(
            first.changed.is_empty(),
            "pull request comments are left out"
        );
        let cursor = replica::load_cursor(&storage.cache, READER, repo().full_name()).unwrap();
        assert_eq!(
            (cursor.since, cursor.etag),
            (Some(at(100)), None),
            "they still move `since`, and a full page keeps no ETag"
        );

        github.put_comment(comment(101, 4, 200));
        let after = read_once(&github, &storage).await;

        assert_eq!(after.changed.comments, ["IC_101"]);
        assert_eq!(after.usage, Usage::rest(1));
    }

    /// Regression: 100 comments written in the same second fill page 1 at every `since` from that
    /// second, so its ETag never changes while new comments land on page 2. Such a page is read
    /// again each time instead, at one request: `since` is inclusive, so nothing is skipped.
    #[tokio::test]
    async fn a_full_page_written_in_one_second_does_not_hide_the_comment_behind_it() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        github.put_repo(repo());
        for id in 1..=100 {
            github.put_comment(comment(id, id % 10 + 1, 10));
        }
        read_once(&github, &storage).await;
        let again = read_once(&github, &storage).await;
        assert_eq!(
            again,
            Read {
                changed: Changed::default(),
                usage: Usage::rest(1)
            },
            "the full page is read again, with no event"
        );

        github.put_comment(comment(101, 4, 20));
        let after = read_once(&github, &storage).await;

        assert_eq!(after.changed.comments, ["IC_101"]);
        assert_eq!(after.usage, Usage::rest(2), "page 1, then page 2");
        let cursor = replica::load_cursor(&storage.cache, READER, repo().full_name()).unwrap();
        assert_eq!(cursor.since, Some(at(20)));
        read_once(&github, &storage).await;
        assert_eq!(
            read_once(&github, &storage).await,
            Read::default(),
            "once `since` moves on, the reads settle into free 304s"
        );
    }

    /// `since` is inclusive: a comment written in the same second as the newest one read, after the
    /// read, is still read, and the reads still settle into free 304s.
    #[tokio::test]
    async fn a_comment_in_the_same_second_as_since_is_read_once() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(3);
        read_once(&github, &storage).await;
        read_once(&github, &storage).await;

        github.put_comment(comment(4, 2, 3));
        let after = read_once(&github, &storage).await;

        assert_eq!(after.changed.comments, ["IC_4"]);
        let next = read_once(&github, &storage).await;
        assert!(next.changed.is_empty(), "read once, not again");
        assert_eq!(read_once(&github, &storage).await, Read::default());
    }

    /// The known gap (architecture.md › Sync): GitHub's list says nothing of a deleted comment.
    #[tokio::test]
    async fn a_deleted_comment_is_not_seen() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(3);
        read_once(&github, &storage).await;

        github.remove_comment(&repo(), "IC_2");
        let after = read_once(&github, &storage).await;

        assert!(after.changed.is_empty());
        assert_eq!(bodies(&storage).len(), 3, "still in the cache");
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
        assert!(!replica::has_cursor(&storage.cache, READER, repo().full_name()).unwrap());
    }
}
