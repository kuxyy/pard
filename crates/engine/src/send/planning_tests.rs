//! An issue's own planning through the facade (ADR-0012, ADR-0005, ADR-0008): status, priority,
//! effort and milestone shown at once, sent, confirmed and never read again; conflicts, batches
//! and creating with everything picked.

use std::sync::Arc;

use super::tests::{START, open, queue_len};
use super::{Action, ActionError, LOOKING_UP};
use crate::clock::{FakeClock, Timestamp};
use crate::github::fake::scenario::{issue, repo};
use crate::github::{FakeGithub, GithubError, PlanningOp};
use crate::model::{Issue, IssueState, ItemWrite, Label, RemoteIssue, RepoRef};
use crate::planning::{
    IssueMilestone, IssueStatus, NewIssuePlanning, PlanningChange, PlanningField, PlanningOption,
    RepoPlanning, StatusCategory,
};
use crate::releases::RepoMilestone;
use crate::{Attention, Engine, Entity, Sources};

struct World {
    dir: tempfile::TempDir,
    github: Arc<FakeGithub>,
    clock: Arc<FakeClock>,
    engine: Engine,
}

fn field(tag: &str, name: &str, options: &[&str]) -> PlanningField {
    PlanningField {
        id: format!("F_{tag}_{name}"),
        options: options
            .iter()
            .map(|o| PlanningOption {
                id: format!("O_{tag}_{name}_{o}"),
                name: (*o).into(),
                color: "PINK".into(),
            })
            .collect(),
    }
}

/// What the owner `tag` offers: GitHub's statuses, and Priority and Effort with ids of its own.
fn offers(repo: &RepoRef, tag: &str) -> RepoPlanning {
    RepoPlanning {
        repo: repo.clone(),
        in_organization: false,
        statuses: crate::github::fake::planning::default_statuses(),
        priority: Some(field(tag, "Priority", &["Urgent", "High", "Medium", "Low"])),
        effort: Some(field(tag, "Effort", &["High", "Medium", "Low"])),
    }
}

fn milestone(repo: &RepoRef, number: u64, title: &str) -> RepoMilestone {
    RepoMilestone {
        node_id: format!("M_{}_{number}", repo.name),
        repo: repo.clone(),
        number,
        title: title.into(),
        description: String::new(),
        state: "open".into(),
        due_on: None,
        open_issues: 0,
        closed_issues: 0,
        updated_at: START.to_iso(),
    }
}

fn planned(n: u64) -> RemoteIssue {
    let mut i = issue(n, 0);
    i.planning.status = Some(IssueStatus {
        name: "Todo".into(),
        category: StatusCategory::Planned,
    });
    i.planning.priority = Some("Low".into());
    i.planning.effort = Some("Medium".into());
    i.planning.milestone = Some(IssueMilestone {
        number: 1,
        title: "v1".into(),
    });
    i
}

async fn start(
    dir: &tempfile::TempDir,
    github: &Arc<FakeGithub>,
    clock: &Arc<FakeClock>,
) -> Engine {
    let engine = open(dir, github, clock);
    set_repos(&engine, vec![repo()]).await;
    engine
}

async fn set_repos(engine: &Engine, repos: Vec<RepoRef>) {
    engine.set_sources(Sources { repos }).await.unwrap();
    let first = engine.advance(Attention::Focused).await;
    assert_eq!(first.failed, []);
}

/// Issues 1 to `n` of kuxyy/pard: Todo, priority Low, effort Medium, milestone `v1`; the
/// milestone `v2` exists too. Everything was read once.
async fn world(n: u64) -> World {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    github.set_repo_planning(offers(&repo(), "a"));
    github.put_milestone(milestone(&repo(), 1, "v1"));
    github.put_milestone(milestone(&repo(), 2, "v2"));
    for number in 1..=n {
        github.put_issue(planned(number));
    }
    let engine = start(&dir, &github, &clock).await;
    World {
        dir,
        github,
        clock,
        engine,
    }
}

fn shown(engine: &Engine, id: &str) -> Option<Issue> {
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

fn change(engine: &Engine, ids: &[&str], change: PlanningChange) -> Result<(), ActionError> {
    engine
        .execute(Action::SetIssuePlanning {
            issue_ids: ids.iter().map(|i| (*i).to_string()).collect(),
            change,
        })
        .map(|_| ())
}

/// The writes and lookups since call `from`: the regular reads are left out.
fn calls_since(w: &World, from: usize) -> Vec<&'static str> {
    w.github.calls()[from..]
        .iter()
        .copied()
        .filter(|c| !c.starts_with("list_") && !c.starts_with("probe_"))
        .collect()
}

fn status(name: &str) -> PlanningChange {
    PlanningChange::Status(name.into())
}

fn priority(name: &str) -> PlanningChange {
    PlanningChange::Priority(Some(name.into()))
}

/// ADR-0005 points 1 and 3 for each of the four: the new value shows at once, one write goes,
/// GitHub's answer lands in the cache and nothing reads the issue again for it.
async fn shows_sends_and_never_rereads(
    what: PlanningChange,
    expect: impl Fn(&Issue) -> bool,
    github_has: impl Fn(&RemoteIssue) -> bool,
) {
    let w = world(2).await;
    let calls = w.github.calls().len();
    let reads = w.github.reads_of("I_1");

    change(&w.engine, &["I_1"], what).unwrap();

    let at_once = shown(&w.engine, "I_1").unwrap();
    assert!(expect(&at_once), "{at_once:?}");
    assert_eq!(at_once.write, Some(ItemWrite::Pending));
    assert!(!expect(&shown(&w.engine, "I_2").unwrap()), "only I_1");
    assert_eq!(calls_since(&w, calls), [] as [&str; 0], "no network yet");

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(calls_since(&w, calls), ["set_issue_planning"]);
    assert_eq!(queue_len(&w.engine), 0);
    let confirmed = shown(&w.engine, "I_1").unwrap();
    assert!(expect(&confirmed), "{confirmed:?}");
    assert_eq!(confirmed.write, None);
    assert!(github_has(&w.github.issue_by_id("I_1").unwrap()));
    assert_eq!(w.github.reads_of("I_1"), reads, "never read again");
}

#[tokio::test]
async fn a_status_change_shows_at_once_is_sent_and_never_read_again() {
    shows_sends_and_never_rereads(
        status("In progress"),
        |i| {
            i.planning.status
                == Some(IssueStatus {
                    name: "In progress".into(),
                    category: StatusCategory::Started,
                })
        },
        |i| {
            i.planning
                .status
                .as_ref()
                .is_some_and(|s| s.name == "In progress")
        },
    )
    .await;
}

#[tokio::test]
async fn a_priority_change_shows_at_once_is_sent_and_never_read_again() {
    shows_sends_and_never_rereads(
        priority("Urgent"),
        |i| i.planning.priority.as_deref() == Some("Urgent"),
        |i| i.planning.priority.as_deref() == Some("Urgent"),
    )
    .await;
}

#[tokio::test]
async fn an_effort_change_shows_at_once_is_sent_and_never_read_again() {
    shows_sends_and_never_rereads(
        PlanningChange::Effort(Some("High".into())),
        |i| i.planning.effort.as_deref() == Some("High"),
        |i| i.planning.effort.as_deref() == Some("High"),
    )
    .await;
}

#[tokio::test]
async fn a_milestone_change_shows_at_once_is_sent_and_never_read_again() {
    shows_sends_and_never_rereads(
        PlanningChange::Milestone(Some("v2".into())),
        |i| {
            i.planning.milestone
                == Some(IssueMilestone {
                    number: 2,
                    title: "v2".into(),
                })
        },
        |i| {
            i.planning
                .milestone
                .as_ref()
                .is_some_and(|m| m.title == "v2")
        },
    )
    .await;
}

#[tokio::test]
async fn priority_effort_and_milestone_are_cleared() {
    let w = world(1).await;

    for what in [
        PlanningChange::Priority(None),
        PlanningChange::Effort(None),
        PlanningChange::Milestone(None),
    ] {
        change(&w.engine, &["I_1"], what).unwrap();
    }
    let at_once = shown(&w.engine, "I_1").unwrap();
    assert_eq!(
        (
            at_once.planning.priority,
            at_once.planning.effort,
            at_once.planning.milestone
        ),
        (None, None, None)
    );
    for _ in 0..3 {
        w.engine.advance(Attention::Focused).await;
    }

    let remote = w.github.issue_by_id("I_1").unwrap();
    assert_eq!(
        (
            &remote.planning.priority,
            &remote.planning.effort,
            &remote.planning.milestone
        ),
        (&None, &None, &None)
    );
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(shown(&w.engine, "I_1").unwrap().planning, remote.planning);
    let writes = w.github.planning_writes();
    assert!(
        writes.iter().any(|c| c.op
            == PlanningOp::Field {
                field_id: "F_a_Priority".into(),
                option_id: None
            }),
        "clearing a field names the field: {writes:?}"
    );
}

/// Clearing what an issue does not show asks nothing of GitHub.
#[tokio::test]
async fn clearing_what_is_empty_queues_nothing() {
    let w = world(1).await;
    change(&w.engine, &["I_1"], PlanningChange::Priority(None)).unwrap();
    w.engine.advance(Attention::Focused).await;
    let calls = w.github.calls().len();

    change(&w.engine, &["I_1"], PlanningChange::Priority(None)).unwrap();

    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(calls_since(&w, calls), [] as [&str; 0]);
}

#[tokio::test]
async fn an_issue_that_already_shows_the_value_queues_nothing() {
    let w = world(1).await;
    change(&w.engine, &["I_1"], priority("low")).unwrap();
    change(&w.engine, &["I_1"], status("Todo")).unwrap();
    assert_eq!(queue_len(&w.engine), 0);
}

/// ADR-0012: closing and reopening follow the status. The overlay shows the open or closed
/// state the status means before GitHub answers, and the cache holds GitHub's after.
#[tokio::test]
async fn done_and_not_planned_close_and_todo_reopens() {
    let w = world(1).await;
    for (name, closed) in [
        ("Done", true),
        ("Todo", false),
        ("Not planned", true),
        ("In review", false),
    ] {
        change(&w.engine, &["I_1"], status(name)).unwrap();
        let at_once = shown(&w.engine, "I_1").unwrap();
        assert_eq!(
            at_once.state == IssueState::Closed,
            closed,
            "{name} before the answer"
        );
        w.engine.advance(Attention::Focused).await;
        let after = shown(&w.engine, "I_1").unwrap();
        assert_eq!(after.state == IssueState::Closed, closed, "{name} after");
        assert_eq!(after.planning.status.unwrap().name, name);
        assert_eq!(
            w.github.issue_by_id("I_1").unwrap().state == IssueState::Closed,
            closed
        );
        w.clock.advance(1_000);
    }
}

#[tokio::test]
async fn closing_and_reopening_become_status_writes() {
    let w = world(1).await;
    let calls = w.github.calls().len();

    w.engine
        .execute(Action::SetIssueState {
            issue_id: "I_1".into(),
            state: IssueState::Closed,
        })
        .unwrap();
    let at_once = shown(&w.engine, "I_1").unwrap();
    assert_eq!(at_once.state, IssueState::Closed);
    assert_eq!(at_once.planning.status.unwrap().name, "Done");
    w.engine.advance(Attention::Focused).await;
    w.clock.advance(1_000);
    w.engine
        .execute(Action::SetIssueState {
            issue_id: "I_1".into(),
            state: IssueState::Open,
        })
        .unwrap();
    assert_eq!(
        shown(&w.engine, "I_1")
            .unwrap()
            .planning
            .status
            .unwrap()
            .name,
        "Backlog",
        "Draft is also backlog but is skipped"
    );
    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        calls_since(&w, calls),
        ["set_issue_planning", "set_issue_planning"]
    );
    let remote = w.github.issue_by_id("I_1").unwrap();
    assert_eq!(remote.state, IssueState::Open);
    assert_eq!(remote.planning.status.unwrap().name, "Backlog");
}

/// A repository whose options were never read: the engine has nothing to plan with.
async fn without_options() -> (tempfile::TempDir, Arc<FakeGithub>, Arc<FakeClock>, Engine) {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    github.put_issue(issue(1, 0));
    github.hide_planning(&repo());
    let engine = start(&dir, &github, &clock).await;
    (dir, github, clock, engine)
}

#[tokio::test]
async fn without_known_statuses_closing_is_sent_as_before() {
    let (_dir, github, _clock, engine) = without_options().await;
    assert_eq!(engine.snapshot().unwrap().planning, []);

    engine
        .execute(Action::SetIssueState {
            issue_id: "I_1".into(),
            state: IssueState::Closed,
        })
        .unwrap();
    engine.advance(Attention::Focused).await;

    assert!(github.calls().contains(&"set_issue_state"));
    assert!(!github.calls().contains(&"set_issue_planning"));
    assert_eq!(shown(&engine, "I_1").unwrap().state, IssueState::Closed);
}

#[tokio::test]
async fn a_repository_whose_options_were_never_read_queues_nothing() {
    let (_dir, _github, _clock, engine) = without_options().await;

    let refused = change(&engine, &["I_1"], status("Todo"));

    assert_eq!(
        refused.unwrap_err().to_string(),
        "kuxyy/pard has no planning options read yet"
    );
    assert_eq!(queue_len(&engine), 0);
}

/// 45 issues of two owners, whose option ids differ: batches of at most 20, each alias with
/// the ids of its own owner.
#[tokio::test]
async fn forty_five_issues_of_two_owners_go_in_batches_of_twenty_with_their_own_ids() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    let (one, two) = (RepoRef::new("alice", "x"), RepoRef::new("bob", "y"));
    github.set_repo_planning(offers(&one, "alice"));
    github.set_repo_planning(offers(&two, "bob"));
    let mut ids = Vec::new();
    for n in 1..=45u64 {
        let mut i = issue(n, 0);
        i.repo = if n <= 23 { one.clone() } else { two.clone() };
        github.put_issue(i);
        ids.push(format!("I_{n}"));
    }
    let engine = open(&dir, &github, &clock);
    set_repos(&engine, vec![one, two]).await;
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();

    change(&engine, &refs, priority("High")).unwrap();
    let sent = engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(github.issue_batch_sizes(), [20, 20, 5]);
    let writes = github.planning_writes();
    assert_eq!(writes.len(), 45);
    for write in writes {
        let owner = if write.repo.owner == "alice" {
            "alice"
        } else {
            "bob"
        };
        assert_eq!(
            write.op,
            PlanningOp::Field {
                field_id: format!("F_{owner}_Priority"),
                option_id: Some(format!("O_{owner}_Priority_High")),
            },
            "{}",
            write.issue_id
        );
    }
    assert_eq!(queue_len(&engine), 0);
}

#[tokio::test]
async fn one_bad_alias_refuses_only_its_issue() {
    let w = world(3).await;
    change(&w.engine, &["I_1", "I_2", "I_3"], priority("Urgent")).unwrap();
    w.github
        .fail_next_batch_aliases([(1, GithubError::Unexpected("Issue is locked".into()))]);

    w.engine.advance(Attention::Focused).await;

    let issue = |n: u64| shown(&w.engine, &format!("I_{n}")).unwrap();
    assert_eq!(issue(1).planning.priority.as_deref(), Some("Urgent"));
    assert_eq!(issue(3).planning.priority.as_deref(), Some("Urgent"));
    let refused = issue(2);
    assert_eq!(refused.planning.priority.as_deref(), Some("Low"));
    assert!(
        matches!(refused.write, Some(ItemWrite::Rejected { .. })),
        "{:?}",
        refused.write
    );
}

/// One milestone over two repositories that spell it differently is one choice on screen, so it
/// is one here too; each issue gets its own repository's.
#[tokio::test]
async fn a_milestone_is_found_in_each_repository_whatever_its_case() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    let (one, two) = (RepoRef::new("alice", "x"), RepoRef::new("bob", "y"));
    github.put_milestone(milestone(&one, 1, "Beta"));
    github.put_milestone(milestone(&two, 7, "beta"));
    for (n, repo) in [(1u64, &one), (2, &two)] {
        let mut i = issue(n, 0);
        i.repo = repo.clone();
        github.put_issue(i);
    }
    let engine = open(&dir, &github, &clock);
    set_repos(&engine, vec![one, two]).await;

    change(
        &engine,
        &["I_1", "I_2"],
        PlanningChange::Milestone(Some("Beta".into())),
    )
    .unwrap();

    let of = |id: &str| shown(&engine, id).unwrap().planning.milestone.unwrap();
    assert_eq!((of("I_1").number, of("I_1").title.as_str()), (1, "Beta"));
    assert_eq!((of("I_2").number, of("I_2").title.as_str()), (7, "beta"));
}

/// Clearing has nothing to ask of a repository without the field, so it does not stop the others.
#[tokio::test]
async fn clearing_skips_an_issue_whose_repository_lacks_the_field() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    let (one, two) = (RepoRef::new("alice", "x"), RepoRef::new("bob", "y"));
    github.set_repo_planning(offers(&one, "alice"));
    let mut bare = offers(&two, "bob");
    bare.effort = None;
    github.set_repo_planning(bare);
    let mut sized = planned(1);
    sized.repo = one.clone();
    github.put_issue(sized);
    let mut plain = issue(2, 0);
    plain.repo = two.clone();
    github.put_issue(plain);
    let engine = open(&dir, &github, &clock);
    set_repos(&engine, vec![one, two]).await;

    change(&engine, &["I_1", "I_2"], PlanningChange::Effort(None)).unwrap();

    assert_eq!(queue_len(&engine), 1);
    assert_eq!(shown(&engine, "I_1").unwrap().planning.effort, None);
}

/// All or nothing: a repository without the option stops the whole action, and the error names
/// the repository and what it lacks.
#[tokio::test]
async fn something_a_repository_lacks_queues_nothing_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    let (one, two) = (RepoRef::new("alice", "x"), RepoRef::new("bob", "y"));
    github.set_repo_planning(offers(&one, "alice"));
    let mut bare = offers(&two, "bob");
    bare.effort = None;
    github.set_repo_planning(bare);
    for (n, r) in [(1, &one), (2, &two)] {
        let mut i = issue(n, 0);
        i.repo = r.clone();
        github.put_issue(i);
    }
    let engine = open(&dir, &github, &clock);
    set_repos(&engine, vec![one, two]).await;
    let both = ["I_1", "I_2"];
    let errors = [
        (
            change(&engine, &both, PlanningChange::Effort(Some("High".into()))),
            "bob/y has no Effort field",
        ),
        (
            change(&engine, &["I_1"], priority("Someday")),
            "alice/x has no Priority option Someday",
        ),
        (
            change(&engine, &["I_1"], status("Shipping")),
            "alice/x has no status Shipping",
        ),
        (
            change(&engine, &["I_1"], status("Duplicate")),
            "alice/x has no status Duplicate",
        ),
        (
            change(
                &engine,
                &["I_1"],
                PlanningChange::Milestone(Some("v9".into())),
            ),
            "alice/x has no milestone v9",
        ),
    ];
    for (result, message) in errors {
        assert_eq!(result.unwrap_err().to_string(), message);
    }
    assert_eq!(queue_len(&engine), 0);
}

#[tokio::test]
async fn an_unknown_issue_is_refused_and_an_empty_action_does_nothing() {
    let w = world(1).await;
    assert!(matches!(
        change(&w.engine, &["I_404"], status("Todo")),
        Err(ActionError::UnknownIssue(_))
    ));
    change(&w.engine, &[], status("Todo")).unwrap();
    assert_eq!(queue_len(&w.engine), 0);
}

/// Conflicts, per field, against the value shown when the change was made (ADR-0005 point 4):
/// GitHub changed the priority first, so GitHub's wins and the refusal says so.
#[tokio::test]
async fn a_value_changed_on_github_first_wins_and_says_so() {
    let w = world(1).await;
    w.clock.advance(30_000);
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);
    change(&w.engine, &["I_1"], priority("High")).unwrap();
    let mut theirs = w.github.issue_by_id("I_1").unwrap();
    theirs.planning.priority = Some("Urgent".into());
    theirs.updated_at = Timestamp(START.0 + 20_000).to_iso();
    w.github.put_issue(theirs);
    // The send fails; this advance's read brings the priority GitHub now holds.
    w.engine.advance(Attention::Focused).await;
    let calls = w.github.calls().len();

    w.clock.advance(2_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(calls_since(&w, calls), [] as [&str; 0], "nothing is sent");
    let shown = shown(&w.engine, "I_1").unwrap();
    assert_eq!(shown.planning.priority.as_deref(), Some("Urgent"));
    assert!(
        matches!(&shown.write, Some(ItemWrite::Rejected { reason }) if reason.contains("Priority")),
        "{:?}",
        shown.write
    );
}

#[tokio::test]
async fn a_value_cleared_on_github_first_wins_too() {
    let w = world(1).await;
    w.clock.advance(30_000);
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);
    change(
        &w.engine,
        &["I_1"],
        PlanningChange::Milestone(Some("v2".into())),
    )
    .unwrap();
    let mut theirs = w.github.issue_by_id("I_1").unwrap();
    theirs.planning.milestone = None;
    theirs.updated_at = Timestamp(START.0 + 20_000).to_iso();
    w.github.put_issue(theirs);
    w.engine.advance(Attention::Focused).await;

    w.clock.advance(2_000);
    w.engine.advance(Attention::Focused).await;

    let shown = shown(&w.engine, "I_1").unwrap();
    assert_eq!(shown.planning.milestone, None);
    assert!(
        matches!(&shown.write, Some(ItemWrite::Rejected { reason }) if reason.contains("Milestone")),
        "{:?}",
        shown.write
    );
}

/// A change made on top of a refused one is compared with what GitHub held before it.
#[tokio::test]
async fn a_refused_first_change_hands_its_base_to_the_second() {
    let w = world(1).await;
    change(&w.engine, &["I_1"], priority("High")).unwrap();
    change(&w.engine, &["I_1"], priority("Medium")).unwrap();
    w.github
        .fail_next_writes(vec![GithubError::Unexpected("Issue is locked".into())]);

    w.engine.advance(Attention::Focused).await;
    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        w.github
            .issue_by_id("I_1")
            .unwrap()
            .planning
            .priority
            .as_deref(),
        Some("Medium"),
        "the second was compared with Low, not with the High GitHub never held"
    );
    assert_eq!(queue_len(&w.engine), 0);
    let shown = shown(&w.engine, "I_1").unwrap();
    assert_eq!(shown.planning.priority.as_deref(), Some("Medium"));
}

#[tokio::test]
async fn a_change_is_sent_again_after_the_network_fails() {
    let w = world(1).await;
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);
    change(&w.engine, &["I_1"], status("Done")).unwrap();

    let first = w.engine.advance(Attention::Focused).await;

    assert_eq!(first.failed.len(), 1);
    assert_eq!(first.next_wake, Timestamp(START.0 + 2_000));
    assert!(matches!(
        shown(&w.engine, "I_1").unwrap().write,
        Some(ItemWrite::Retrying { .. })
    ));
    w.clock.advance(2_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        w.github
            .issue_by_id("I_1")
            .unwrap()
            .planning
            .status
            .unwrap()
            .name,
        "Done"
    );
    assert_eq!(shown(&w.engine, "I_1").unwrap().write, None);
}

#[tokio::test]
async fn a_queued_change_survives_a_restart() {
    let w = world(1).await;
    change(
        &w.engine,
        &["I_1"],
        PlanningChange::Effort(Some("Low".into())),
    )
    .unwrap();
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);
    let engine = open(&dir, &github, &clock);
    assert_eq!(
        shown(&engine, "I_1").unwrap().planning.effort.as_deref(),
        Some("Low")
    );

    engine.advance(Attention::Focused).await;

    assert_eq!(
        github
            .issue_by_id("I_1")
            .unwrap()
            .planning
            .effort
            .as_deref(),
        Some("Low")
    );
    assert_eq!(queue_len(&engine), 0);
}

// ---- creating ----

fn new_issue(planning: NewIssuePlanning, labels: &[&str]) -> Action {
    Action::CreateIssue {
        temporary_id: "new-1".into(),
        repo: repo(),
        title: "Crash on start".into(),
        body: "Steps".into(),
        planning,
        labels: labels.iter().map(|l| (*l).to_string()).collect(),
        replaces: None,
    }
}

fn everything() -> NewIssuePlanning {
    NewIssuePlanning {
        status: Some("In progress".into()),
        priority: Some("Urgent".into()),
        effort: Some("High".into()),
        milestone: Some("v2".into()),
    }
}

fn bug_label(w: &World) {
    w.github.put_repo_labels(
        repo(),
        vec![Label {
            name: "bug".into(),
            color: "d73a4a".into(),
        }],
    );
}

#[tokio::test]
async fn a_new_issue_is_created_with_everything_in_one_call() {
    let w = world(1).await;
    bug_label(&w);
    let calls = w.github.calls().len();

    w.engine.execute(new_issue(everything(), &["bug"])).unwrap();

    let at_once = shown(&w.engine, "new-1").unwrap();
    assert_eq!(
        at_once.planning.status.as_ref().unwrap().name,
        "In progress"
    );
    assert_eq!(at_once.planning.priority.as_deref(), Some("Urgent"));
    assert_eq!(at_once.planning.effort.as_deref(), Some("High"));
    assert_eq!(at_once.planning.milestone.as_ref().unwrap().number, 2);
    assert_eq!(at_once.labels[0].name, "bug");
    assert_eq!(queue_len(&w.engine), 1, "one entry for the whole create");

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(
        calls_since(&w, calls),
        ["create_issue"],
        "one call, nothing after"
    );
    let created = w.github.issues_titled(&repo(), "Crash on start");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].planning.priority.as_deref(), Some("Urgent"));
    assert_eq!(created[0].planning.effort.as_deref(), Some("High"));
    assert_eq!(created[0].labels[0].name, "bug");
    assert_eq!(created[0].planning.milestone.as_ref().unwrap().title, "v2");
    let real = shown(&w.engine, &created[0].node_id).unwrap();
    assert_eq!(real.planning, created[0].planning);
    assert!(shown(&w.engine, "new-1").is_none());
}

#[tokio::test]
async fn nothing_picked_sends_no_status_and_shows_backlog_once_confirmed() {
    let w = world(1).await;

    w.engine
        .execute(new_issue(NewIssuePlanning::default(), &[]))
        .unwrap();
    assert_eq!(shown(&w.engine, "new-1").unwrap().planning.status, None);
    w.engine.advance(Attention::Focused).await;

    let created = w.github.issues_titled(&repo(), "Crash on start");
    let real = shown(&w.engine, &created[0].node_id).unwrap();
    assert_eq!(real.planning.status.unwrap().name, "Backlog");
    assert_eq!(real.state, IssueState::Open);
}

#[tokio::test]
async fn creating_with_a_closing_status_shows_closed() {
    let w = world(1).await;
    let planning = NewIssuePlanning {
        status: Some("Done".into()),
        ..NewIssuePlanning::default()
    };

    w.engine.execute(new_issue(planning, &[])).unwrap();

    assert_eq!(shown(&w.engine, "new-1").unwrap().state, IssueState::Closed);
}

#[tokio::test]
async fn a_create_with_something_the_repository_lacks_queues_nothing() {
    let w = world(1).await;
    let planning = NewIssuePlanning {
        priority: Some("Someday".into()),
        ..NewIssuePlanning::default()
    };

    let refused = w.engine.execute(new_issue(planning, &[]));

    assert_eq!(
        refused.unwrap_err().to_string(),
        "kuxyy/pard has no Priority option Someday"
    );
    assert_eq!(queue_len(&w.engine), 0);
}

#[tokio::test]
async fn a_refused_create_gives_back_every_pick() {
    let w = world(1).await;
    bug_label(&w);
    w.github
        .fail_next_writes(vec![GithubError::Unexpected("Issues are disabled".into())]);
    w.engine.execute(new_issue(everything(), &["bug"])).unwrap();
    w.engine.advance(Attention::Focused).await;

    let back = w.engine.refused_create("new-1").unwrap().unwrap();

    assert_eq!(back.planning, everything());
    assert_eq!(back.labels, ["bug"]);
}

/// Planning changed while the create waited is part of what the user made: the form gets it
/// back, also after a restart, and it leaves with the refused create.
#[tokio::test]
async fn a_refused_create_takes_the_planning_changed_while_it_waited() {
    let refused = async || {
        let w = world(1).await;
        w.github
            .fail_next_writes(vec![GithubError::Unexpected("Issues are disabled".into())]);
        w.engine.execute(new_issue(everything(), &[])).unwrap();
        change(&w.engine, &["new-1"], priority("High")).unwrap();
        change(&w.engine, &["new-1"], PlanningChange::Effort(None)).unwrap();
        change(&w.engine, &["new-1"], PlanningChange::Milestone(None)).unwrap();
        change(&w.engine, &["new-1"], status("In review")).unwrap();
        let calls = w.github.calls().len();
        w.engine.advance(Attention::Focused).await;
        assert_eq!(
            w.github
                .count_calls_since(calls, |c| c.contains("planning") && !c.starts_with("list")),
            0,
            "nothing of an issue that does not exist is sent"
        );
        w
    };
    let as_shown = NewIssuePlanning {
        status: Some("In review".into()),
        priority: Some("High".into()),
        effort: None,
        milestone: None,
    };
    let states = |engine: &Engine| -> Vec<String> {
        crate::replica::write_queue::entries(&engine.storage.state)
            .unwrap()
            .iter()
            .map(|e| format!("{:?}", e.state))
            .collect()
    };

    let w = refused().await;
    assert_eq!(states(&w.engine), ["Rejected"; 5]);
    let back = w.engine.refused_create("new-1").unwrap().unwrap();
    assert_eq!(back.planning, as_shown);
    let kept = crate::replica::write_queue::entries(&w.engine.storage.state).unwrap();
    let kept = super::refused_creates(&crate::replica::overlay::parse(&kept));
    assert_eq!(kept.len(), 5, "a restart keeps them all");

    w.engine
        .execute(Action::DiscardCreate {
            issue_id: "new-1".into(),
        })
        .unwrap();
    assert_eq!(queue_len(&w.engine), 0);

    let w = refused().await;
    let mut again = new_issue(as_shown.clone(), &[]);
    if let Action::CreateIssue {
        temporary_id,
        replaces,
        ..
    } = &mut again
    {
        *temporary_id = "new-2".into();
        *replaces = Some("new-1".into());
    }
    w.engine.execute(again).unwrap();
    assert_eq!(queue_len(&w.engine), 1, "only the new create");
}

#[tokio::test]
async fn a_lost_create_is_found_and_not_made_twice() {
    let w = world(1).await;
    w.github.lose_next_answers(1);
    w.engine.execute(new_issue(everything(), &[])).unwrap();
    w.engine.advance(Attention::Focused).await;
    let waiting: Option<String> = w
        .engine
        .storage
        .state
        .call(|c| c.query_row("SELECT error FROM write_queue", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(waiting.as_deref(), Some(LOOKING_UP));

    w.clock.advance(5_000);
    w.engine.advance(Attention::Focused).await;

    let created = w.github.issues_titled(&repo(), "Crash on start");
    assert_eq!(created.len(), 1, "never made twice");
    let real = shown(&w.engine, &created[0].node_id).unwrap();
    assert_eq!(real.planning.priority.as_deref(), Some("Urgent"));
    assert_eq!(queue_len(&w.engine), 0);
}

/// A change to the planning of an issue not created yet waits for the create and follows its
/// new id.
#[tokio::test]
async fn planning_on_an_issue_not_created_yet_waits_for_the_create() {
    let w = world(1).await;
    w.engine
        .execute(new_issue(NewIssuePlanning::default(), &[]))
        .unwrap();

    change(&w.engine, &["new-1"], priority("High")).unwrap();
    change(&w.engine, &["new-1"], status("In review")).unwrap();

    let at_once = shown(&w.engine, "new-1").unwrap();
    assert_eq!(at_once.planning.priority.as_deref(), Some("High"));
    assert_eq!(at_once.planning.status.unwrap().name, "In review");
    for _ in 0..3 {
        w.engine.advance(Attention::Focused).await;
    }

    let created = w.github.issues_titled(&repo(), "Crash on start");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].planning.priority.as_deref(), Some("High"));
    assert_eq!(
        created[0].planning.status.as_ref().unwrap().name,
        "In review"
    );
    let real = shown(&w.engine, &created[0].node_id).unwrap();
    assert_eq!(real.write, None);
    assert_eq!(queue_len(&w.engine), 0);
}

/// A change to the planning of an issue whose create GitHub refused is not queued behind a
/// create that will never happen, and an id nobody knows is refused.
#[tokio::test]
async fn planning_on_a_refused_or_unknown_new_issue_is_refused() {
    let w = world(1).await;
    w.github
        .fail_next_writes(vec![GithubError::Unexpected("Issues are disabled".into())]);
    w.engine
        .execute(new_issue(NewIssuePlanning::default(), &[]))
        .unwrap();
    w.engine.advance(Attention::Focused).await;

    assert!(matches!(
        change(&w.engine, &["new-1"], status("Done")),
        Err(ActionError::NotCreatedYet(_))
    ));
    assert!(matches!(
        change(&w.engine, &["new-404"], status("Done")),
        Err(ActionError::UnknownIssue(_))
    ));
}

/// Status and effort conflicts say which part GitHub changed first.
#[tokio::test]
async fn a_status_or_effort_changed_on_github_first_says_which() {
    for (mine, theirs, part) in [
        (status("Done"), "status", "Status"),
        (
            PlanningChange::Effort(Some("High".into())),
            "effort",
            "Effort",
        ),
    ] {
        let w = world(1).await;
        w.clock.advance(30_000);
        w.github
            .fail_next_writes(vec![GithubError::Network("offline".into())]);
        change(&w.engine, &["I_1"], mine).unwrap();
        let mut remote = w.github.issue_by_id("I_1").unwrap();
        if theirs == "status" {
            remote.planning.status = Some(IssueStatus {
                name: "In progress".into(),
                category: StatusCategory::Started,
            });
        } else {
            remote.planning.effort = Some("Low".into());
        }
        remote.updated_at = Timestamp(START.0 + 20_000).to_iso();
        w.github.put_issue(remote);
        w.engine.advance(Attention::Focused).await;
        w.clock.advance(2_000);

        w.engine.advance(Attention::Focused).await;

        let write = shown(&w.engine, "I_1").unwrap().write;
        assert!(
            matches!(&write, Some(ItemWrite::Rejected { reason }) if reason.starts_with(part)),
            "{part}: {write:?}"
        );
    }
}

/// The issue of a queued change left the cache before it went out (its repository was no longer
/// chosen): the change is still sent, with nothing to compare against.
#[tokio::test]
async fn a_change_whose_issue_left_the_cache_is_still_sent() {
    let w = world(1).await;
    change(&w.engine, &["I_1"], priority("Urgent")).unwrap();
    w.engine
        .storage
        .cache
        .call(|c| c.execute("DELETE FROM issue", []))
        .unwrap();

    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        w.github
            .issue_by_id("I_1")
            .unwrap()
            .planning
            .priority
            .as_deref(),
        Some("Urgent")
    );
    assert_eq!(queue_len(&w.engine), 0);
}

/// The owner dropped the field an issue still shows a value of: it cannot be cleared there, and
/// the error says so.
#[tokio::test]
async fn clearing_a_value_of_a_field_the_owner_dropped_says_so() {
    let w = world(1).await;
    let mut bare = offers(&repo(), "a");
    bare.priority = None;
    bare.effort = None;
    w.github.set_repo_planning(bare);
    w.engine.refresh_now().await;
    w.engine.advance(Attention::Focused).await;

    let priority = change(&w.engine, &["I_1"], PlanningChange::Priority(None));
    let effort = change(&w.engine, &["I_1"], PlanningChange::Effort(None));

    assert_eq!(
        priority.unwrap_err().to_string(),
        "kuxyy/pard has no Priority field"
    );
    assert_eq!(
        effort.unwrap_err().to_string(),
        "kuxyy/pard has no Effort field"
    );
    assert_eq!(queue_len(&w.engine), 0);
}
