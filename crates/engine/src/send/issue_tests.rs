//! Issue writes through the facade: editing the title and body, closing and reopening, and
//! creating an issue, with `FakeGithub` and a fake clock (ADR-0005, ADR-0008, decision log
//! 2026-12-11).

use super::tests::{START, World, forget_planning, open, queue_len, rename, world};
use super::{Action, ActionError, LOOKING_UP, RefusedCreate};
use crate::github::GithubError;
use crate::github::fake::scenario::repo;
use crate::model::{Issue, IssueState, ItemWrite};
use crate::{Attention, Changed, Created, Engine, Entity};

/// Issue `id` as the UI sees it, if shown. `fetch` and `snapshot` agree.
fn issue(engine: &Engine, id: &str) -> Option<Issue> {
    let from_snapshot = engine
        .snapshot()
        .unwrap()
        .issues
        .into_iter()
        .find(|i| i.node_id == id);
    let fetched = engine
        .fetch(Entity::Issues, &[id.to_string()])
        .unwrap()
        .issues;
    assert_eq!(
        fetched,
        from_snapshot.clone().into_iter().collect::<Vec<_>>()
    );
    from_snapshot
}

fn edit(engine: &Engine, n: u64, title: Option<&str>, body: Option<&str>) -> Changed {
    engine
        .execute(Action::EditIssue {
            issue_id: format!("I_{n}"),
            title: title.map(str::to_string),
            body: body.map(str::to_string),
        })
        .unwrap()
}

fn create(engine: &Engine) -> Changed {
    engine
        .execute(Action::CreateIssue {
            temporary_id: "new-1".into(),
            repo: repo(),
            title: "Crash on start".into(),
            body: "Steps".into(),
            planning: Default::default(),
            labels: vec![],
            replaces: None,
        })
        .unwrap()
}

const DISABLED: &str = "Issues are disabled for this repo";

/// Creates `new-1`, and GitHub refuses it.
async fn refused(w: &World) {
    w.github
        .fail_next_writes(vec![GithubError::Unexpected(DISABLED.into())]);
    create(&w.engine);
    w.engine.advance(Attention::Focused).await;
}

/// The writes and lookups since call `from`: the regular reads are left out.
fn calls_since(w: &World, from: usize) -> Vec<&'static str> {
    w.github.calls()[from..]
        .iter()
        .copied()
        .filter(|c| !c.starts_with("list_") && !c.starts_with("probe_"))
        .collect()
}

/// The created issues GitHub holds: never two for one create.
fn created_on_github(w: &World) -> usize {
    w.github.issues_titled(&repo(), "Crash on start").len()
}

/// ADR-0005 points 1 and 3 for an issue: the new text shows at once, GitHub's answer goes to the
/// cache, and nothing reads the issue again for it.
#[tokio::test]
async fn an_edit_shows_at_once_and_is_never_read_again() {
    let w = world(2).await;
    let calls = w.github.calls().len();

    let changed = edit(&w.engine, 1, Some("Renamed"), Some("New body"));

    assert_eq!(changed.issues, ["I_1"]);
    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!(
        (shown.title.as_str(), shown.body.as_str()),
        ("Renamed", "New body")
    );
    assert_eq!(shown.write, Some(ItemWrite::Pending));
    assert_eq!(calls_since(&w, calls), [] as [&str; 0], "no network yet");
    let reads = w.github.reads_of("I_1");

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(calls_since(&w, calls), ["edit_issue", "edit_issue"]);
    assert_eq!(sent.changed.issues, ["I_1"]);
    assert_eq!(queue_len(&w.engine), 0);
    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!(
        (shown.title.as_str(), shown.body.as_str()),
        ("Renamed", "New body")
    );
    assert_eq!(shown.write, None);
    assert_eq!(
        shown.updated_at,
        START.to_iso(),
        "GitHub's answer, with its date"
    );
    let remote = w.github.issue_by_id("I_1").unwrap();
    assert_eq!(
        (remote.title.as_str(), remote.body.as_str()),
        ("Renamed", "New body")
    );

    for _ in 0..2 {
        w.clock.advance(10_000);
        assert!(
            w.engine
                .advance(Attention::Focused)
                .await
                .changed
                .is_empty()
        );
    }
    assert_eq!(calls_since(&w, calls), ["edit_issue", "edit_issue"]);
    assert_eq!(w.github.reads_of("I_1"), reads, "no read of the issue");
}

/// Only the texts that differ from what is shown are sent; nothing differs, nothing is queued.
#[tokio::test]
async fn an_edit_sends_only_what_changed() {
    let w = world(1).await;

    assert!(edit(&w.engine, 1, Some("Issue 1"), Some("")).is_empty());
    assert_eq!(queue_len(&w.engine), 0);

    edit(&w.engine, 1, Some("Issue 1"), Some("Only the body"));
    assert_eq!(queue_len(&w.engine), 1);
}

#[tokio::test]
async fn an_issue_needs_a_title() {
    let w = world(1).await;
    let refused = w.engine.execute(Action::EditIssue {
        issue_id: "I_1".into(),
        title: Some("  ".into()),
        body: None,
    });
    assert!(
        matches!(refused, Err(ActionError::EmptyTitle)),
        "{refused:?}"
    );
    assert_eq!(queue_len(&w.engine), 0);
}

/// ADR-0005 point 4: GitHub refuses, the issue shows its own text again and the UI learns why.
#[tokio::test]
async fn a_refused_edit_rolls_back_and_says_why() {
    let w = world(1).await;
    w.github
        .fail_next_writes(vec![GithubError::Unexpected("Issue is locked".into())]);
    edit(&w.engine, 1, Some("Renamed"), None);

    let refused = w.engine.advance(Attention::Focused).await;

    assert_eq!(refused.changed.issues, ["I_1"]);
    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!(shown.title, "Issue 1");
    assert_eq!(
        shown.write,
        Some(ItemWrite::Rejected {
            reason: "Issue is locked".into()
        })
    );
}

/// ADR-0005 point 5: no answer to an edit is sent again, like a network failure: setting a text
/// twice does no harm.
#[tokio::test]
async fn an_edit_with_no_answer_is_sent_again() {
    let w = world(1).await;
    w.github.lose_next_answers(1);
    edit(&w.engine, 1, Some("Renamed"), None);

    let first = w.engine.advance(Attention::Focused).await;
    assert_eq!(first.failed.len(), 1);
    assert_eq!(first.next_wake, crate::clock::Timestamp(START.0 + 2_000));
    assert!(matches!(
        issue(&w.engine, "I_1").unwrap().write,
        Some(ItemWrite::Retrying { .. })
    ));

    w.clock.advance(2_000);
    w.engine.advance(Attention::Focused).await;
    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!((shown.title.as_str(), shown.write), ("Renamed", None));
}

/// architecture.md › Conflicts: the title and the body are separate fields. GitHub changed the
/// body first: GitHub's body wins and the new title still goes.
#[tokio::test]
async fn title_and_body_conflict_separately() {
    let w = world(1).await;
    w.clock.advance(30_000);
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);
    edit(&w.engine, 1, Some("Renamed"), Some("Mine"));
    let mut theirs = w.github.issue_by_id("I_1").unwrap();
    theirs.body = "Theirs".into();
    theirs.updated_at = crate::clock::Timestamp(START.0 + 20_000).to_iso();
    w.github.put_issue(theirs);
    // The send fails; this advance's read brings the body GitHub now holds.
    w.engine.advance(Attention::Focused).await;
    let calls = w.github.calls().len();

    w.clock.advance(2_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(calls_since(&w, calls), ["edit_issue"], "the title only");
    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!(
        (shown.title.as_str(), shown.body.as_str()),
        ("Renamed", "Theirs")
    );
    assert_eq!(
        shown.write,
        Some(ItemWrite::Rejected {
            reason: "Description was changed on GitHub first".into()
        })
    );
    assert_eq!(w.github.issue_by_id("I_1").unwrap().body, "Theirs");
}

#[tokio::test]
async fn an_issue_is_closed_and_reopened() {
    let w = world(1).await;
    // Without the repository's statuses, closing and reopening are the plain mutations; with
    // them they are status writes, in `planning_tests`.
    forget_planning(&w.engine);
    let calls = w.github.calls().len();
    let state = |state| Action::SetIssueState {
        issue_id: "I_1".into(),
        state,
    };

    w.engine.execute(state(IssueState::Closed)).unwrap();
    assert_eq!(issue(&w.engine, "I_1").unwrap().state, IssueState::Closed);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        w.github.issue_by_id("I_1").unwrap().state,
        IssueState::Closed
    );

    assert!(
        w.engine
            .execute(state(IssueState::Closed))
            .unwrap()
            .is_empty()
    );
    w.engine.execute(state(IssueState::Open)).unwrap();
    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        calls_since(&w, calls),
        ["set_issue_state", "set_issue_state"]
    );
    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!((shown.state, shown.write), (IssueState::Open, None));
    assert_eq!(w.github.issue_by_id("I_1").unwrap().state, IssueState::Open);
}

/// ADR-0011 decision 5: the new issue shows at once with its temporary id and number 0; then it
/// is sent, and the result lands in the cache without a read.
#[tokio::test]
async fn a_new_issue_shows_at_once_then_takes_githubs_number() {
    let w = world(2).await;
    let calls = w.github.calls().len();

    let changed = create(&w.engine);

    assert_eq!(changed.issues, ["new-1"]);
    let new = issue(&w.engine, "new-1").unwrap();
    assert_eq!((new.number, new.title.as_str()), (0, "Crash on start"));
    assert_eq!(new.write, Some(ItemWrite::Pending));
    assert_eq!(calls_since(&w, calls), [] as [&str; 0]);
    assert_eq!(w.engine.last_issue_repo().unwrap(), Some(repo()));

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(calls_since(&w, calls), ["create_issue"]);
    assert_eq!(
        sent.changed.created,
        [Created {
            temporary_id: "new-1".into(),
            node_id: "I_3".into()
        }]
    );
    assert!(sent.changed.issues.contains(&"I_3".to_string()));
    assert_eq!(issue(&w.engine, "new-1"), None);
    let created = issue(&w.engine, "I_3").unwrap();
    assert_eq!((created.number, created.write), (3, None));
    assert_eq!(queue_len(&w.engine), 0);

    let reads = w.github.reads_of("I_3");
    let calls = w.github.calls().len();
    w.clock.advance(10_000);
    assert!(
        w.engine
            .advance(Attention::Focused)
            .await
            .changed
            .is_empty()
    );
    assert_eq!(calls_since(&w, calls), [] as [&str; 0]);
    assert_eq!(w.github.reads_of("I_3"), reads);
}

/// A refused create keeps the typed text shown with GitHub's reason, and is never sent again.
#[tokio::test]
async fn a_refused_create_keeps_the_text() {
    let w = world(1).await;
    let calls = w.github.calls().len();
    w.github.fail_next_writes(vec![GithubError::Unexpected(
        "Issues are disabled for this repo".into(),
    )]);
    create(&w.engine);

    w.engine.advance(Attention::Focused).await;

    assert_eq!(calls_since(&w, calls), ["create_issue"]);
    let refused = issue(&w.engine, "new-1").unwrap();
    assert_eq!(refused.title, "Crash on start");
    assert_eq!(
        refused.write,
        Some(ItemWrite::Rejected {
            reason: "Issues are disabled for this repo".into()
        })
    );
    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(calls_since(&w, calls), ["create_issue"], "never sent again");
}

/// Decision log 2026-12-11: GitHub created the issue but the answer never came back. It is not
/// sent again: it is looked up by its exact text 5 s after the send and found, and a change
/// queued after it waits until then.
#[tokio::test]
async fn a_create_with_no_answer_is_looked_up_and_found() {
    let w = world(2).await;
    let calls = w.github.calls().len();
    w.github.lose_next_answers(1);
    w.github.set_lookup_lag(4_000);
    create(&w.engine);
    rename(&w.engine, 1, "Renamed");

    let lost = w.engine.advance(Attention::Focused).await;

    assert_eq!(calls_since(&w, calls), ["create_issue"]);
    assert_eq!(lost.failed.len(), 1);
    assert_eq!(lost.next_wake, crate::clock::Timestamp(START.0 + 5_000));
    assert_eq!(created_on_github(&w), 1, "GitHub has it already");
    assert_eq!(
        issue(&w.engine, "new-1").unwrap().write,
        Some(ItemWrite::Retrying {
            error: LOOKING_UP.into()
        })
    );

    w.clock.advance(4_999);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        calls_since(&w, calls),
        ["create_issue"],
        "nothing passes it"
    );

    w.clock.advance(1);
    let found = w.engine.advance(Attention::Focused).await;

    assert_eq!(
        calls_since(&w, calls),
        ["create_issue", "find_created_issue", "edit_issue"]
    );
    assert_eq!(created_on_github(&w), 1);
    assert_eq!(found.changed.created[0].node_id, "I_3");
    assert_eq!(issue(&w.engine, "I_3").unwrap().write, None);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(w.github.issue_by_id("I_1").unwrap().title, "Renamed");
}

/// GitHub's list is slow to show the issue: not found at 5 s, found at 30 s, never sent twice.
#[tokio::test]
async fn a_create_github_shows_late_is_found_at_the_second_look() {
    let w = world(1).await;
    let calls = w.github.calls().len();
    w.github.lose_next_answers(1);
    w.github.set_lookup_lag(10_000);
    create(&w.engine);
    w.engine.advance(Attention::Focused).await;

    w.clock.advance(5_000);
    w.engine.advance(Attention::Focused).await;
    w.clock.advance(25_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        calls_since(&w, calls),
        ["create_issue", "find_created_issue", "find_created_issue"]
    );
    assert_eq!(created_on_github(&w), 1);
    assert_eq!(issue(&w.engine, "I_2").unwrap().write, None);
}

/// This computer's clock is ahead of GitHub's: the issue's `created_at` is before the send time
/// pard noted, and it is still found, not sent twice.
#[tokio::test]
async fn a_create_is_found_when_this_clock_is_ahead_of_githubs() {
    let w = world(1).await;
    w.github.lose_next_answers(1);
    w.github.set_clock_behind(20_000);
    create(&w.engine);
    w.engine.advance(Attention::Focused).await;

    w.clock.advance(5_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(created_on_github(&w), 1);
    assert_eq!(issue(&w.engine, "I_2").unwrap().write, None);
}

/// The create never reached GitHub: looked up at 5 s and 30 s, not found, then sent once more.
#[tokio::test]
async fn a_create_not_found_is_sent_again_once() {
    let w = world(1).await;
    let calls = w.github.calls().len();
    w.github
        .fail_next_writes(vec![GithubError::NoAnswer("timed out".into())]);
    create(&w.engine);
    w.engine.advance(Attention::Focused).await;
    w.clock.advance(5_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(created_on_github(&w), 0);

    w.clock.advance(25_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        calls_since(&w, calls),
        [
            "create_issue",
            "find_created_issue",
            "find_created_issue",
            "create_issue"
        ]
    );
    assert_eq!(created_on_github(&w), 1);
    assert_eq!(issue(&w.engine, "I_2").unwrap().write, None);
}

/// A create sent again after its lookups is an ordinary send: a network failure waits and tries
/// again, and is never looked up.
#[tokio::test]
async fn a_create_sent_again_waits_like_any_send() {
    let w = world(1).await;
    w.github.fail_next_writes(vec![
        GithubError::NoAnswer("timed out".into()),
        GithubError::Network("offline".into()),
    ]);
    create(&w.engine);
    w.engine.advance(Attention::Focused).await;
    w.clock.advance(5_000);
    w.engine.advance(Attention::Focused).await;
    w.clock.advance(25_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        issue(&w.engine, "new-1").unwrap().write,
        Some(ItemWrite::Retrying {
            error: "could not reach GitHub: offline".into()
        })
    );
    w.clock.advance(2_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(created_on_github(&w), 1);
    assert_eq!(issue(&w.engine, "I_2").unwrap().write, None);
}

/// A restart does not send an `unknown` create blindly: it is looked up first.
#[tokio::test]
async fn a_create_with_no_answer_is_still_looked_up_after_a_restart() {
    let w = world(1).await;
    w.github.lose_next_answers(1);
    create(&w.engine);
    w.engine.advance(Attention::Focused).await;
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);
    let engine = open(&dir, &github, &clock);
    let calls = github.calls().len();

    clock.advance(5_000);
    engine.advance(Attention::Focused).await;

    let after: Vec<_> = github.calls()[calls..]
        .iter()
        .copied()
        .filter(|c| !c.starts_with("list_") && !c.starts_with("probe_"))
        .collect();
    assert_eq!(after, ["find_created_issue"]);
    assert_eq!(github.issues_titled(&repo(), "Crash on start").len(), 1);
}

/// A crash after the create was taken but before it was sent: it never left, so it is sent.
#[tokio::test]
async fn a_create_that_never_left_is_sent_after_a_restart() {
    let w = world(1).await;
    create(&w.engine);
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

    assert_eq!(github.issues_titled(&repo(), "Crash on start").len(), 1);
    assert_eq!(
        engine
            .storage
            .state
            .call(
                |c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r
                    .get::<_, i64>(0))
            )
            .unwrap(),
        0
    );
}

/// The new issue cannot be changed before GitHub knows it, and a temporary id names one issue.
#[tokio::test]
async fn a_new_issue_is_not_changed_before_it_exists() {
    let w = world(1).await;
    create(&w.engine);

    let edit = w.engine.execute(Action::EditIssue {
        issue_id: "new-1".into(),
        title: Some("Other".into()),
        body: None,
    });
    assert!(
        matches!(edit, Err(ActionError::NotCreatedYet(_))),
        "{edit:?}"
    );
    let again = w.engine.execute(Action::CreateIssue {
        temporary_id: "new-1".into(),
        repo: repo(),
        title: "Other".into(),
        body: String::new(),
        planning: Default::default(),
        labels: vec![],
        replaces: None,
    });
    assert!(
        matches!(again, Err(ActionError::BadTemporaryId(_))),
        "{again:?}"
    );
    let bad = w.engine.execute(Action::CreateIssue {
        temporary_id: "I_9".into(),
        repo: repo(),
        title: "Other".into(),
        body: String::new(),
        planning: Default::default(),
        labels: vec![],
        replaces: None,
    });
    assert!(
        matches!(bad, Err(ActionError::BadTemporaryId(_))),
        "{bad:?}"
    );
    assert_eq!(queue_len(&w.engine), 1);
}

/// Decision log 2026-12-11 (a refused create): the form comes back with everything the issue was
/// made with, and GitHub's reason. Only for a create GitHub refused.
#[tokio::test]
async fn a_refused_create_is_read_back_for_the_form() {
    let w = world(1).await;
    assert_eq!(w.engine.refused_create("new-1").unwrap(), None);
    create(&w.engine);
    assert_eq!(
        w.engine.refused_create("new-1").unwrap(),
        None,
        "not refused yet"
    );
    w.github
        .fail_next_writes(vec![GithubError::Unexpected(DISABLED.into())]);

    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        w.engine.refused_create("new-1").unwrap(),
        Some(RefusedCreate {
            repo: repo(),
            title: "Crash on start".into(),
            body: "Steps".into(),
            planning: Default::default(),
            labels: vec![],
            reason: DISABLED.into(),
        })
    );
    assert_eq!(w.engine.refused_create("I_1").unwrap(), None);
}

/// Nothing typed is lost on restart: a refused create stays in `state.db`, while the other
/// refusals are still forgotten on open.
#[tokio::test]
async fn a_refused_create_outlives_a_restart_and_other_refusals_do_not() {
    let w = world(1).await;
    w.github.fail_next_writes(vec![
        GithubError::Unexpected("Issue is locked".into()),
        GithubError::Unexpected(DISABLED.into()),
    ]);
    edit(&w.engine, 1, Some("Locked"), None);
    create(&w.engine);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(queue_len(&w.engine), 1 + 1);
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);

    let engine = open(&dir, &github, &clock);

    assert_eq!(issue(&engine, "I_1").unwrap().write, None);
    assert_eq!(
        issue(&engine, "new-1").unwrap().write,
        Some(ItemWrite::Rejected {
            reason: DISABLED.into()
        })
    );
    assert_eq!(
        engine.refused_create("new-1").unwrap().unwrap().title,
        "Crash on start"
    );
    assert_eq!(queue_len(&engine), 1);
}

/// Delete on a refused new issue: it leaves with its text. A create not refused, and an issue on
/// GitHub, cannot be discarded.
#[tokio::test]
async fn a_refused_create_is_discarded() {
    let w = world(1).await;
    create(&w.engine);
    for id in ["new-1", "I_1", "new-9"] {
        let early = w.engine.execute(Action::DiscardCreate {
            issue_id: id.into(),
        });
        assert!(
            matches!(early, Err(ActionError::NotRefused(_))),
            "{early:?}"
        );
    }
    assert_eq!(queue_len(&w.engine), 1);
    w.github
        .fail_next_writes(vec![GithubError::Unexpected(DISABLED.into())]);
    w.engine.advance(Attention::Focused).await;

    let changed = w
        .engine
        .execute(Action::DiscardCreate {
            issue_id: "new-1".into(),
        })
        .unwrap();

    assert_eq!(changed.issues, ["new-1"]);
    assert_eq!(issue(&w.engine, "new-1"), None);
    assert_eq!(w.engine.refused_create("new-1").unwrap(), None);
    assert_eq!(queue_len(&w.engine), 0);
}

/// Created again from the form: a new create, and the refused one leaves the queue in the same
/// step, so the issue never shows twice and a crash keeps one or the other.
#[tokio::test]
async fn a_create_made_again_replaces_the_refused_one() {
    let w = world(1).await;
    refused(&w).await;
    let calls = w.github.calls().len();

    let changed = w
        .engine
        .execute(Action::CreateIssue {
            temporary_id: "new-2".into(),
            repo: repo(),
            title: "Crash on start".into(),
            body: "Steps".into(),
            planning: Default::default(),
            labels: vec![],
            replaces: Some("new-1".into()),
        })
        .unwrap();

    assert_eq!(changed.issues, ["new-2", "new-1"]);
    assert_eq!(issue(&w.engine, "new-1"), None);
    assert_eq!(
        issue(&w.engine, "new-2").unwrap().write,
        Some(ItemWrite::Pending)
    );
    assert_eq!(queue_len(&w.engine), 1);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(calls_since(&w, calls), ["create_issue"]);
    assert_eq!(created_on_github(&w), 1);
    assert_eq!(queue_len(&w.engine), 0);
}

/// Only a refused create can be replaced; otherwise nothing is queued.
#[tokio::test]
async fn only_a_refused_create_is_replaced() {
    let w = world(1).await;
    create(&w.engine);
    for replaced in ["new-1", "I_1"] {
        let again = w.engine.execute(Action::CreateIssue {
            temporary_id: "new-2".into(),
            repo: repo(),
            title: "Other".into(),
            body: String::new(),
            planning: Default::default(),
            labels: vec![],
            replaces: Some(replaced.into()),
        });
        assert!(
            matches!(again, Err(ActionError::NotRefused(_))),
            "{again:?}"
        );
    }
    assert_eq!(queue_len(&w.engine), 1);
}
