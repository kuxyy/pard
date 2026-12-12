//! pard's auto-add through the facade (ADR-0013 decision 6, ADR-0017), with `FakeGithub` and a fake
//! clock.

use std::sync::Arc;

use crate::clock::{Clock, FakeClock, Timestamp};
use crate::github::FakeGithub;
use crate::github::fake::scenario::{issue, links, project, project_item, repo, single_select};
use crate::model::{
    AUTO_ADD_WORKFLOW, ITEM_ADDED_WORKFLOW, IssueState, ProjectWorkflow, RemoteIssue, RepoRef,
};
use crate::sync::FOCUSED_MS;
use crate::{Action, Attention, Config, Deps, Engine, Sources};

/// 2026-12-09 10:00 UTC. The scenario's issues were last updated at midnight.
const START: Timestamp = Timestamp(1_796_774_400_000 + 10 * 3_600_000);

/// When the owner set up GitHub's auto-add in these tests: after the scenario's issues, before
/// the tests start.
const WORKFLOW_EDITED: &str = "2026-12-09T05:00:00Z";

struct World {
    dir: tempfile::TempDir,
    github: Arc<FakeGithub>,
    clock: Arc<FakeClock>,
    engine: Engine,
}

fn open(dir: &tempfile::TempDir, github: &Arc<FakeGithub>, clock: &Arc<FakeClock>) -> Engine {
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

fn workflow(name: &str, enabled: bool, updated_at: &str) -> ProjectWorkflow {
    ProjectWorkflow {
        id: format!("PWF_{name}"),
        name: name.into(),
        enabled,
        created_at: updated_at.into(),
        updated_at: updated_at.into(),
    }
}

/// Project P, linked to kuxyy/pard, with `workflows`. Issues 1 and 2 are in it; open issue 3
/// is not. Nothing is read yet.
fn world(workflows: Vec<ProjectWorkflow>) -> World {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    let mut p = project(
        "P",
        "teste marco 0",
        vec![single_select("Status", &["Backlog", "Todo", "Done"])],
    );
    p.workflows = workflows;
    github.put_project(p);
    for n in 1..=3 {
        github.put_issue(issue(n, 0));
    }
    for n in 1..=2 {
        github.put_project_item(project_item("P", n, "Todo", 0));
    }
    let engine = open(&dir, &github, &clock);
    World {
        dir,
        github,
        clock,
        engine,
    }
}

async fn choose(w: &World) {
    w.engine
        .set_sources(Sources {
            repos: vec![repo()],
            projects: vec!["P".into()],
        })
        .await
        .unwrap();
}

/// Advances `ms`, then runs one `advance`, which must not fail.
async fn step(w: &World, ms: i64) {
    w.clock.advance(ms);
    let advanced = w.engine.advance(Attention::Focused).await;
    assert_eq!(advanced.failed, []);
}

/// The issues in Project P on GitHub, in the Project's order.
fn in_project(w: &World) -> Vec<String> {
    w.github
        .project_items("P")
        .into_iter()
        .filter_map(|i| i.content_id)
        .collect()
}

/// The Status of issue `issue_id`'s item in P on GitHub.
fn status_on_github(w: &World, issue_id: &str) -> Option<String> {
    w.github
        .project_items("P")
        .into_iter()
        .find(|i| i.content_id.as_deref() == Some(issue_id))
        .and_then(|i| i.fields.get("Status").cloned())
}

/// A new open issue of `repo`, created on GitHub now.
fn new_issue(w: &World, repo: &RepoRef, number: u64) -> RemoteIssue {
    let mut new = issue(number, 0);
    new.node_id = format!("I_{}_{number}", repo.name);
    new.repo = repo.clone();
    new.updated_at = w.clock.now().to_iso();
    w.github.put_issue(new.clone());
    new
}

fn writes(w: &World) -> usize {
    w.github
        .calls()
        .iter()
        .filter(|c| c.contains("batch") || c.contains("add_to_project") || c.contains("set_item"))
        .count()
}

fn auto_add_shown(engine: &Engine) -> bool {
    engine
        .snapshot()
        .unwrap()
        .projects
        .iter()
        .find(|p| p.id == "P")
        .unwrap()
        .auto_add
}

/// Decision 6: after a sync, the open issues of a linked repository that the Project lacks are
/// added, and only those: closed issues, pull requests and issues already in it are not. With
/// "Item added to project" off, pard sets the Project's first status option.
#[tokio::test]
async fn the_open_issues_the_project_lacks_are_added_with_its_first_status() {
    let w = world(vec![]);
    let mut closed = issue(4, 0);
    closed.state = IssueState::Closed;
    w.github.put_issue(closed);
    let mut pull = issue(5, 0);
    pull.node_id = "PR_5".into();
    w.github.put_pull_request(pull);
    choose(&w).await;
    assert!(auto_add_shown(&w.engine), "on by default");

    step(&w, 0).await; // reads, then queues the add
    step(&w, 0).await; // sends it

    assert_eq!(in_project(&w), ["I_1", "I_2", "I_3"]);
    assert_eq!(status_on_github(&w, "I_3").as_deref(), Some("Backlog"));
    assert_eq!(status_on_github(&w, "I_1").as_deref(), Some("Todo"), "kept");
    let shown: Vec<String> = w
        .engine
        .snapshot()
        .unwrap()
        .project_items
        .into_iter()
        .filter_map(|i| i.content_id)
        .collect();
    assert_eq!(
        shown,
        ["I_1", "I_2", "I_3"],
        "the cache has GitHub's answer"
    );
}

/// Decision 6: with "Item added to project" on, GitHub sets the status, so pard sends only the
/// add.
#[tokio::test]
async fn with_item_added_to_project_on_pard_sets_no_status() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED)]);
    choose(&w).await;

    step(&w, 0).await;
    let before = w.github.calls().len();
    step(&w, 0).await;

    assert_eq!(in_project(&w), ["I_1", "I_2", "I_3"]);
    assert_eq!(
        status_on_github(&w, "I_3"),
        None,
        "left to GitHub's workflow"
    );
    let sent: Vec<&str> = w.github.calls()[before..]
        .iter()
        .copied()
        .filter(|c| !c.starts_with("list_"))
        .collect();
    assert_eq!(sent, ["add_to_project"]);
}

/// Never twice: an add already queued is not queued again on the next sync, and an item that
/// reached the Project meanwhile (GitHub's own auto-add, say) settles the add without a call.
#[tokio::test]
async fn an_issue_is_never_added_twice() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED)]);
    choose(&w).await;
    // The add cannot go out yet: the next writes fail on the network.
    let offline = || crate::github::GithubError::Network("offline".into());
    w.github
        .fail_next_writes(vec![offline(), offline(), offline()]);
    step(&w, 0).await; // queues
    w.engine.advance(Attention::Focused).await; // the send fails and waits
    w.clock.advance(FOCUSED_MS);
    w.engine.advance(Attention::Focused).await; // a new sync: fails again, nothing more queued

    assert_eq!(super_queue_len(&w.engine), 1, "one add, still waiting");

    // GitHub adds it meanwhile; the next read brings the item.
    w.github.put_project_item(project_item("P", 3, "Todo", 30));
    w.clock.advance(FOCUSED_MS);
    w.engine.advance(Attention::Focused).await; // the last failure, then the read
    let before = writes(&w);
    step(&w, 60_000).await;

    assert_eq!(super_queue_len(&w.engine), 0);
    assert_eq!(writes(&w), before, "settled without a call");
    assert_eq!(in_project(&w), ["I_1", "I_2", "I_3"]);
}

fn super_queue_len(engine: &Engine) -> i64 {
    engine
        .storage
        .state
        .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
        .unwrap()
}

/// Decision 6: what was created while pard was closed is added when it opens again.
#[tokio::test]
async fn issues_created_while_pard_was_closed_are_added_on_the_next_start() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED)]);
    choose(&w).await;
    step(&w, 0).await;
    step(&w, 0).await;
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);
    clock.advance(3_600_000);
    let w = World {
        engine: open(&dir, &github, &clock),
        dir,
        github,
        clock,
    };
    let created = new_issue(&w, &repo(), 7);

    step(&w, 0).await;
    step(&w, 0).await;

    assert_eq!(
        in_project(&w),
        ["I_1", "I_2", "I_3", created.node_id.as_str()]
    );
}

/// Decision 6: auto-add is on by default and turned off per Project; while off nothing is
/// added, and turning it on catches up.
#[tokio::test]
async fn auto_add_is_turned_off_and_on_per_project() {
    let w = world(vec![]);
    choose(&w).await;
    let changed = w.engine.set_auto_add("P", false).unwrap();
    assert_eq!(changed.projects, ["P"]);
    assert!(!auto_add_shown(&w.engine));

    step(&w, 0).await;
    step(&w, 0).await;
    assert_eq!(in_project(&w), ["I_1", "I_2"]);

    w.engine.set_auto_add("P", true).unwrap();
    assert!(auto_add_shown(&w.engine));
    step(&w, 0).await;
    step(&w, 0).await;
    assert_eq!(in_project(&w), ["I_1", "I_2", "I_3"]);
    assert!(matches!(
        w.engine.set_auto_add("Q", false),
        Err(crate::ActionError::ProjectNotChosen(_))
    ));
}

/// Leaving the open issues out of a new Project leaves its auto-add off, which would add them
/// after its first read.
#[tokio::test]
async fn a_project_created_without_the_open_issues_starts_with_auto_add_off() {
    let w = world(vec![]);
    choose(&w).await;
    step(&w, 0).await;
    w.engine
        .execute(Action::CreateProject {
            temporary_id: "new-project-1".into(),
            title: "pard".into(),
            repos: vec![repo()],
            add_open_issues: false,
        })
        .unwrap();
    for _ in 0..3 {
        step(&w, FOCUSED_MS).await;
    }

    let created = w.github.projects_titled("pard");
    assert_eq!(created.len(), 1);
    let id = created[0].id.clone();
    let p = w
        .engine
        .snapshot()
        .unwrap()
        .projects
        .into_iter()
        .find(|p| p.id == id)
        .unwrap();
    assert!(!p.auto_add, "the choice moved to GitHub's id");
    assert!(w.github.project_items(&id).is_empty());
}

/// GitHub's auto-add on, with its two workflows as the owner set them up.
fn with_githubs_auto_add() -> World {
    world(vec![
        workflow(AUTO_ADD_WORKFLOW, true, WORKFLOW_EDITED),
        workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED),
    ])
}

/// GitHub's automation adds `issue` to P now, as its auto-add would.
fn github_adds(w: &World, issue: &RemoteIssue) {
    let mut item = project_item("P", issue.number, "Todo", 0);
    item.content_id = Some(issue.node_id.clone());
    item.updated_at = w.clock.now().to_iso();
    w.github.put_project_item(item);
}

/// ADR-0017: pard does not depend on GitHub's auto-add. A new issue is queued on the sync that
/// finds it outside the Project, with "Auto-add to project" on or off.
#[tokio::test]
async fn a_new_issue_is_added_at_once_even_with_githubs_auto_add_on() {
    let w = with_githubs_auto_add();
    choose(&w).await;
    let created = new_issue(&w, &repo(), 8);

    step(&w, 0).await; // reads, then queues
    step(&w, 0).await; // sends

    assert!(in_project(&w).contains(&created.node_id));
}

/// ADR-0017: an add GitHub's auto-add already made settles pard's queued one: the cache check
/// before sending, or GitHub's answer naming the item already there. Never a second item.
#[tokio::test]
async fn an_add_github_already_made_settles_with_no_second_item() {
    let w = with_githubs_auto_add();
    choose(&w).await;
    let created = new_issue(&w, &repo(), 8);
    step(&w, 0).await;
    assert_eq!(
        super_queue_len(&w.engine),
        2,
        "I_3 and the new one, at once"
    );

    github_adds(&w, &created);
    step(&w, 0).await;

    let items = in_project(&w);
    assert_eq!(
        items.iter().filter(|i| **i == created.node_id).count(),
        1,
        "{items:?}"
    );
    assert_eq!(super_queue_len(&w.engine), 0);
}

/// ADR-0017: nothing pard sees of GitHub's auto-add stops it. A repository whose new issue
/// GitHub's automation added is still served when GitHub leaves the next one out, as after an
/// edit of the workflow's filter, which GitHub shows nowhere (api-proof.md › Auto-add).
#[tokio::test]
async fn a_filter_edit_changes_nothing() {
    let w = with_githubs_auto_add();
    choose(&w).await;
    let first = new_issue(&w, &repo(), 8);
    step(&w, 0).await;
    github_adds(&w, &first);
    step(&w, FOCUSED_MS).await;

    // The owner narrows the filter: GitHub no longer adds the next one.
    let second = new_issue(&w, &repo(), 9);
    step(&w, FOCUSED_MS).await;
    step(&w, 0).await;

    assert!(in_project(&w).contains(&second.node_id));
}

/// ADR-0017: a sub-issue GitHub's "Auto-add sub-issues to project" added, read before the links
/// Reader knows it as one, does not stop pard adding the repository's next issue.
#[tokio::test]
async fn a_sub_issue_github_added_does_not_stop_later_adds() {
    let w = with_githubs_auto_add();
    choose(&w).await;
    step(&w, 0).await; // the links are read now, then every 10 minutes
    let sub = new_issue(&w, &repo(), 8);
    let mut parent = links(1, &[], &[]);
    parent.sub_issues = vec![sub.node_id.clone()];
    w.github.put_links(&repo(), parent);
    github_adds(&w, &sub);
    step(&w, FOCUSED_MS).await;

    let next = new_issue(&w, &repo(), 9);
    step(&w, FOCUSED_MS).await;
    step(&w, 0).await;

    assert!(in_project(&w).contains(&next.node_id));
}

/// ADR-0017: an old issue commented on after GitHub's auto-add was set up looks new by its
/// `updated_at`; it is still added.
#[tokio::test]
async fn an_old_issue_commented_after_the_workflow_date_is_still_added() {
    let w = with_githubs_auto_add();
    choose(&w).await;
    w.engine.set_auto_add("P", false).unwrap();
    let first = new_issue(&w, &repo(), 8);
    step(&w, 0).await;
    github_adds(&w, &first);
    step(&w, FOCUSED_MS).await;
    // Someone comments on old issue 3: its `updated_at` moves past the workflow's.
    let mut commented = issue(3, 0);
    commented.updated_at = w.clock.now().to_iso();
    w.github.put_issue(commented);
    step(&w, FOCUSED_MS).await;

    w.engine.set_auto_add("P", true).unwrap();
    step(&w, 0).await;
    step(&w, 0).await;

    assert!(in_project(&w).contains(&"I_3".to_string()));
}

/// An issue closed on GitHub while its add waits in the queue is not added: the add and its
/// status leave the queue without a call and without a refusal.
#[tokio::test]
async fn a_closed_issues_queued_add_is_dropped() {
    let w = world(vec![]);
    choose(&w).await;
    let offline = || crate::github::GithubError::Network("offline".into());
    w.github.fail_next_writes(vec![offline(), offline()]);
    step(&w, 0).await; // queues the add of I_3 and its status
    w.engine.advance(Attention::Focused).await; // the send fails and waits
    let mut closed = issue(3, 0);
    closed.state = IssueState::Closed;
    closed.updated_at = w.clock.now().to_iso();
    w.github.put_issue(closed);
    w.clock.advance(FOCUSED_MS);
    w.engine.advance(Attention::Focused).await; // fails again, then the read brings it closed
    let before = writes(&w);

    step(&w, 60_000).await;

    assert_eq!(
        super_queue_len(&w.engine),
        0,
        "nothing left, nothing refused"
    );
    assert_eq!(writes(&w), before, "no call");
    assert_eq!(in_project(&w), ["I_1", "I_2"]);
}

/// Turning auto-add off takes its queued adds, and their statuses, out of the queue.
#[tokio::test]
async fn turning_auto_add_off_drops_its_queued_adds() {
    let w = world(vec![]);
    choose(&w).await;
    step(&w, 0).await;
    assert_eq!(
        super_queue_len(&w.engine),
        2,
        "the add of I_3 and its status"
    );

    let changed = w.engine.set_auto_add("P", false).unwrap();
    step(&w, 0).await;

    assert_eq!(super_queue_len(&w.engine), 0);
    assert_eq!(in_project(&w), ["I_1", "I_2"]);
    assert!(
        changed.project_items.iter().any(|i| i.contains("I_3")),
        "the UI drops the pending item: {changed:?}"
    );
}

/// Leaving a Project out of the sources takes its queued adds out of the queue.
#[tokio::test]
async fn unchoosing_the_project_drops_its_queued_adds() {
    let w = world(vec![]);
    choose(&w).await;
    step(&w, 0).await;
    assert_eq!(super_queue_len(&w.engine), 2);

    w.engine
        .set_sources(Sources {
            repos: vec![repo()],
            projects: vec![],
        })
        .await
        .unwrap();
    step(&w, 0).await;

    assert_eq!(super_queue_len(&w.engine), 0);
    assert_eq!(in_project(&w), ["I_1", "I_2"]);
}

/// Review finding 3: turning auto-add off never drops the user's own change. A status the user
/// set on an issue whose add was still queued took the add (and pard's default under it) to the
/// user's priority; both stay and go out.
#[tokio::test]
async fn turning_auto_add_off_keeps_the_users_change_and_the_add_it_needs() {
    let w = world(vec![]);
    choose(&w).await;
    step(&w, 0).await; // queues the add of I_3 and its status
    w.engine
        .execute(Action::SetField {
            issue_id: "I_3".into(),
            project_id: "P".into(),
            role: crate::FieldRole::Status,
            option_id: Some("O_Done".into()),
        })
        .unwrap();

    w.engine.set_auto_add("P", false).unwrap();
    step(&w, 0).await;

    assert_eq!(super_queue_len(&w.engine), 0, "nothing refused");
    assert_eq!(in_project(&w), ["I_1", "I_2", "I_3"]);
    assert_eq!(status_on_github(&w, "I_3").as_deref(), Some("Done"));
}

/// Review finding 3: an add already on its way to GitHub (`sending`, or `unknown` after a crash)
/// may land; turning auto-add off then keeps what is queued on its item.
#[tokio::test]
async fn turning_auto_add_off_keeps_what_follows_an_add_already_sent() {
    let w = world(vec![]);
    choose(&w).await;
    step(&w, 0).await; // queues the add of I_3 and its status
    w.engine
        .storage
        .state
        .call(|c| {
            c.execute(
                "UPDATE write_queue SET state = 'unknown'
                 WHERE id = (SELECT min(id) FROM write_queue)",
                [],
            )
        })
        .unwrap();

    w.engine.set_auto_add("P", false).unwrap();

    assert_eq!(super_queue_len(&w.engine), 2, "the add and its status stay");
}

/// GitHub (an agent, a workflow) adds I_3 with a status while pard's add of it, and its first
/// status, wait behind a network failure; the read brings GitHub's item into the cache while the
/// add is still queued.
async fn github_adds_it_first_with_todo(w: &World) {
    choose(w).await;
    let offline = || crate::github::GithubError::Network("offline".into());
    w.github
        .fail_next_writes(vec![offline(), offline(), offline()]);
    step(w, 0).await; // queues
    w.engine.advance(Attention::Focused).await; // fails
    w.clock.advance(FOCUSED_MS);
    w.engine.advance(Attention::Focused).await; // fails, then reads
    w.github.put_project_item(project_item("P", 3, "Todo", 30));
    w.clock.advance(FOCUSED_MS);
    w.engine.advance(Attention::Focused).await; // the last failure, then the read
}

/// The items shown for issue `issue_id` in P.
fn shown_items(engine: &Engine, issue_id: &str) -> Vec<crate::model::ProjectItem> {
    engine
        .snapshot()
        .unwrap()
        .project_items
        .into_iter()
        .filter(|i| i.project_id == "P" && i.content_id.as_deref() == Some(issue_id))
        .collect()
}

/// The status pard picks for an added issue is only a default: when GitHub already holds one,
/// it stays, with no refusal shown on an item the user never touched.
#[tokio::test]
async fn githubs_status_on_an_added_item_stays_without_a_refusal() {
    let w = world(vec![]);
    github_adds_it_first_with_todo(&w).await;

    step(&w, 60_000).await;

    assert_eq!(super_queue_len(&w.engine), 0, "nothing refused");
    assert_eq!(status_on_github(&w, "I_3").as_deref(), Some("Todo"));
    let shown = shown_items(&w.engine, "I_3");
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].write, None);
}

/// A status the user picked on top of pard's default (both queued behind a confirmed add, before
/// a read brought GitHub's own status) is made on top of GitHub's value once the default gives
/// way: it is sent, not refused as a conflict.
#[tokio::test]
async fn the_users_status_on_top_of_the_default_still_goes() {
    use crate::replica::write_queue;
    use crate::send::{Mutation, OptionValue, Picked, to_payload};
    let w = world(vec![]);
    choose(&w).await;
    w.engine.set_auto_add("P", false).unwrap();
    step(&w, 0).await; // reads I_1's item, with Todo
    let set = |target: &str, base: Option<&str>, picked: Picked| Mutation::SetItemOption {
        project_id: "P".into(),
        item_id: "PVTI_P_1".into(),
        field_id: "F_Status".into(),
        field_name: "Status".into(),
        target: Some(OptionValue {
            id: format!("O_{target}"),
            name: target.into(),
        }),
        base: base.map(str::to_string),
        picked,
    };
    let payloads = vec![
        to_payload(&set("Backlog", None, Picked::AutoAdd)).unwrap(),
        to_payload(&set("Done", Some("Backlog"), Picked::User)).unwrap(),
    ];
    write_queue::enqueue_all(&w.engine.storage.state, payloads).unwrap();

    step(&w, 0).await;

    assert_eq!(super_queue_len(&w.engine), 0, "nothing refused");
    assert_eq!(status_on_github(&w, "I_1").as_deref(), Some("Done"));
}

/// Review finding 6: the read that brings the item GitHub already made settles pard's queued
/// add at once, with no call: the issue is shown once, with GitHub's status, and only pard's
/// default status still waits (to give way when sent).
#[tokio::test]
async fn an_item_github_already_has_settles_the_queued_add_at_its_read() {
    let w = world(vec![]);
    github_adds_it_first_with_todo(&w).await;

    assert_eq!(
        super_queue_len(&w.engine),
        1,
        "only pard's default status waits"
    );
    let shown = shown_items(&w.engine, "I_3");
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(
        shown[0].fields.get("Status").map(String::as_str),
        Some("Todo")
    );
    assert_eq!(
        shown[0].write, None,
        "pard's default gives way: nothing shown pending"
    );
}

/// Review finding 6: a change the user made on an issue whose add waits stays on the issue's
/// only item once a read brings the item GitHub made meanwhile, and the UI hears of both items.
#[tokio::test]
async fn the_users_change_stays_shown_when_githubs_item_arrives_first() {
    let w = world(vec![]);
    choose(&w).await;
    let offline = || crate::github::GithubError::Network("offline".into());
    w.github
        .fail_next_writes(vec![offline(), offline(), offline()]);
    step(&w, 0).await; // queues the add of I_3 and pard's status
    w.engine
        .execute(Action::SetField {
            issue_id: "I_3".into(),
            project_id: "P".into(),
            role: crate::FieldRole::Status,
            option_id: Some("O_Done".into()),
        })
        .unwrap();
    w.engine.advance(Attention::Focused).await; // fails
    w.github.put_project_item(project_item("P", 3, "Todo", 30));
    w.clock.advance(FOCUSED_MS);
    let advanced = w.engine.advance(Attention::Focused).await; // fails, then reads GitHub's item

    let shown = shown_items(&w.engine, "I_3");
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].node_id, "PVTI_P_3");
    assert_eq!(
        shown[0].fields.get("Status").map(String::as_str),
        Some("Done"),
        "the user's change, still pending"
    );
    for id in ["new-add:P:I_3", "PVTI_P_3"] {
        assert!(
            advanced.changed.project_items.contains(&id.to_string()),
            "{:?}",
            advanced.changed
        );
    }
}

/// The user's Done on I_3, worked out while the add of I_3 is still queued.
fn plan_done(w: &World) -> crate::send::Planned {
    let project = w.engine.chosen_project("P").unwrap();
    crate::send::plan(
        &w.engine.storage,
        &project,
        "I_3".into(),
        crate::FieldRole::Status,
        Some("O_Done".into()),
    )
    .unwrap()
    .unwrap()
}

/// The item ids the queued status changes name.
fn queued_status_items(w: &World) -> Vec<String> {
    crate::replica::write_queue::entries(&w.engine.storage.state)
        .unwrap()
        .into_iter()
        .filter_map(|e| match crate::send::Mutation::parse(&e.payload) {
            Some(crate::send::Mutation::SetItemOption { item_id, .. }) => Some(item_id),
            _ => None,
        })
        .collect()
}

/// Review finding 9: the user's change is worked out while the add of its item is queued, and
/// the Sender confirms that add before the change is queued (`execute` does not wait for the
/// Sender). The change is worked out again and names GitHub's item, never the temporary id that
/// is gone.
#[tokio::test]
async fn a_change_made_while_its_add_is_confirmed_names_githubs_item() {
    let w = world(vec![]);
    choose(&w).await;
    step(&w, 0).await; // queues the add of I_3 and pard's status
    let planned = plan_done(&w);
    step(&w, 0).await; // the add is confirmed and leaves the queue

    let changed = crate::send::commit(&w.engine.storage, planned)
        .unwrap()
        .map(Ok)
        .unwrap_or_else(|| {
            w.engine.execute(Action::SetField {
                issue_id: "I_3".into(),
                project_id: "P".into(),
                role: crate::FieldRole::Status,
                option_id: Some("O_Done".into()),
            })
        })
        .unwrap();

    assert_eq!(queued_status_items(&w), ["PVTI_P_3"]);
    assert!(changed.project_items.contains(&"PVTI_P_3".to_string()));
    step(&w, 0).await;
    assert_eq!(status_on_github(&w, "I_3").as_deref(), Some("Done"));
    assert_eq!(super_queue_len(&w.engine), 0);
}

/// Review finding 9: confirmed in step 1 but not yet out of the queue, the add hands GitHub's
/// item id to the change queued in that moment.
#[tokio::test]
async fn a_change_queued_between_its_adds_confirmation_steps_takes_githubs_id() {
    use crate::replica::write_queue::{self, Response};
    let w = world(vec![]);
    choose(&w).await;
    step(&w, 0).await;
    let planned = plan_done(&w);
    let add = write_queue::entries(&w.engine.storage.state).unwrap()[0].id;
    let item = crate::model::RemoteProjectItem {
        node_id: "PVTI_P_3".into(),
        project_id: "P".into(),
        content_id: Some("I_3".into()),
        fields: Default::default(),
        updated_at: w.clock.now().to_iso(),
    };
    write_queue::mark_confirmed(&w.engine.storage.state, add, Response::ProjectItem(item)).unwrap();

    assert!(
        crate::send::commit(&w.engine.storage, planned)
            .unwrap()
            .is_some()
    );

    assert_eq!(
        queued_status_items(&w),
        ["new-add:P:I_3", "PVTI_P_3"],
        "pard's own (not rewritten by this bare step 1), and the user's with GitHub's id"
    );
}

/// A refused add refuses the status queued after it with a reason about the add, not about a
/// create that never happened.
#[tokio::test]
async fn a_refused_adds_status_says_the_issue_was_not_added() {
    let w = world(vec![]);
    choose(&w).await;
    w.github
        .fail_next_writes(vec![crate::github::GithubError::Unexpected(
            "the Project is full".into(),
        )]);
    step(&w, 0).await;
    step(&w, 0).await;

    let errors: Vec<String> = w
        .engine
        .storage
        .state
        .call(|c| {
            let mut s = c.prepare("SELECT error FROM write_queue ORDER BY id")?;
            let rows = s.query_map([], |r| r.get(0))?;
            rows.collect()
        })
        .unwrap();
    assert_eq!(
        errors,
        [
            "the Project is full",
            "not sent: the issue was not added to the Project"
        ]
    );
}

/// Chooses Done as P's initial status, once P's fields are read, with auto-add held off until
/// then so nothing is queued before the choice.
async fn choose_with_initial_status(w: &World) {
    choose(w).await;
    w.engine.set_auto_add("P", false).unwrap();
    step(w, 0).await;
    let changed = w
        .engine
        .set_initial_status("P", Some("O_Done".into()))
        .unwrap();
    assert_eq!(changed.projects, ["P"]);
    w.engine.set_auto_add("P", true).unwrap();
}

/// Owner, 2026-12-11 (one source for the initial status): while "Item added to project" is on,
/// GitHub decides. pard sends no status on its adds, even with an initial status chosen, and
/// learns the status that workflow puts from the first read of an item it added.
#[tokio::test]
async fn with_item_added_on_github_decides_and_pard_learns_its_status() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED)]);
    choose_with_initial_status(&w).await;
    let p = &w.engine.snapshot().unwrap().projects[0];
    assert!(p.status_set_by_github);
    assert_eq!(p.github_status, None, "not learned yet");

    step(&w, 0).await; // queues
    step(&w, 0).await; // sends the add alone
    assert_eq!(status_on_github(&w, "I_3"), None, "pard sent no status");
    assert_eq!(super_queue_len(&w.engine), 0);

    // GitHub's workflow puts Todo on the new item; the next read brings it.
    w.clock.advance(3_000);
    let mut item = project_item("P", 3, "Todo", 0);
    item.updated_at = w.clock.now().to_iso();
    w.github.put_project_item(item);
    step(&w, FOCUSED_MS).await;

    let p = &w.engine.snapshot().unwrap().projects[0];
    assert_eq!(p.github_status.as_deref(), Some("O_Todo"));
    assert_eq!(
        p.initial_status.as_deref(),
        Some("O_Done"),
        "kept for when it is off"
    );
}

/// GitHub's workflow puts `status` on I_3's item a few seconds after now; the next read brings it.
async fn workflow_sets(w: &World, status: &str) -> crate::Advanced {
    w.clock.advance(3_000);
    let mut item = project_item("P", 3, status, 0);
    item.updated_at = w.clock.now().to_iso();
    w.github.put_project_item(item);
    w.clock.advance(FOCUSED_MS);
    let advanced = w.engine.advance(Attention::Focused).await;
    assert_eq!(advanced.failed, []);
    advanced
}

fn learned(w: &World) -> Option<String> {
    w.engine.snapshot().unwrap().projects[0]
        .github_status
        .clone()
}

/// Review finding 2: the advance that learns GitHub's status names the Project as changed, so
/// Sources and the new-issue form show it without a restart.
#[tokio::test]
async fn the_advance_that_learns_githubs_status_names_the_project() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED)]);
    choose(&w).await;
    step(&w, 0).await; // queues
    step(&w, 0).await; // sends the add

    let advanced = workflow_sets(&w, "Todo").await;

    assert_eq!(learned(&w).as_deref(), Some("O_Todo"));
    assert!(
        advanced.changed.projects.contains(&"P".to_string()),
        "{:?}",
        advanced.changed
    );
}

/// Review finding 4: a status the user set on an issue whose add was still queued is the user's,
/// not GitHub's workflow's: pard does not learn it.
#[tokio::test]
async fn a_status_the_user_set_before_the_add_went_out_is_not_learned() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED)]);
    choose(&w).await;
    step(&w, 0).await; // queues the add of I_3
    w.engine
        .execute(Action::SetField {
            issue_id: "I_3".into(),
            project_id: "P".into(),
            role: crate::FieldRole::Status,
            option_id: Some("O_Done".into()),
        })
        .unwrap();
    step(&w, 0).await; // the add, then the user's status
    assert_eq!(status_on_github(&w, "I_3").as_deref(), Some("Done"));

    step(&w, FOCUSED_MS).await; // the read brings Done

    assert_eq!(learned(&w), None);
}

/// Review finding 4: a status the user sets once the add is confirmed, before the read that
/// would show GitHub's, takes the issue off the watch: pard does not learn it.
#[tokio::test]
async fn a_status_the_user_set_after_the_add_before_the_read_is_not_learned() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED)]);
    choose(&w).await;
    step(&w, 0).await; // queues the add of I_3
    step(&w, 0).await; // sends it: confirmed, the item is in the cache
    w.engine
        .execute(Action::SetField {
            issue_id: "I_3".into(),
            project_id: "P".into(),
            role: crate::FieldRole::Status,
            option_id: Some("O_Done".into()),
        })
        .unwrap();
    step(&w, 0).await;
    assert_eq!(status_on_github(&w, "I_3").as_deref(), Some("Done"));

    step(&w, FOCUSED_MS).await;

    assert_eq!(learned(&w), None);
}

/// Review finding 4: an add settled from an item GitHub already had (an agent added the issue,
/// and set its status) teaches nothing about GitHub's workflow.
#[tokio::test]
async fn an_add_settled_from_an_item_already_there_is_not_learned_from() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED)]);
    choose(&w).await;
    let offline = || crate::github::GithubError::Network("offline".into());
    w.github.fail_next_writes(vec![offline(), offline()]);
    step(&w, 0).await; // queues
    w.engine.advance(Attention::Focused).await; // fails
    // An agent adds I_3 and moves it to Done before pard's add goes out.
    w.github.put_project_item(project_item("P", 3, "Done", 30));
    w.clock.advance(FOCUSED_MS);
    w.engine.advance(Attention::Focused).await; // fails, then reads the agent's item
    step(&w, 60_000).await; // settles from the cache
    step(&w, FOCUSED_MS).await;

    assert_eq!(super_queue_len(&w.engine), 0);
    assert_eq!(learned(&w), None);
}

/// Review finding 4: of many adds, the first 20 GitHub confirms are watched, not the last: pard
/// learns from the first batch instead of waiting for the last one.
#[tokio::test]
async fn the_first_twenty_confirmed_adds_are_watched() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED)]);
    for n in 4..=30 {
        w.github.put_issue(issue(n, 0));
    }
    choose(&w).await;
    step(&w, 0).await; // queues 28 adds
    step(&w, 0).await; // sends them
    step(&w, 60_000).await;
    assert_eq!(in_project(&w).len(), 30);

    let watched = w
        .engine
        .storage
        .state
        .call(|c| super::watched(c, "P"))
        .unwrap();
    let first: Vec<String> = (3..=22).map(|n| format!("I_{n}")).collect();
    assert_eq!(watched, first);
}

/// While "Item added to project" is off, pard decides: the initial status chosen in Sources goes
/// with every auto-add; unset, the first option (the_open_issues_the_project_lacks_...).
#[tokio::test]
async fn with_item_added_off_the_initial_status_applies() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, false, WORKFLOW_EDITED)]);
    choose_with_initial_status(&w).await;
    assert!(!w.engine.snapshot().unwrap().projects[0].status_set_by_github);

    step(&w, 0).await;
    step(&w, 0).await;

    assert_eq!(status_on_github(&w, "I_3").as_deref(), Some("Done"));
    assert!(matches!(
        w.engine.set_initial_status("P", Some("O_Nope".into())),
        Err(crate::ActionError::UnknownOption { .. })
    ));
    w.engine.set_initial_status("P", None).unwrap();
    assert_eq!(
        w.engine.snapshot().unwrap().projects[0].initial_status,
        None
    );
}

/// Owner, 2026-12-11: pard never changes the status of an item already in the Project. An add
/// that finds the issue there drops its initial status.
#[tokio::test]
async fn an_item_already_in_the_project_keeps_its_status() {
    let w = world(vec![]);
    choose_with_initial_status(&w).await;
    let offline = || crate::github::GithubError::Network("offline".into());
    w.github
        .fail_next_writes(vec![offline(), offline(), offline()]);
    step(&w, 0).await; // queues the add of I_3 and Done
    w.engine.advance(Attention::Focused).await; // fails
    w.github.put_project_item(project_item("P", 3, "Todo", 30));
    w.clock.advance(FOCUSED_MS);
    w.engine.advance(Attention::Focused).await; // fails, then reads
    w.clock.advance(FOCUSED_MS);
    w.engine.advance(Attention::Focused).await; // the last failure

    step(&w, 60_000).await;
    step(&w, 0).await;

    assert_eq!(super_queue_len(&w.engine), 0, "nothing refused");
    assert_eq!(status_on_github(&w, "I_3").as_deref(), Some("Todo"));
}

/// The add and the initial status after it are pard's own writes: they wait behind the user's
/// (write priority, 2026-12-11).
#[tokio::test]
async fn the_add_and_its_initial_status_are_background_writes() {
    let w = world(vec![workflow(ITEM_ADDED_WORKFLOW, false, WORKFLOW_EDITED)]);
    choose_with_initial_status(&w).await;

    step(&w, 0).await; // queues

    let background = crate::replica::write_queue::background(&w.engine.storage.state).unwrap();
    assert_eq!(super_queue_len(&w.engine), 2, "the add and its status");
    assert_eq!(background.len(), 2);
}

/// Owner, 2026-12-11: pard never rewrites a status someone or something already set. The status
/// auto-add queued for its own add (here Done) leaves the queue when a read shows the item with a
/// status (Todo), with no call and no refusal.
#[tokio::test]
async fn pards_status_never_goes_over_a_status_already_set() {
    use crate::replica::write_queue;
    use crate::send::{Mutation, OptionValue, Picked, to_payload};
    let w = world(vec![]);
    choose(&w).await;
    w.engine.set_auto_add("P", false).unwrap();
    step(&w, 0).await; // reads I_1's item, with Todo
    let set = Mutation::SetItemOption {
        project_id: "P".into(),
        item_id: "PVTI_P_1".into(),
        field_id: "F_Status".into(),
        field_name: "Status".into(),
        target: Some(OptionValue {
            id: "O_Done".into(),
            name: "Done".into(),
        }),
        base: None,
        picked: Picked::AutoAdd,
    };
    write_queue::enqueue(&w.engine.storage.state, to_payload(&set).unwrap()).unwrap();

    step(&w, 0).await;

    assert_eq!(super_queue_len(&w.engine), 0, "nothing refused");
    assert_eq!(status_on_github(&w, "I_1").as_deref(), Some("Todo"));
}

/// The sources picker's "Create a Project" comes checked only on the first setup, and never
/// again once repositories were saved without a Project.
#[tokio::test]
async fn create_a_project_comes_checked_only_on_the_first_setup() {
    let w = world(vec![]);
    assert!(
        w.engine.create_project_checked().unwrap(),
        "nothing chosen yet"
    );

    choose(&w).await;
    assert!(
        !w.engine.create_project_checked().unwrap(),
        "not the first setup"
    );

    w.engine.decline_project().unwrap();
    w.engine.set_sources(Sources::default()).await.unwrap();
    assert!(
        !w.engine.create_project_checked().unwrap(),
        "declined once: remembered"
    );
    drop(w.engine);
    let again = open(&w.dir, &w.github, &w.clock);
    assert!(!again.create_project_checked().unwrap(), "across runs");
}
