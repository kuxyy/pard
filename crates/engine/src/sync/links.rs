//! The links Reader: sub-issues and dependencies of open issues (architecture.md › Sync).
//!
//! Linking moves no date on GitHub (API proof, part 1), so there is no `since`: every read pages
//! through all open issues of the repository, on a long interval. The cost grows with the number
//! of open issues (roadmap open question 2). A closed issue keeps the links it had when it closed.
//! A repository with no open issue in the cache, once the issues Reader has read it in full,
//! costs nothing.

use crate::db::Writer;
use crate::github::{Github, LinksQuery};
use crate::model::RepoRef;
use crate::replica::{self, Cursor};

use super::{OnPage, Read, SoFar, SyncError, issues};

/// Links have no `since`; the cursor only records that a full read finished once.
pub(crate) const READER: &str = "links";

/// Reads the links of every open issue of one repository. `on_page` hears after each page.
pub(crate) async fn read(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    // Links are read only for open issues, so a repository whose issues were read in full and
    // has none open has nothing to ask for. Before the first full issues read, an empty cache
    // says nothing, so the read goes on. The issues Reader runs first in every round.
    if replica::has_cursor(cache, issues::READER, repo.full_name())?
        && !replica::has_open_issue(cache, repo.full_name())?
    {
        replica::save_cursor(cache, READER, repo.full_name(), Cursor::default())?;
        return Ok(Read::default());
    }
    let mut result = Read::default();
    let mut after = None;
    let mut so_far = SoFar::default();
    loop {
        let answer = github
            .list_issue_links(LinksQuery {
                repo: repo.clone(),
                after,
            })
            .await?;
        result.usage = result.usage.plus(answer.usage);
        let has_next = answer.value.end_cursor.is_some();
        so_far.page(answer.value.issues.len(), None, has_next);
        result
            .changed
            .extend(replica::apply_links(cache, answer.value.issues)?);
        on_page(so_far);
        match answer.value.end_cursor {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    replica::save_cursor(cache, READER, repo.full_name(), Cursor::default())?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Storage;
    use crate::github::fake::scenario::{issue, links, repo};
    use crate::github::{FakeGithub, LINKS_PAGE_POINTS, Usage};
    use crate::model::IssueState;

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

        let first = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        assert_eq!(first.changed.links, ["I_1"]);
        assert_eq!(
            first.usage,
            Usage::graphql(2 * LINKS_PAGE_POINTS),
            "150 open issues, two pages; the closed one is not read"
        );

        github.put_links(&repo(), links(9, &[], &[1]));
        let second = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        assert_eq!(second.changed.links, ["I_9"]);

        let third = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        assert!(third.changed.is_empty());
    }

    fn links_calls(github: &FakeGithub) -> usize {
        github
            .calls()
            .into_iter()
            .filter(|name| *name == "list_issue_links")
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
        let open = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        assert_eq!(open.usage, Usage::graphql(LINKS_PAGE_POINTS));
        assert_eq!(links_calls(&github), 1);

        let mut closed = issue(1, 5);
        closed.state = IssueState::Closed;
        github.put_issue(closed);
        issues::read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        let none_open = read(&github, &storage.cache, &repo(), &|_| {})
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
        let reopened = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        assert_eq!(reopened.usage, Usage::graphql(LINKS_PAGE_POINTS));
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

        let before = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        assert_eq!(before.usage, Usage::graphql(LINKS_PAGE_POINTS));
        assert_eq!(links_calls(&github), 1);

        issues::read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        let after = read(&github, &storage.cache, &repo(), &|_| {})
            .await
            .unwrap();
        assert_eq!(after.usage, Usage::NONE);
        assert_eq!(links_calls(&github), 1);
    }
}
