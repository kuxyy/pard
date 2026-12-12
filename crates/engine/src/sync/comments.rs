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
//! - `since` and the ETag kept (the last page's, sent back as `If-None-Match`) follow
//!   `sync::Listing`, shared with the issues Reader.
//!
//! Known gap: a deleted comment leaves no trace in the list, so it stays in the cache until the
//! cache is rebuilt.

use crate::db::Writer;
use crate::github::{COMMENTS_PER_PAGE, CommentsQuery, Conditional, Github};
use crate::model::RepoRef;
use crate::replica::{self, Cursor};

use super::{Listing, OnPage, Read, SoFar, SyncError};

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
            .list_issue_comments(CommentsQuery {
                repo: repo.clone(),
                since: cursor.since.clone(),
                page,
                etag: resume.as_ref().map(|(_, e)| e.clone()),
            })
            .await?;
        result.usage = result.usage.plus(answer.usage);
        let (comments_page, etag) = match answer.value {
            Conditional::NotModified => return Ok(result),
            Conditional::Modified { value, etag } => (value, etag),
        };
        if resume.take().is_some_and(|_| page > 1) {
            page = 1;
            continue;
        }
        let has_next = comments_page.has_next;
        listing.page(
            &comments_page.listed,
            comments_page.newest,
            has_next,
            COMMENTS_PER_PAGE,
        );
        last_etag = etag;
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

    /// 150 comments written in one second hold `since` there, so every read lists two pages. The
    /// last page has room left, so its ETag is kept and the reads settle into free `304`s. Any
    /// change lands on that page; the read then starts over from page 1.
    #[tokio::test]
    async fn a_list_held_in_one_second_settles_into_free_304s_on_its_last_page() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        github.put_repo(repo());
        for id in 1..=150 {
            github.put_comment(comment(id, id % 10 + 1, 10));
        }
        read_once(&github, &storage).await;
        assert_eq!(read_once(&github, &storage).await.usage, Usage::rest(2));
        let cursor = replica::load_cursor(&storage.cache, READER, repo().full_name()).unwrap();
        assert_eq!(cursor.etag_page, Some(2));
        assert_eq!(read_once(&github, &storage).await, Read::default());

        github.put_comment(comment(151, 4, 20));
        let after = read_once(&github, &storage).await;

        assert_eq!(after.changed.comments, ["IC_151"]);
        assert_eq!(
            after.usage,
            Usage::rest(3),
            "page 2 changed, then pages 1 and 2 again"
        );
    }

    /// Pages are numbered over a list sorted by `updated_at`. A comment edited on a page already
    /// read moves to the end, the rest shift back by one, and the comment that opened the next
    /// page lands on the page already read: this read misses it. The edited comment shows up
    /// twice, so `since` stays at the newest comment of the page it was first on, and the next
    /// read gets the missed one.
    #[tokio::test]
    async fn a_comment_edited_during_a_read_does_not_hide_the_one_it_shifts() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(250);

        let first = read(&github, &storage.cache, &repo(), &|so_far| {
            if so_far.pages == 1 {
                let mut edited = comment(50, 1, 300);
                edited.body = "Edited during the read".into();
                github.put_comment(edited);
            }
        })
        .await
        .unwrap();

        assert!(
            !first.changed.comments.contains(&"IC_101".to_string()),
            "the shift hides comment 101 from this read"
        );
        let cursor = replica::load_cursor(&storage.cache, READER, repo().full_name()).unwrap();
        assert_eq!(cursor.since, Some(at(100)), "page 1's newest, not 300");

        let after = read_once(&github, &storage).await;

        assert!(after.changed.comments.contains(&"IC_101".to_string()));
        assert_eq!(bodies(&storage).len(), 250);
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

    /// Blind spot: a failure on page 2 of a multi-page comment read must not advance the cursor
    /// past the unread pages, so retrying brings every remaining comment without loss.
    #[tokio::test]
    async fn failure_on_page_two_keeps_cursor_and_retry_reads_every_comment() {
        let storage = Storage::open_in_memory().unwrap();
        let github = github_with(150);

        let err = read(&github, &storage.cache, &repo(), &|progress| {
            if progress.pages == 1 {
                github.fail_reads_of(
                    &repo(),
                    Some(crate::github::GithubError::Network("drop on page 2".into())),
                );
            }
        })
        .await
        .unwrap_err();
        assert!(matches!(
            err,
            SyncError::Github(crate::github::GithubError::Network(_))
        ));
        assert!(
            !replica::has_cursor(&storage.cache, READER, repo().full_name()).unwrap(),
            "cursor must not advance when page 2 failed"
        );

        github.fail_reads_of(&repo(), None);
        let recovered = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        assert_eq!(
            bodies(&storage).len(),
            150,
            "all comments from both pages recovered"
        );
        assert!(
            recovered.changed.comments.len() >= 50,
            "page 2 comments reported on recovery"
        );
        assert!(replica::has_cursor(&storage.cache, READER, repo().full_name()).unwrap());
    }
}
