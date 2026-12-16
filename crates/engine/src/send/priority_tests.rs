//! The user's writes go before what auto-add queued (decision log, 2026-12-11), through the
//! facade with `FakeGithub` and a fake clock.

use std::sync::Arc;

use super::tests::{START, World, field, open, queue_len, set, shown};
use super::{Action, FieldRole};
use crate::clock::{FakeClock, Timestamp};
use crate::github::fake::scenario::{issue, project, project_item, repo, single_select};
use crate::github::{FakeGithub, RateReading, RateResource};
use crate::sync::budget::{BACKGROUND_WRITES_PER_MINUTE, HOUR_MS};
use crate::{Attention, Sources};

/// Project P with Status (`Backlog` first) and `Prioridade`, and "Item added to project" off.
/// Issues 1 and 2 are in it; issues 3 to `outside + 2` are open and outside it, so the first
/// `advance` reads them and auto-add queues an add and a `Backlog` status for each of them, in the
/// background, with nothing sent yet.
async fn queued_adds(outside: u64) -> World {
    let w = with_outside(outside, true).await;
    let outside = i64::try_from(outside).unwrap();
    assert_eq!(
        queue_len(&w.engine),
        2 * outside,
        "an add and a status each"
    );
    w
}

/// [`queued_adds`]'s Project P and issues, read once. Unless `linked`, P has no linked
/// repository, so pard's auto-add leaves it alone.
async fn with_outside(outside: u64, linked: bool) -> World {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    let mut p = project(
        "P",
        "teste marco 0",
        vec![
            single_select("Status", &["Backlog", "Todo", "In Progress", "Done"]),
            single_select("Prioridade", &["Urgente", "Alta", "Média", "Baixa"]),
        ],
    );
    if !linked {
        p.repositories.clear();
    }
    github.put_project(p);
    for n in 1..=outside + 2 {
        github.put_issue(issue(n, 0));
    }
    for n in 1..=2 {
        github.put_project_item(project_item("P", n, "Todo", 0));
    }
    let engine = open(&dir, &github, &clock);
    engine
        .set_sources(Sources {
            repos: vec![repo()],
            projects: vec!["P".into()],
        })
        .await
        .unwrap();
    let first = engine.advance(Attention::Focused).await;
    assert_eq!(first.failed, []);
    World {
        dir,
        github,
        clock,
        engine,
    }
}

/// The write requests GitHub received since `from` calls.
fn write_requests(w: &World, from: usize) -> usize {
    w.github.calls()[from..]
        .iter()
        .filter(|c| {
            matches!(
                **c,
                "batch_project_item_writes"
                    | "set_item_field"
                    | "add_to_project"
                    | "create_project"
                    | "set_field_options"
                    | "create_field"
            )
        })
        .count()
}

/// GitHub's GraphQL limit is empty once `writes` writes in all went through, until an hour later:
/// the Sender stops there, so a test sees which writes went first.
fn graphql_empty_after(w: &World, writes: usize) {
    w.github.set_rate_limit_after_writes(
        writes,
        RateReading {
            resource: RateResource::Graphql,
            limit: 5_000,
            remaining: 0,
            used: 5_000,
            reset_at: Timestamp(START.0 + HOUR_MS),
        },
    );
}

/// Item `n`'s field on GitHub.
fn on_github(w: &World, n: u64, name: &str) -> Option<String> {
    w.github
        .project_item("P", &format!("PVTI_P_{n}"))
        .and_then(|item| item.fields.get(name).cloned())
}

#[tokio::test]
async fn a_user_status_change_behind_300_queued_auto_adds_goes_in_the_first_request() {
    let w = queued_adds(300).await;
    let calls = w.github.calls().len();
    graphql_empty_after(&w, 1);

    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        write_requests(&w, calls),
        1,
        "one request went before the limit"
    );
    assert_eq!(
        on_github(&w, 1, "Status").as_deref(),
        Some("In Progress"),
        "the user's change was in it"
    );
    assert_eq!(shown(&w.engine, 1).write, None);
}

#[tokio::test]
async fn a_user_change_on_an_issue_still_being_added_waits_for_its_add() {
    let w = queued_adds(300).await;
    let calls = w.github.calls().len();
    // The add alone (its status names its temporary item), its status, then the user's change.
    graphql_empty_after(&w, 3);

    set(&w.engine, 150, FieldRole::Status, Some("In Progress"));
    w.engine.advance(Attention::Focused).await;

    assert_eq!(write_requests(&w, calls), 3);
    assert_eq!(
        on_github(&w, 150, "Status").as_deref(),
        Some("In Progress"),
        "added, given auto-add's status, then the user's"
    );
    let item = shown(&w.engine, 150);
    assert_eq!(item.write, None, "nothing refused");
    assert_eq!(field(&item, "Status").as_deref(), Some("In Progress"));
    assert_eq!(
        w.github.project_items("P").len(),
        2 + 1 + 19,
        "the other adds wait behind the user's change, which took 19 of them along"
    );
}

#[tokio::test]
async fn background_writes_stop_at_80_percent_of_the_minute_while_user_writes_still_go() {
    // 700 adds and 700 statuses: 70 requests, more than a minute holds.
    let w = queued_adds(700).await;
    let calls = w.github.calls().len();

    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(
        write_requests(&w, calls),
        BACKGROUND_WRITES_PER_MINUTE,
        "auto-add stops at 32 requests in the minute"
    );

    let (calls, items) = (w.github.calls().len(), w.github.project_items("P").len());
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    w.engine.advance(Attention::Focused).await;
    assert_eq!(write_requests(&w, calls), 1);
    assert_eq!(on_github(&w, 1, "Status").as_deref(), Some("In Progress"));
    assert_eq!(
        w.github.project_items("P").len(),
        items,
        "the user's change goes alone: no add travels with it"
    );

    let calls = w.github.calls().len();
    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert!(
        write_requests(&w, calls) > 0,
        "auto-add goes on once the minute frees"
    );
}

#[tokio::test]
async fn a_user_status_change_goes_before_the_300_adds_a_new_project_queued() {
    let w = with_outside(300, false).await;
    w.engine
        .execute(Action::CreateProject {
            temporary_id: "new-roadmap".into(),
            title: "Roadmap".into(),
            repos: vec![repo()],
        })
        .unwrap();
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    let calls = w.github.calls().len();
    // The creation chain (the Project, its Status options, three fields), then one request.
    graphql_empty_after(&w, 6);

    w.engine.advance(Attention::Focused).await;

    assert_eq!(write_requests(&w, calls), 6);
    assert_eq!(
        on_github(&w, 1, "Status").as_deref(),
        Some("In Progress"),
        "the user's change went right after the creation chain, before its adds"
    );
}
