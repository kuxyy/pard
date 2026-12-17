//! The write path through the facade, with `FakeGithub` and a fake clock (ADR-0005,
//! ADR-0008, ADR-0004).

use std::sync::Arc;

use super::{Action, ActionError, FieldRole};
use crate::clock::{FakeClock, Timestamp};
use crate::github::fake::scenario::{issue, project, project_item, repo, single_select};
use crate::github::{FakeGithub, GithubError, MUTATION_POINTS, Usage};
use crate::model::{ItemWrite, ProjectItem, ProjectMapping, RepoRef};
use crate::sync::budget::WRITES_PER_MINUTE;
use crate::{Attention, Changed, Config, Deps, Engine, Entity, Sources};

/// 2026-12-09 10:00 UTC: the scenario's items were last changed at midnight.
pub(super) const START: Timestamp = Timestamp(1_796_774_400_000 + 10 * 3_600_000);

pub(super) struct World {
    pub(super) dir: tempfile::TempDir,
    pub(super) github: Arc<FakeGithub>,
    pub(super) clock: Arc<FakeClock>,
    pub(super) engine: Engine,
}

/// Project P with Status and a priority called `Prioridade`. Issues 1 to `issues` are in it,
/// with Status `Todo` and priority `Baixa`; issue `issues + 1` is not. Everything was read once.
pub(super) async fn world(issues: u64) -> World {
    world_linking(issues, vec![]).await
}

/// [`world`] with P linked to `repositories`.
pub(super) async fn world_linking(issues: u64, repositories: Vec<RepoRef>) -> World {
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
    // Issue `issues + 1` stays outside P on purpose. With no linked repository, pard's
    // auto-add, tested in `auto_add`, leaves it there and puts no writes these tests do not
    // expect.
    p.repositories = repositories;
    github.put_project(p);
    for n in 1..=issues + 1 {
        github.put_issue(issue(n, 0));
    }
    for n in 1..=issues {
        let mut item = project_item("P", n, "Todo", 0);
        item.fields.insert("Prioridade".into(), "Baixa".into());
        github.put_project_item(item);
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

pub(super) fn open(
    dir: &tempfile::TempDir,
    github: &Arc<FakeGithub>,
    clock: &Arc<FakeClock>,
) -> Engine {
    Engine::open(
        Config {
            data_dir: dir.path().to_path_buf(),
        },
        Deps {
            github: github.clone(),
            clock: clock.clone(),
        },
    )
    .unwrap()
}

pub(super) fn set(engine: &Engine, n: u64, role: FieldRole, option: Option<&str>) -> Changed {
    engine
        .execute(Action::SetField {
            issue_id: format!("I_{n}"),
            project_id: "P".into(),
            role,
            option_id: option.map(|o| format!("O_{o}")),
        })
        .unwrap()
}

pub(super) fn item_id(n: u64) -> String {
    format!("PVTI_P_{n}")
}

/// Item `n` as the UI sees it.
pub(super) fn shown(engine: &Engine, n: u64) -> ProjectItem {
    let fetched = engine
        .fetch(Entity::ProjectItems, &[item_id(n)])
        .unwrap()
        .project_items;
    let from_snapshot = engine
        .snapshot()
        .unwrap()
        .project_items
        .into_iter()
        .find(|i| i.node_id == item_id(n))
        .unwrap();
    assert_eq!(
        fetched,
        std::slice::from_ref(&from_snapshot),
        "fetch and snapshot agree"
    );
    from_snapshot
}

pub(super) fn field(item: &ProjectItem, name: &str) -> Option<String> {
    item.fields.get(name).cloned()
}

pub(super) fn writes(github: &FakeGithub) -> usize {
    github
        .calls()
        .iter()
        .filter(|c| **c == "set_item_field")
        .count()
}

/// Makes the engine forget what every repository offers to plan with, as before the first
/// read of the definitions: closing and reopening then go as `closeIssue` and `reopenIssue`.
pub(super) fn forget_planning(engine: &Engine) {
    engine
        .storage
        .cache
        .call(|c| c.execute("DELETE FROM repo_planning", []))
        .unwrap();
}

pub(super) fn queue_len(engine: &Engine) -> i64 {
    engine
        .storage
        .state
        .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
        .unwrap()
}

/// ADR-0005 point 1 and ADR-0008 decision 1: the change shows and `changed` names it before
/// GitHub is called at all.
#[tokio::test]
async fn a_change_shows_at_once_and_names_what_changed_before_github_answers() {
    let w = world(2).await;
    let calls = w.github.calls().len();

    let changed = set(&w.engine, 1, FieldRole::Status, Some("In Progress"));

    assert_eq!(changed.project_items, [item_id(1)]);
    assert!(changed.issues.is_empty());
    let item = shown(&w.engine, 1);
    assert_eq!(field(&item, "Status").as_deref(), Some("In Progress"));
    assert_eq!(item.write, Some(ItemWrite::Pending));
    assert_eq!(
        w.github.calls().len(),
        calls,
        "execute never touches the network"
    );
    let remote = w.github.project_item("P", &item_id(1)).unwrap();
    assert_eq!(remote.fields["Status"], "Todo", "GitHub has not heard yet");
    assert_eq!(shown(&w.engine, 2).write, None, "other items are untouched");
}

/// ADR-0005 point 3, AGENTS.md's "a confirmed write is never re-fetched": GitHub's answer goes
/// to the cache, the entry leaves the queue, and nothing reads the item again for it.
#[tokio::test]
async fn a_confirmed_write_lands_in_the_cache_and_is_never_read_again() {
    let w = world(2).await;
    set(&w.engine, 1, FieldRole::Priority, Some("Alta"));
    let reads = w.github.reads_of(&item_id(1));
    let calls = w.github.calls().len();

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(&w.github.calls()[calls..], ["set_item_field"]);
    assert_eq!(sent.spent, Usage::graphql(MUTATION_POINTS));
    assert_eq!(sent.changed.project_items, [item_id(1)]);
    assert_eq!(queue_len(&w.engine), 0);
    let item = shown(&w.engine, 1);
    assert_eq!(field(&item, "Prioridade").as_deref(), Some("Alta"));
    assert_eq!(item.write, None);
    assert_eq!(
        item.updated_at,
        START.to_iso(),
        "GitHub's answer, with its date"
    );
    assert_eq!(
        w.github.project_item("P", &item_id(1)).unwrap().fields["Prioridade"],
        "Alta"
    );

    // Until the Project's regular read is due, nothing at all is asked of GitHub.
    for _ in 0..2 {
        w.clock.advance(10_000);
        let idle = w.engine.advance(Attention::Focused).await;
        assert!(idle.changed.is_empty());
    }
    assert_eq!(&w.github.calls()[calls..], ["set_item_field"]);
    assert_eq!(w.github.reads_of(&item_id(1)), reads, "no read of the item");
}

/// ADR-0005 point 4: GitHub refuses, the field shows its value again and the UI learns why.
#[tokio::test]
async fn a_refused_write_rolls_back_and_says_why() {
    let w = world(2).await;
    w.github.fail_next_writes(vec![GithubError::Unexpected(
        "Resource not accessible by integration".into(),
    )]);
    set(&w.engine, 1, FieldRole::Priority, Some("Alta"));

    let refused = w.engine.advance(Attention::Focused).await;

    assert_eq!(refused.changed.project_items, [item_id(1)]);
    assert_eq!(refused.failed, [], "a refusal is not a failed read");
    let item = shown(&w.engine, 1);
    assert_eq!(field(&item, "Prioridade").as_deref(), Some("Baixa"));
    assert_eq!(
        item.write,
        Some(ItemWrite::Rejected {
            reason: "Resource not accessible by integration".into()
        })
    );

    // Never sent again; the next change replaces the refusal.
    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(writes(&w.github), 1);
    set(&w.engine, 1, FieldRole::Priority, Some("Urgente"));
    assert_eq!(shown(&w.engine, 1).write, Some(ItemWrite::Pending));
}

/// ADR-0005 point 5: the network fails, the change stays shown and is sent again later, with a
/// growing wait driven by the clock.
#[tokio::test]
async fn a_network_failure_keeps_the_change_and_retries_with_growing_backoff() {
    let w = world(2).await;
    let offline = || GithubError::Network("connection reset".into());
    w.github.fail_next_writes(vec![offline(), offline()]);
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));

    let first = w.engine.advance(Attention::Focused).await;
    assert_eq!(first.next_wake, Timestamp(START.0 + 2_000));
    assert_eq!(first.failed.len(), 1);
    assert_eq!(first.failed[0].what, "changes sent to GitHub");
    let item = shown(&w.engine, 1);
    assert_eq!(field(&item, "Status").as_deref(), Some("In Progress"));
    assert_eq!(
        item.write,
        Some(ItemWrite::Retrying {
            error: "could not reach GitHub: connection reset".into()
        })
    );

    w.clock.advance(1_999);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(writes(&w.github), 1, "not before its wait is over");

    w.clock.advance(1);
    let second = w.engine.advance(Attention::Focused).await;
    assert_eq!(writes(&w.github), 2);
    assert_eq!(
        second.next_wake,
        Timestamp(START.0 + 2_000 + 4_000),
        "twice as long"
    );

    w.clock.advance(4_000);
    let third = w.engine.advance(Attention::Focused).await;
    assert_eq!(writes(&w.github), 3);
    assert_eq!(third.failed, []);
    assert_eq!(shown(&w.engine, 1).write, None);
    assert_eq!(queue_len(&w.engine), 0);
}

#[test]
fn the_wait_doubles_up_to_five_minutes() {
    let waits: Vec<i64> = (1..=10).map(super::backoff).collect();
    assert_eq!(
        waits,
        [
            2_000, 4_000, 8_000, 16_000, 32_000, 64_000, 128_000, 256_000, 300_000, 300_000
        ]
    );
}

/// ADR-0005 point 6: the next periodic read brings the item with the `updatedAt` already
/// stored, and nothing is reported.
#[tokio::test]
async fn a_later_read_of_the_written_item_reports_nothing() {
    let w = world(2).await;
    set(&w.engine, 1, FieldRole::Status, Some("Done"));
    w.engine.advance(Attention::Focused).await;
    let calls = w.github.calls().len();

    w.clock.advance(30_000);
    let read = w.engine.advance(Attention::Focused).await;

    assert!(
        w.github.calls()[calls..].contains(&"list_project_items"),
        "the regular read ran"
    );
    assert!(read.changed.is_empty(), "{:?}", read.changed);
    assert_eq!(
        field(&shown(&w.engine, 1), "Status").as_deref(),
        Some("Done")
    );
}

/// A queued change is in `state.db`: it survives a restart and is sent once.
#[tokio::test]
async fn a_queued_write_survives_a_restart_and_is_sent_once() {
    let w = world(2).await;
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);

    let engine = open(&dir, &github, &clock);
    assert_eq!(
        field(&shown(&engine, 1), "Status").as_deref(),
        Some("In Progress"),
        "shown again before it is sent"
    );
    engine.advance(Attention::Focused).await;
    engine.advance(Attention::Focused).await;

    assert_eq!(writes(&github), 1);
    assert_eq!(
        github.project_item("P", &item_id(1)).unwrap().fields["Status"],
        "In Progress"
    );
    assert_eq!(shown(&engine, 1).write, None);
}

/// A crash while sending leaves the entry `unknown`. Setting a field twice does no harm, so it
/// is sent again.
#[tokio::test]
async fn a_write_cut_by_a_crash_while_sending_is_sent_again() {
    let w = world(2).await;
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    // The Sender took it, then the process died before GitHub answered.
    crate::replica::write_queue::take_next(&w.engine.storage.state, START).unwrap();
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);

    let engine = open(&dir, &github, &clock);
    engine.advance(Attention::Focused).await;

    assert_eq!(writes(&github), 1);
    assert_eq!(
        github.project_item("P", &item_id(1)).unwrap().fields["Status"],
        "In Progress"
    );
}

/// ADR-0004: the app's writes stay under 40 per minute, and the rest wait for the minute to
/// free. Uses single-request writes (`SetIssueState`) because field changes batch 20 per request.
#[tokio::test]
async fn writes_are_paced_under_the_secondary_limits() {
    use crate::model::IssueState;
    let w = world(45).await;
    forget_planning(&w.engine);
    for n in 1..=45 {
        w.engine
            .execute(Action::SetIssueState {
                issue_id: format!("I_{n}"),
                state: IssueState::Closed,
            })
            .unwrap();
    }
    let state_writes = || {
        w.github
            .calls()
            .iter()
            .filter(|c| **c == "set_issue_state")
            .count()
    };

    // In the background the reads wait 5 minutes, so the wake shown is the Sender's.
    let first = w.engine.advance(Attention::Background).await;
    assert_eq!(state_writes(), WRITES_PER_MINUTE);
    assert_eq!(first.next_wake, Timestamp(START.0 + 60_000));
    let last = w
        .engine
        .fetch(Entity::Issues, &["I_45".into()])
        .unwrap()
        .issues
        .pop()
        .unwrap();
    assert_eq!(last.write, Some(ItemWrite::Pending));

    w.clock.advance(30_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        state_writes(),
        WRITES_PER_MINUTE,
        "the minute is still full"
    );

    w.clock.advance(30_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(state_writes(), 45);
    assert_eq!(queue_len(&w.engine), 0);
}

/// architecture.md › Conflicts: GitHub changed the field after the change was made and before
/// it was sent. GitHub's value wins, nothing is sent, and the app says so.
#[tokio::test]
async fn a_field_github_changed_first_keeps_githubs_value() {
    let w = world(2).await;
    w.clock.advance(30_000);
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    // An agent moves the issue on GitHub; this advance's read brings it in.
    let mut moved = project_item("P", 1, "Done", 0);
    moved.fields.insert("Prioridade".into(), "Baixa".into());
    moved.updated_at = Timestamp(START.0 + 20_000).to_iso();
    w.github.put_project_item(moved);
    w.engine.advance(Attention::Focused).await;

    w.clock.advance(2_000);
    let settled = w.engine.advance(Attention::Focused).await;

    assert_eq!(writes(&w.github), 1, "only the send that failed");
    assert_eq!(settled.changed.project_items, [item_id(1)]);
    let item = shown(&w.engine, 1);
    assert_eq!(field(&item, "Status").as_deref(), Some("Done"));
    assert_eq!(
        item.write,
        Some(ItemWrite::Rejected {
            reason: "Status was changed on GitHub to Done first".into()
        })
    );
}

/// ADR-0008 decision 3: a change GitHub already holds is not sent.
#[tokio::test]
async fn a_change_github_already_holds_is_not_sent() {
    let w = world(2).await;
    w.clock.advance(30_000);
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);
    set(&w.engine, 1, FieldRole::Status, Some("Done"));
    let mut same = project_item("P", 1, "Done", 0);
    same.fields.insert("Prioridade".into(), "Baixa".into());
    same.updated_at = Timestamp(START.0 + 20_000).to_iso();
    w.github.put_project_item(same);
    w.engine.advance(Attention::Focused).await;

    w.clock.advance(2_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(writes(&w.github), 1, "only the send that failed");
    assert_eq!(queue_len(&w.engine), 0);
    let item = shown(&w.engine, 1);
    assert_eq!(
        (field(&item, "Status").as_deref(), item.write),
        (Some("Done"), None)
    );
}

#[tokio::test]
async fn clearing_a_field_removes_its_value() {
    let w = world(2).await;
    set(&w.engine, 1, FieldRole::Priority, None);
    assert_eq!(field(&shown(&w.engine, 1), "Prioridade"), None);

    w.engine.advance(Attention::Focused).await;

    assert_eq!(field(&shown(&w.engine, 1), "Prioridade"), None);
    let remote = w.github.project_item("P", &item_id(1)).unwrap();
    assert!(!remote.fields.contains_key("Prioridade"));
}

#[tokio::test]
async fn the_value_already_shown_queues_nothing() {
    let w = world(2).await;
    assert_eq!(
        set(&w.engine, 1, FieldRole::Status, Some("Todo")),
        Changed::default()
    );
    assert_eq!(queue_len(&w.engine), 0);
}

#[tokio::test]
async fn an_action_that_cannot_apply_says_why_and_queues_nothing() {
    let w = world(2).await;
    let act = |issue: u64, project: &str, role, option: Option<&str>| {
        w.engine.execute(Action::SetField {
            issue_id: format!("I_{issue}"),
            project_id: project.into(),
            role,
            option_id: option.map(str::to_string),
        })
    };

    assert!(matches!(
        act(3, "P", FieldRole::Status, Some("O_Done")),
        Err(ActionError::NotInProject { .. })
    ));
    assert!(matches!(
        act(1, "Q", FieldRole::Status, Some("O_Done")),
        Err(ActionError::ProjectNotChosen(p)) if p == "Q"
    ));
    assert!(matches!(
        act(1, "P", FieldRole::Status, Some("O_Alta")),
        Err(ActionError::UnknownOption { field, .. }) if field == "Status"
    ));
    w.engine
        .set_project_mapping(
            "P",
            ProjectMapping {
                status_field_id: Some("F_Status".into()),
                priority_field_id: None,
                cycle_field_id: None,
                estimate_field_id: None,
            },
        )
        .unwrap();
    assert!(matches!(
        act(1, "P", FieldRole::Priority, Some("O_Alta")),
        Err(ActionError::NoField(FieldRole::Priority))
    ));
    assert_eq!(queue_len(&w.engine), 0);
}

/// GitHub's `updatedAt` counts whole seconds (seen in `scripts/proof/set_item_field.rs`): two
/// changes confirmed in the same second carry the same date, and the second one must still
/// reach the cache.
#[tokio::test]
async fn two_changes_confirmed_in_the_same_second_keep_the_last() {
    let w = world(2).await;
    set(&w.engine, 1, FieldRole::Priority, Some("Alta"));
    w.engine.advance(Attention::Focused).await;
    set(&w.engine, 1, FieldRole::Priority, Some("Urgente"));
    w.clock.advance(500);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(writes(&w.github), 2);
    let item = shown(&w.engine, 1);
    assert_eq!(
        (field(&item, "Prioridade").as_deref(), item.write),
        (Some("Urgente"), None)
    );
}

/// Two changes to one field queued before the first is sent, and GitHub refuses the first for a
/// reason of its own (here a permission). Nobody touched GitHub: the second change was made on
/// top of the first, so it inherits the first one's base and goes out as made, instead of failing
/// with a conflict GitHub never had.
#[tokio::test]
async fn a_refused_write_does_not_invent_a_conflict_for_the_next_change_to_its_field() {
    let w = world(2).await;
    w.github.fail_next_writes(vec![GithubError::Unexpected(
        "Resource not accessible by integration".into(),
    )]);
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    set(&w.engine, 1, FieldRole::Status, Some("Done"));

    w.engine.advance(Attention::Focused).await;

    assert_eq!(writes(&w.github), 2, "the second change was sent");
    let item = shown(&w.engine, 1);
    assert_eq!(
        (field(&item, "Status").as_deref(), item.write),
        (Some("Done"), None)
    );
    assert_eq!(queue_len(&w.engine), 0);
}

/// The same, when GitHub refuses the second change too: the item says GitHub's real reason, not
/// a conflict.
#[tokio::test]
async fn a_change_behind_a_refused_one_shows_githubs_own_reason() {
    let w = world(2).await;
    let refused = || GithubError::Unexpected("Resource not accessible by integration".into());
    w.github.fail_next_writes(vec![refused(), refused()]);
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    set(&w.engine, 1, FieldRole::Status, Some("Done"));

    w.engine.advance(Attention::Focused).await;

    let item = shown(&w.engine, 1);
    assert_eq!(field(&item, "Status").as_deref(), Some("Todo"));
    assert_eq!(
        item.write,
        Some(ItemWrite::Rejected {
            reason: "Resource not accessible by integration".into()
        })
    );
}

/// GitHub really changed the field before the first of two queued changes was sent: the second
/// one, made on top of the first, loses to GitHub too, and says so.
#[tokio::test]
async fn a_real_conflict_on_the_first_change_also_stops_the_one_behind_it() {
    let w = world(2).await;
    w.clock.advance(30_000);
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    set(&w.engine, 1, FieldRole::Status, Some("Done"));
    let mut moved = project_item("P", 1, "Backlog", 0);
    moved.fields.insert("Prioridade".into(), "Baixa".into());
    moved.updated_at = Timestamp(START.0 + 20_000).to_iso();
    w.github.put_project_item(moved);
    w.engine.advance(Attention::Focused).await;

    w.clock.advance(2_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(writes(&w.github), 1, "only the send that failed");
    let item = shown(&w.engine, 1);
    assert_eq!(field(&item, "Status").as_deref(), Some("Backlog"));
    assert_eq!(
        item.write,
        Some(ItemWrite::Rejected {
            reason: "Status was changed on GitHub to Backlog first".into()
        })
    );
}

/// A rate limit on the first send: the change waits for GitHub's time, and the item says why
/// instead of looking like an ordinary pending change.
#[tokio::test]
async fn a_rate_limit_on_the_first_send_shows_on_the_item() {
    let w = world(2).await;
    w.github.fail_next_writes(vec![GithubError::RateLimited {
        retry_after_secs: Some(60),
        reset_at: None,
    }]);
    set(&w.engine, 1, FieldRole::Status, Some("Done"));

    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        shown(&w.engine, 1).write,
        Some(ItemWrite::Retrying {
            error: "GitHub's rate limit was reached".into()
        })
    );
}

/// A later change to the same item queues behind the one that keeps failing: the item still
/// says why it is held, not that it is merely pending.
#[tokio::test]
async fn a_later_change_does_not_hide_the_error_holding_the_item() {
    let w = world(2).await;
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    w.engine.advance(Attention::Focused).await;

    set(&w.engine, 1, FieldRole::Priority, Some("Alta"));

    let item = shown(&w.engine, 1);
    assert_eq!(field(&item, "Prioridade").as_deref(), Some("Alta"));
    assert_eq!(
        item.write,
        Some(ItemWrite::Retrying {
            error: "could not reach GitHub: offline".into()
        })
    );
}

/// A database error between the confirmation's steps (`SQLITE_BUSY`, a full disk) leaves the
/// entry `confirmed` in this run. The next `advance` finishes it, without a restart and without
/// asking GitHub again.
#[tokio::test]
async fn a_confirmation_cut_by_a_database_error_is_finished_at_the_next_advance() {
    use crate::replica::write_queue::{self, Next, Response};
    let w = world(2).await;
    set(&w.engine, 1, FieldRole::Status, Some("Done"));
    let state = &w.engine.storage.state;
    let Next::Due { id, .. } = write_queue::take_next(state, START).unwrap() else {
        panic!("the change is due");
    };
    let mut answer = project_item("P", 1, "Done", 0);
    answer.fields.insert("Prioridade".into(), "Baixa".into());
    answer.updated_at = START.to_iso();
    // Step 1 went through; step 2 failed with the database error.
    write_queue::mark_confirmed(state, id, Response::ProjectItem(answer)).unwrap();

    let next = w.engine.advance(Attention::Focused).await;

    assert_eq!(next.failed, []);
    assert_eq!(writes(&w.github), 0, "GitHub is not asked again");
    assert_eq!(queue_len(&w.engine), 0);
    let item = shown(&w.engine, 1);
    assert_eq!(
        (field(&item, "Status").as_deref(), item.write),
        (Some("Done"), None)
    );
}

/// A database error after an entry was taken leaves it `sending` in this run. The next `advance`
/// sends it again before anything queued after it, so the order holds.
#[tokio::test]
async fn a_send_cut_by_a_database_error_goes_again_before_the_later_ones() {
    use crate::model::IssueState;
    let w = world(2).await;
    set(&w.engine, 1, FieldRole::Status, Some("Done"));
    w.engine
        .execute(Action::SetIssueState {
            issue_id: "I_2".into(),
            state: IssueState::Closed,
        })
        .unwrap();
    crate::replica::write_queue::take_next(&w.engine.storage.state, START).unwrap();
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);

    w.engine.advance(Attention::Focused).await;

    assert_eq!(writes(&w.github), 1, "one send, then the queue waits");
    assert_eq!(
        shown(&w.engine, 1).write,
        Some(ItemWrite::Retrying {
            error: "could not reach GitHub: offline".into()
        }),
        "the stuck change went first"
    );
    let issue2 = w
        .engine
        .fetch(Entity::Issues, &["I_2".into()])
        .unwrap()
        .issues
        .pop()
        .unwrap();
    assert_eq!(issue2.write, Some(ItemWrite::Pending));

    w.clock.advance(2_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(
        w.github.project_item("P", &item_id(1)).unwrap().fields["Status"],
        "Done"
    );
    assert_eq!(
        w.github.issue_by_id("I_2").unwrap().state,
        IssueState::Closed
    );
}

/// ADR-0004: the GraphQL limit runs out in the middle of a batch of writes. The headers of each
/// write's answer say so, and the next write waits for the reset instead of being sent into a
/// rate limit.
#[tokio::test]
async fn writes_stop_when_a_write_empties_the_graphql_limit() {
    use crate::github::{RateReading, RateResource};
    use crate::model::IssueState;
    let w = world(5).await;
    forget_planning(&w.engine);
    let reset = Timestamp(START.0 + 3_600_000);
    w.github.set_rate_limit_after_writes(
        3,
        RateReading {
            resource: RateResource::Graphql,
            limit: 5_000,
            remaining: 0,
            used: 5_000,
            reset_at: reset,
        },
    );
    for n in 1..=5 {
        w.engine
            .execute(Action::SetIssueState {
                issue_id: format!("I_{n}"),
                state: IssueState::Closed,
            })
            .unwrap();
    }

    let held = w.engine.advance(Attention::Background).await;

    let state_writes = w
        .github
        .calls()
        .iter()
        .filter(|c| **c == "set_issue_state")
        .count();
    assert_eq!(state_writes, 3);
    assert_eq!(held.failed, [], "no write ran into the limit");
    let issue4 = w
        .engine
        .fetch(Entity::Issues, &["I_4".into()])
        .unwrap()
        .issues
        .pop()
        .unwrap();
    assert_eq!(issue4.write, Some(ItemWrite::Pending));
}
