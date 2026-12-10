//! The links Reader: sub-issues and dependencies of open issues (architecture.md › Sync).
//!
//! Linking moves no date on GitHub (API proof, part 1), so there is no `since`: every read pages
//! through all open issues of the repository, on a long interval. The cost grows with the number
//! of open issues (roadmap open question 2). A closed issue keeps the links it had when it closed.

use crate::db::Writer;
use crate::github::{Github, LinksQuery};
use crate::model::RepoRef;
use crate::replica::{self, Cursor};

use super::{OnPage, Read, SoFar, SyncError};

/// Links have no `since`; the cursor only records that a full read finished once.
pub(crate) const READER: &str = "links";

/// Reads the links of every open issue of one repository. `on_page` hears after each page.
pub(crate) async fn read(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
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
}
