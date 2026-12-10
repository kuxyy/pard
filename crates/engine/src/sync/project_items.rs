//! The Project items Reader: GraphQL with `updated:>=<day>` (architecture.md › Sync).
//!
//! Covers status, priority, iteration and the other fields of each item. GitHub filters by day
//! only, so every read brings back all the items updated since the start of the day of the last
//! change; the Replica keeps only those newer than what it has, so the repeats make no event.
//! GraphQL has no `304`: an unchanged Project still costs 1 point per page.

use crate::db::Writer;
use crate::github::{Github, ProjectItemsQuery};
use crate::replica::{self, Cursor};

use super::{Read, SyncError};

const READER: &str = "project_items";

/// Reads one Project's items that changed since the day of the last change seen.
pub(crate) async fn read(
    github: &dyn Github,
    cache: &Writer,
    project_id: &str,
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
    loop {
        let answer = github
            .list_project_items(ProjectItemsQuery {
                project_id: project_id.to_string(),
                updated_since_day: day.clone(),
                after,
            })
            .await?;
        result.usage = result.usage.plus(answer.usage);
        let page = answer.value;
        if let Some(newest) = page.items.iter().map(|i| &i.updated_at).max()
            && latest.as_ref().is_none_or(|l| newest > l)
        {
            latest = Some(newest.clone());
        }
        result
            .changed
            .extend(replica::apply_project_items(cache, page.items)?);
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
            etag: None,
        },
    )?;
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

        let read = read(&github, &storage.cache, "P").await.unwrap();

        assert_eq!(read.changed.project_items.len(), 250);
        assert_eq!(read.usage, Usage::graphql(3));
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
        read(&github, &storage.cache, "P").await.unwrap();
        github.put_project_item(project_item("P", 7, "In progress", 30));

        let after_move = read(&github, &storage.cache, "P").await.unwrap();
        assert_eq!(after_move.changed.project_items, ["PVTI_P_7"]);
        assert_eq!(
            after_move.usage,
            Usage::graphql(3),
            "the cursor was still on the 8th"
        );

        let next = read(&github, &storage.cache, "P").await.unwrap();
        assert!(next.changed.is_empty(), "the repeat makes no event");
        assert_eq!(
            next.usage,
            Usage::graphql(1),
            "only today's item comes back"
        );
    }

    #[tokio::test]
    async fn an_unknown_project_fails_without_touching_the_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        assert!(read(&github, &storage.cache, "P").await.is_err());
        let cursor = replica::load_cursor(&storage.cache, READER, "P".into()).unwrap();
        assert_eq!(cursor, Cursor::default());
    }
}
