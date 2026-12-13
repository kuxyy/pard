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
//! the first time, the field mapping is detected into `state.db`, ADR-0011 decision 3) and the
//! issue of each item, which may live in a repository the user did not choose.
//!
//! The adapter keeps the Project's layout (fields, repositories, workflows) in memory, and none
//! of its changes moves the probe's `ETag`. When the Scheduler asks, the read first probes the
//! Project's `/fields`, whose `ETag` moves with a field added or an option changed: its `304` is
//! free, and on `200` the adapter forgets the layout so the read finds it again (1 GraphQL
//! point), even when the items answer `304`. A workflow edit moves no `ETag` at all, so the
//! Scheduler also asks, on a slower interval, for the layout to be found again whatever the probe
//! says (api-proof.md › Idle probe proofs, Issue #31).

use crate::db::Writer;
use crate::github::{Conditional, Github, PROJECT_ITEMS_PER_PAGE, ProjectItemsQuery, Usage};
use crate::mapping;
use crate::model::RemoteProject;
use crate::replica::{self, Changed, Cursor};

use super::{OnPage, Read, SoFar, SyncError};

pub(crate) const READER: &str = "project_items";

/// Where the probe's `ETag` is kept: a cursor of its own per Project, saved with the items'
/// cursor at the end of a full read, and empty unless that read started with a probe.
const PROBE: &str = "project_probe";

/// Where the `/fields` probe's `ETag` is kept: a cursor of its own per Project, saved only once
/// the read that took it ended, so a layout that failed to be found again is probed again.
const FIELDS_PROBE: &str = "project_fields_probe";

/// What a read does about the Project's layout (fields, repositories, workflows) before its
/// items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayoutCheck {
    /// Keeps the layout the adapter knows. The first read of a run finds it anyway.
    Keep,
    /// Probes the fields' `ETag`, and finds the layout again only when it moved.
    ProbeFields,
    /// Probes the fields' `ETag` and finds the layout again whatever it says: a workflow edit
    /// moves no `ETag`.
    Refresh,
}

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
/// hears after each page. `layout` says whether the fields are probed first and whether the
/// adapter forgets the Project's layout, so the read brings its fields, repositories and
/// workflows as they are now (1 GraphQL point).
///
/// With no `/fields` `ETag` stored yet, the fields are probed whatever `layout` says: that first
/// `200` only takes the `ETag`, since the read finds the layout anyway, so the next probe can
/// answer a free `304`.
pub(crate) async fn read(
    github: &dyn Github,
    cache: &Writer,
    state: &Writer,
    project_id: &str,
    layout: LayoutCheck,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let fields = replica::load_cursor(cache, FIELDS_PROBE, project_id.to_string())?;
    let seeding = fields.etag.is_none();
    let mut usage = Usage::NONE;
    let mut fields_etag = None;
    if layout != LayoutCheck::Keep || seeding {
        // Taken before the layout is found again, so a change made meanwhile is seen next time.
        let answer = github
            .probe_project_fields(project_id.to_string(), fields.etag)
            .await?;
        usage = answer.usage;
        let moved = match answer.value {
            Conditional::NotModified => false,
            Conditional::Modified { etag, .. } => {
                fields_etag = etag;
                !seeding
            }
        };
        if moved || layout == LayoutCheck::Refresh {
            github.forget_project(project_id);
        }
    }
    let mut result = read_items(github, cache, state, project_id, on_page).await?;
    result.usage = usage.plus(result.usage);
    if let Some(etag) = fields_etag {
        replica::save_cursor(
            cache,
            FIELDS_PROBE,
            project_id.to_string(),
            Cursor {
                etag: Some(etag),
                ..Cursor::default()
            },
        )?;
    }
    Ok(result)
}

/// Reads the items, starting with the Project probe (`GET .../projectsV2/{n}`, free `304`) so
/// every item change, field-value change and Project `title` rename is detected on the short
/// interval at zero idle cost. On a `<100`-item Project, the items page `ETag` is still kept so a
/// title-only rename answers `304` on the items list.
async fn read_items(
    github: &dyn Github,
    cache: &Writer,
    state: &Writer,
    project_id: &str,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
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
    let probe = replica::load_cursor(cache, PROBE, project_id.to_string())?;
    let answer = github
        .probe_project(project_id.to_string(), probe.etag)
        .await?;
    result.usage = result.usage.plus(answer.usage);
    let probed = match answer.value {
        Conditional::NotModified => {
            return not_modified(github, cache, state, project_id, result);
        }
        Conditional::Modified { etag, .. } => etag,
    };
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
            // Only the first page is ever sent with an ETag. The adapter may still know an updated
            // Project title (from `probe_project`) or refreshed fields, at no extra cost.
            Conditional::NotModified => {
                replica::save_cursor(
                    cache,
                    PROBE,
                    project_id.to_string(),
                    Cursor {
                        etag: probed,
                        ..Cursor::default()
                    },
                )?;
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
    use crate::github::fake::scenario::{self, project_item};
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

        let read = read(
            &github,
            &storage.cache,
            &storage.state,
            "P",
            LayoutCheck::Keep,
            &|_| {},
        )
        .await
        .unwrap();

        assert_eq!(read.changed.project_items.len(), 250);
        assert_eq!(
            read.usage,
            Usage::rest(5),
            "the `/fields` ETag, the probe, then 3 pages"
        );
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
        read(
            &github,
            &storage.cache,
            &storage.state,
            "P",
            LayoutCheck::Keep,
            &|_| {},
        )
        .await
        .unwrap();
        github.put_project_item(project_item("P", 7, "In progress", 30));

        let after_move = read(
            &github,
            &storage.cache,
            &storage.state,
            "P",
            LayoutCheck::Keep,
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(after_move.changed.project_items, ["PVTI_P_7"]);
        assert_eq!(
            after_move.usage,
            Usage::rest(4),
            "the probe, then 3 pages: the cursor was still on the 8th"
        );

        github.put_project_item(project_item("P", 9, "In progress", 31));
        let next = read(
            &github,
            &storage.cache,
            &storage.state,
            "P",
            LayoutCheck::Keep,
            &|_| {},
        )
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
        read(
            &github,
            &storage.cache,
            &storage.state,
            "P",
            LayoutCheck::Keep,
            &|_| {},
        )
        .await
        .unwrap();

        let idle = read(
            &github,
            &storage.cache,
            &storage.state,
            "P",
            LayoutCheck::Keep,
            &|_| {},
        )
        .await
        .unwrap();
        assert!(idle.changed.is_empty());
        assert_eq!(idle.usage, Usage::NONE, "a 304 is free");

        github.put_project_item(project_item("P", 4, "Done", 5));
        let moved = read(
            &github,
            &storage.cache,
            &storage.state,
            "P",
            LayoutCheck::Keep,
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(moved.changed.project_items, ["PVTI_P_4"]);
        assert_eq!(
            moved.usage,
            Usage::rest(2),
            "the Project probe, then the changed items page"
        );
    }

    /// The case `scripts/proof/project-items-paging.sh` found on GitHub: after a full page, a new
    /// item lands on a page that did not exist, and the full page still answers `304`.
    #[tokio::test]
    async fn an_item_added_behind_a_full_page_is_not_missed() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with(100, 0);
        read(
            &github,
            &storage.cache,
            &storage.state,
            "P",
            LayoutCheck::Keep,
            &|_| {},
        )
        .await
        .unwrap();

        github.put_project_item(project_item("P", 101, "Todo", 1));
        let after_add = read(
            &github,
            &storage.cache,
            &storage.state,
            "P",
            LayoutCheck::Keep,
            &|_| {},
        )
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
        read(
            github,
            &storage.cache,
            &storage.state,
            "P",
            LayoutCheck::Keep,
            &|_| {},
        )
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
            LayoutCheck::Keep,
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
            Usage::rest(3),
            "the Project probe, then the two pages of items"
        );
        assert_eq!(
            read_p(&github, &storage).await.usage,
            Usage::NONE,
            "the probe ETag was already taken, so it settles on a free 304 right away"
        );
    }

    /// A Project with fields and a workflow, as GitHub holds it, and `items` items.
    fn github_with_layout(items: u64) -> FakeGithub {
        let github = github_with(items, 30);
        github.put_project(layout(&["Todo", "Done"], true));
        github
    }

    fn layout(status: &[&str], workflow_on: bool) -> RemoteProject {
        let mut project = scenario::project(
            "P",
            "Board",
            vec![scenario::single_select("Status", status)],
        );
        project.workflows = vec![crate::model::ProjectWorkflow {
            id: "PWF_1".into(),
            name: crate::model::ITEM_ADDED_WORKFLOW.into(),
            enabled: workflow_on,
            created_at: "2026-12-01T00:00:00Z".into(),
            updated_at: "2026-12-01T00:00:00Z".into(),
        }];
        project
    }

    async fn read_with(github: &FakeGithub, storage: &Storage, check: LayoutCheck) -> Read {
        read(github, &storage.cache, &storage.state, "P", check, &|_| {})
            .await
            .unwrap()
    }

    fn cached(storage: &Storage) -> RemoteProject {
        storage
            .cache_reader
            .call(|c| replica::read_project(c, "P"))
            .unwrap()
            .unwrap()
    }

    /// The first read takes the `/fields` ETag, so the next probe is already a free `304` and
    /// finds nothing again (Issue #31, Proof B).
    #[tokio::test]
    async fn an_idle_fields_probe_is_free_and_keeps_the_layout() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with_layout(20);
        read_with(&github, &storage, LayoutCheck::Keep).await;

        let before = github.calls_len();
        let idle = read_with(&github, &storage, LayoutCheck::ProbeFields).await;
        assert!(idle.changed.is_empty());
        assert_eq!(
            idle.usage,
            Usage::NONE,
            "the fields' 304 and the items' 304"
        );
        assert_eq!(
            github.calls()[before..],
            ["probe_project_fields", "probe_project"]
        );
    }

    /// A field option added on github.com moves the `/fields` ETag only: the probe's `200`
    /// finds the layout again and saves it, while the items answer a free `304`, whether they
    /// are read with their page's ETag or start with the Project probe.
    #[tokio::test]
    async fn a_field_change_is_seen_through_the_fields_probe_while_the_items_are_unchanged() {
        for items in [20, 250] {
            let dir = tempfile::tempdir().unwrap();
            let storage = Storage::open(dir.path()).unwrap();
            let github = github_with_layout(items);
            read_with(&github, &storage, LayoutCheck::Keep).await;

            github.put_project(layout(&["Todo", "Blocked", "Done"], true));
            let kept = read_with(&github, &storage, LayoutCheck::Keep).await;
            assert!(
                kept.changed.projects.is_empty(),
                "the adapter's layout is kept"
            );

            let before = github.calls_len();
            let probed = read_with(&github, &storage, LayoutCheck::ProbeFields).await;
            assert_eq!(
                github.calls()[before..],
                ["probe_project_fields", "probe_project"]
            );
            assert_eq!(probed.changed.projects, ["P"]);
            assert!(probed.changed.project_items.is_empty());
            assert_eq!(
                probed.usage,
                Usage::rest(1).plus(Usage::graphql(1)),
                "the fields' 200, then the layout found again; the items' 304 is free"
            );
            let options: Vec<String> = cached(&storage).fields[0]
                .options
                .iter()
                .map(|o| o.name.clone())
                .collect();
            assert_eq!(options, ["Todo", "Blocked", "Done"], "{items} items");

            let settled = read_with(&github, &storage, LayoutCheck::ProbeFields).await;
            assert_eq!(settled.usage, Usage::NONE, "the new ETag was kept");
        }
    }

    /// A workflow edit moves no ETag (Issue #31, Proof B): the fields' probe stays a `304`, and
    /// only the slower refresh finds the layout again.
    #[tokio::test]
    async fn a_workflow_change_is_seen_only_by_the_layout_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with_layout(20);
        read_with(&github, &storage, LayoutCheck::Keep).await;

        github.put_project(layout(&["Todo", "Done"], false));
        let probed = read_with(&github, &storage, LayoutCheck::ProbeFields).await;
        assert!(probed.changed.projects.is_empty());
        assert_eq!(probed.usage, Usage::NONE);
        assert!(cached(&storage).workflows[0].enabled);

        let refreshed = read_with(&github, &storage, LayoutCheck::Refresh).await;
        assert_eq!(refreshed.changed.projects, ["P"]);
        assert_eq!(
            refreshed.usage,
            Usage::graphql(1),
            "the fields' 304, the layout found again, the items' 304"
        );
        assert!(!cached(&storage).workflows[0].enabled);
    }

    /// Renaming a Project on github.com moves the Project probe `ETag` (`GET .../projectsV2/{n}`),
    /// whose `200` body carries the new title (api-proof.md, Issue #31 Proof B): updated in 25 s
    /// for 1 REST request and 0 GraphQL points, while the items page still answers a free `304`.
    #[tokio::test]
    async fn a_project_title_rename_is_seen_through_the_project_probe_without_graphql() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = github_with_layout(20);
        read_with(&github, &storage, LayoutCheck::Keep).await;
        assert_eq!(cached(&storage).title, "Board");

        let mut renamed = layout(&["Todo", "Done"], true);
        renamed.title = "Roadmap 2027".into();
        github.put_project(renamed);

        let before = github.calls_len();
        let seen = read_with(&github, &storage, LayoutCheck::ProbeFields).await;
        assert_eq!(
            github.calls()[before..],
            [
                "probe_project_fields",
                "probe_project",
                "list_project_items"
            ]
        );
        assert_eq!(seen.changed.projects, ["P"]);
        assert!(seen.changed.project_items.is_empty());
        assert_eq!(
            seen.usage,
            Usage::rest(1),
            "only the Project probe 200 spends REST; fields and items answer 304, 0 GraphQL"
        );
        assert_eq!(cached(&storage).title, "Roadmap 2027");

        let settled = read_with(&github, &storage, LayoutCheck::ProbeFields).await;
        assert!(settled.changed.is_empty());
        assert_eq!(settled.usage, Usage::NONE, "the new probe ETag was saved");
    }

    #[tokio::test]
    async fn an_unknown_project_fails_without_touching_the_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        assert!(
            read(
                &github,
                &storage.cache,
                &storage.state,
                "P",
                LayoutCheck::Keep,
                &|_| {}
            )
            .await
            .is_err()
        );
        let cursor = replica::load_cursor(&storage.cache, READER, "P".into()).unwrap();
        assert_eq!(cursor, Cursor::default());
    }
}
