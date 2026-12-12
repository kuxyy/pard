//! The Project items Reader: REST with `updated:>=<day>` and `ETag` (architecture.md › Sync).
//!
//! Covers status, priority, iteration and the other fields of each item. GitHub filters by day
//! only, so every read brings back all the items updated since the start of the day of the last
//! change; the Replica keeps only those newer than what it has, so the repeats make no event.
//!
//! An unchanged Project answers `304`, which is free. A page's `ETag` follows its items only, so
//! a full page would answer `304` while an item lands on a new page behind it (API proof,
//! milestone 1 checks): the `ETag` is kept only after a read that fit in one page with room left.
//! Otherwise (the first read, or one that spanned pages) the read starts with a probe of the
//! Project itself, whose `ETag` follows its `updated_at`: every item added, removed or changed,
//! and every edit, close or reopen of an item's issue moves it (api-proof.md › Project probe).
//! Its `304` ends the read for free, so a Project of any size costs nothing while unchanged.
//! The probe's `ETag` is the one taken before the pages, so a change made while they are read
//! is seen next time.
//!
//! The same read brings, at no extra cost, the Project's title and fields (saved to `cache.db`;
//! the first time, the field mapping is detected into `state.db`, ADR-0013 decision 3) and the
//! issue of each item, which may live in a repository the user did not choose.

use crate::db::Writer;
use crate::github::{Conditional, Github, PROJECT_ITEMS_PER_PAGE, ProjectItemsQuery};
use crate::mapping;
use crate::model::RemoteProject;
use crate::replica::{self, Changed, Cursor};

use super::{OnPage, Read, SoFar, SyncError};

pub(crate) const READER: &str = "project_items";

/// Where the probe's `ETag` is kept: a cursor of its own per Project, saved with the items'
/// cursor at the end of a full read, and empty unless that read started with a probe.
const PROBE: &str = "project_probe";

/// Saves the Project's title and fields, and detects its mapping if none is stored yet.
fn learn_project(
    cache: &Writer,
    state: &Writer,
    project: RemoteProject,
) -> Result<Changed, SyncError> {
    mapping::detect_once(state, &project)?;
    Ok(replica::apply_project(cache, project)?)
}

/// Reads one Project's items that changed since the day of the last change seen. `on_page`
/// hears after each page. With `refresh`, the adapter first forgets the Project's layout, so
/// the read brings its fields, repositories and workflows as they are now (1 GraphQL point).
pub(crate) async fn read(
    github: &dyn Github,
    cache: &Writer,
    state: &Writer,
    project_id: &str,
    refresh: bool,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    if refresh {
        github.forget_project(project_id);
    }
    let cursor = replica::load_cursor(cache, READER, project_id.to_string())?;
    let day = cursor
        .since
        .as_deref()
        .and_then(|since| since.get(..10))
        .map(str::to_string);
    let mut result = Read::default();
    let mut latest = cursor.since.clone();
    let mut after = None;
    let mut etag = cursor.etag.clone();
    let mut kept_etag;
    let mut so_far = SoFar::default();
    let mut learned = false;
    let mut probed = None;
    if etag.is_none() {
        let probe = replica::load_cursor(cache, PROBE, project_id.to_string())?;
        let answer = github
            .probe_project(project_id.to_string(), probe.etag)
            .await?;
        result.usage = result.usage.plus(answer.usage);
        match answer.value {
            Conditional::NotModified => {
                return not_modified(github, cache, state, project_id, result);
            }
            Conditional::Modified { etag, .. } => probed = etag,
        }
    }
    loop {
        let answer = github
            .list_project_items(ProjectItemsQuery {
                project_id: project_id.to_string(),
                updated_since_day: day.clone(),
                after,
                etag: etag.take(),
            })
            .await?;
        result.usage = result.usage.plus(answer.usage);
        let (page, page_etag) = match answer.value {
            // Only the first page is ever sent with an ETag. The adapter may still know the
            // Project's fields from finding it, at no cost.
            Conditional::NotModified => {
                return not_modified(github, cache, state, project_id, result);
            }
            Conditional::Modified { value, etag } => (value, etag),
        };
        if !learned && let Some(project) = page.project {
            learned = true;
            result.changed.extend(learn_project(cache, state, project)?);
        }
        so_far.page(page.items.len(), None, page.end_cursor.is_some());
        let fits_one_page = so_far.pages == 1
            && page.end_cursor.is_none()
            && page.items.len() < PROJECT_ITEMS_PER_PAGE;
        kept_etag = page_etag.filter(|_| fits_one_page);
        if let Some(newest) = page.items.iter().map(|i| &i.updated_at).max()
            && latest.as_ref().is_none_or(|l| newest > l)
        {
            latest = Some(newest.clone());
        }
        result
            .changed
            .extend(replica::apply_issues(cache, page.issues)?);
        result
            .changed
            .extend(replica::apply_project_items(cache, page.items)?);
        // Who added the items: what GitHub's own auto-add covers (ADR-0013 decision 7).
        crate::auto_add::observe(cache, state, project_id, &page.origins)?;
        on_page(so_far);
        match page.end_cursor {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    replica::save_cursor(
        cache,
        READER,
        project_id.to_string(),
        Cursor {
            since: latest,
            etag: kept_etag,
            etag_page: None,
        },
    )?;
    replica::save_cursor(
        cache,
        PROBE,
        project_id.to_string(),
        Cursor {
            etag: probed,
            ..Cursor::default()
        },
    )?;
    Ok(result)
}

/// Nothing changed: the read ends at no cost. The adapter may still know the Project's fields
/// from finding it, at no cost too.
fn not_modified(
    github: &dyn Github,
    cache: &Writer,
    state: &Writer,
    project_id: &str,
    mut result: Read,
) -> Result<Read, SyncError> {
    if let Some(project) = github.cached_project(project_id) {
        result.changed.extend(learn_project(cache, state, project)?);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Storage;
    use crate::github::fake::scenario::project_item;
    use crate::github::{FakeGithub, Usage};

    fn github_with(items: u64, minute: u32) -> FakeGithub {
        let github = FakeGithub::signed_in("octo");
        for n in 1..=items {
            github.put_project_item(project_item("P", n, "Todo", minute));
        }
        github
    }

    #[tokio::test]
    async fn the_first_read_pages_through_every_item() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(250, 0);

        let read = read(&github, &storage.cache, &storage.state, "P", false, &|_| {})
            .await
            .unwrap();

        assert_eq!(read.changed.project_items.len(), 250);
        assert_eq!(read.usage, Usage::rest(4), "the probe, then 3 pages");
    }

    #[tokio::test]
    async fn later_reads_ask_only_for_the_day_of_the_last_change() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(250, 0);
        // Yesterday's items: 250. Today, one item moves.
        for n in 1..=250 {
            let mut item = project_item("P", n, "Todo", 0);
            item.updated_at = "2026-12-08T12:00:00Z".into();
            github.put_project_item(item);
        }
        read(&github, &storage.cache, &storage.state, "P", false, &|_| {})
            .await
            .unwrap();
        github.put_project_item(project_item("P", 7, "In progress", 30));

        let after_move = read(&github, &storage.cache, &storage.state, "P", false, &|_| {})
            .await
            .unwrap();
        assert_eq!(after_move.changed.project_items, ["PVTI_P_7"]);
        assert_eq!(
            after_move.usage,
            Usage::rest(4),
            "the probe, then 3 pages: the cursor was still on the 8th"
        );

        github.put_project_item(project_item("P", 9, "In progress", 31));
        let next = read(&github, &storage.cache, &storage.state, "P", false, &|_| {})
            .await
            .unwrap();
        assert_eq!(
            next.changed.project_items,
            ["PVTI_P_9"],
            "item 7's repeat makes no event"
        );
        assert_eq!(
            next.usage,
            Usage::rest(2),
            "the probe, then only today's items, in one page"
        );
    }

    #[tokio::test]
    async fn an_unchanged_project_costs_nothing_and_a_field_change_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(20, 0);
        read(&github, &storage.cache, &storage.state, "P", false, &|_| {})
            .await
            .unwrap();

        let idle = read(&github, &storage.cache, &storage.state, "P", false, &|_| {})
            .await
            .unwrap();
        assert!(idle.changed.is_empty());
        assert_eq!(idle.usage, Usage::NONE, "a 304 is free");

        github.put_project_item(project_item("P", 4, "Done", 5));
        let moved = read(&github, &storage.cache, &storage.state, "P", false, &|_| {})
            .await
            .unwrap();
        assert_eq!(moved.changed.project_items, ["PVTI_P_4"]);
        assert_eq!(moved.usage, Usage::rest(1));
    }

    /// The case `scripts/proof/project-items-paging.sh` found on GitHub: after a full page, a new
    /// item lands on a page that did not exist, and the full page still answers `304`.
    #[tokio::test]
    async fn an_item_added_behind_a_full_page_is_not_missed() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(100, 0);
        read(&github, &storage.cache, &storage.state, "P", false, &|_| {})
            .await
            .unwrap();

        github.put_project_item(project_item("P", 101, "Todo", 1));
        let after_add = read(&github, &storage.cache, &storage.state, "P", false, &|_| {})
            .await
            .unwrap();
        assert_eq!(after_add.changed.project_items, ["PVTI_P_101"]);
    }

    /// Items GitHub updated today, as after a bulk add: every read brings them all back, since
    /// the filter has day precision only.
    fn github_with_today(items: u64) -> FakeGithub {
        github_with(items, 30)
    }

    async fn read_p(github: &FakeGithub, storage: &Storage) -> Read {
        read(github, &storage.cache, &storage.state, "P", false, &|_| {})
            .await
            .unwrap()
    }

    /// C3 of the auto-add review: a Project whose items span pages costs one free `304` per
    /// read while nothing changed, whatever its size.
    #[tokio::test]
    async fn a_project_spanning_pages_costs_nothing_while_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with_today(2_000);
        let first = read_p(&github, &storage).await;
        assert_eq!(first.changed.project_items.len(), 2_000);

        for _ in 0..3 {
            let idle = read_p(&github, &storage).await;
            assert!(idle.changed.is_empty());
            assert_eq!(idle.usage, Usage::NONE, "the probe answered a free 304");
        }
    }

    /// Every kind of change the API proof saw move the Project's `updated_at` is read: a field
    /// change on any page, an item added, an item removed, and an edit of an item's issue.
    #[tokio::test]
    async fn any_change_in_a_project_spanning_pages_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with_today(250);
        read_p(&github, &storage).await;

        github.put_project_item(project_item("P", 180, "Done", 40));
        let moved = read_p(&github, &storage).await;
        assert_eq!(moved.changed.project_items, ["PVTI_P_180"]);
        assert_eq!(moved.usage, Usage::rest(4), "the probe, then the 3 pages");
        assert_eq!(read_p(&github, &storage).await.usage, Usage::NONE);

        github.put_project_item(project_item("P", 251, "Todo", 41));
        let added = read_p(&github, &storage).await;
        assert_eq!(added.changed.project_items, ["PVTI_P_251"]);

        github.remove_project_item("P", "PVTI_P_251");
        let removed = read_p(&github, &storage).await;
        assert_eq!(
            removed.usage,
            Usage::rest(4),
            "a removal is seen as a change"
        );
        assert_eq!(read_p(&github, &storage).await.usage, Usage::NONE);

        // Issue I_7 is the content of item 7. Its edit moves the item on GitHub, and the
        // Project with it (api-proof.md › Project probe); the issues Reader brings it too when
        // its repository is chosen.
        let mut edited = crate::github::fake::scenario::issue(7, 42);
        edited.title = "Edited on GitHub".into();
        github.put_issue(edited);
        let read_after_edit = read_p(&github, &storage).await;
        assert_eq!(read_after_edit.changed.issues, ["I_7"]);
    }

    /// The probe's `ETag` is the one taken before the pages were read, so a change made while
    /// they are read is still seen by the next read.
    #[tokio::test]
    async fn a_change_made_during_a_read_is_seen_by_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with_today(250);
        let moved = std::sync::atomic::AtomicBool::new(false);
        read(
            &github,
            &storage.cache,
            &storage.state,
            "P",
            false,
            &|so_far| {
                if so_far.pages == 1 && !moved.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    // Page 1 is read already: the change lands behind the read.
                    github.put_project_item(project_item("P", 3, "Done", 45));
                }
            },
        )
        .await
        .unwrap();

        let next = read_p(&github, &storage).await;
        assert_eq!(next.changed.project_items, ["PVTI_P_3"]);
    }

    /// A Project that grows past one page: the read that finds it spanning pages had no probe
    /// before it, so the next read reads it once more, and then the probe takes over.
    #[tokio::test]
    async fn a_project_that_grows_past_one_page_settles_on_the_probe() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with_today(50);
        read_p(&github, &storage).await;
        assert_eq!(read_p(&github, &storage).await.usage, Usage::NONE);

        for n in 51..=150 {
            github.put_project_item(project_item("P", n, "Todo", 31));
        }
        let grown = read_p(&github, &storage).await;
        assert_eq!(grown.changed.project_items.len(), 100);
        assert_eq!(
            grown.usage,
            Usage::rest(2),
            "with the page's ETag, no probe"
        );
        assert_eq!(
            read_p(&github, &storage).await.usage,
            Usage::rest(3),
            "no probe was taken before the read that grew, so it reads again"
        );
        assert_eq!(read_p(&github, &storage).await.usage, Usage::NONE);
    }

    #[tokio::test]
    async fn an_unknown_project_fails_without_touching_the_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        assert!(
            read(&github, &storage.cache, &storage.state, "P", false, &|_| {})
                .await
                .is_err()
        );
        let cursor = replica::load_cursor(&storage.cache, READER, "P".into()).unwrap();
        assert_eq!(cursor, Cursor::default());
    }
}
