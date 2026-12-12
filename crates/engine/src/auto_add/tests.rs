//! pard's auto-add through the facade (ADR-0013 decisions 6 and 7), with `FakeGithub` and a fake
//! clock.

use std::sync::Arc;

use crate::clock::{Clock, FakeClock, Timestamp};
use crate::github::fake::scenario::{issue, links, project, project_item, repo, single_select};
use crate::github::{FakeGithub, LINKS_PAGE_POINTS, PROJECT_AUTOMATION_LOGIN, Usage};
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

/// Decision 7: while GitHub's auto-add is on, old issues (last updated before it was set up)
/// are added at once, since it never adds them; a new issue of a repository not known yet waits
/// one cycle, and still outside after it, it is added and the repository is not covered: its
/// next new issue is added at once.
#[tokio::test]
async fn a_repository_githubs_auto_add_does_not_cover_is_learned_after_one_cycle() {
    let w = world(vec![
        workflow(AUTO_ADD_WORKFLOW, true, WORKFLOW_EDITED),
        workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED),
    ]);
    choose(&w).await;
    let first = new_issue(&w, &repo(), 8);

    step(&w, 0).await;
    step(&w, 0).await;
    assert_eq!(
        in_project(&w),
        ["I_1", "I_2", "I_3"],
        "the old issue at once"
    );

    step(&w, FOCUSED_MS).await; // the Project read a cycle later: still outside
    step(&w, 0).await;
    assert_eq!(
        in_project(&w),
        ["I_1", "I_2", "I_3", first.node_id.as_str()]
    );

    let second = new_issue(&w, &repo(), 9);
    step(&w, FOCUSED_MS).await;
    step(&w, 0).await;
    assert!(
        in_project(&w).contains(&second.node_id),
        "not covered: added at once"
    );
}

/// Decision 7: an item GitHub's automation added for a new issue marks its repository covered:
/// pard adds none of its new issues, and old ones still.
#[tokio::test]
async fn a_repository_githubs_auto_add_covers_is_left_to_it() {
    let w = world(vec![
        workflow(AUTO_ADD_WORKFLOW, true, WORKFLOW_EDITED),
        workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED),
    ]);
    choose(&w).await;
    let first = new_issue(&w, &repo(), 8);
    step(&w, 0).await;
    // GitHub's automation adds it a few seconds later.
    let mut item = project_item("P", 8, "Todo", 0);
    item.content_id = Some(first.node_id.clone());
    item.updated_at = w.clock.now().to_iso();
    w.github
        .put_project_item_by(item, PROJECT_AUTOMATION_LOGIN, &w.clock.now().to_iso());
    step(&w, FOCUSED_MS).await;

    let second = new_issue(&w, &repo(), 9);
    for _ in 0..4 {
        step(&w, FOCUSED_MS).await;
    }

    assert!(!in_project(&w).contains(&second.node_id), "left to GitHub");
    assert!(in_project(&w).contains(&"I_3".to_string()), "old: added");
}

/// Decision 7: a sub-issue GitHub's automation added is no evidence ("Auto-add sub-issues" adds
/// it from any repository); a new sub-issue is still added after its cycle.
#[tokio::test]
async fn a_sub_issue_teaches_nothing() {
    let w = world(vec![
        workflow(AUTO_ADD_WORKFLOW, true, WORKFLOW_EDITED),
        workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED),
    ]);
    let sub = new_issue(&w, &repo(), 8);
    let mut parent = links(1, &[], &[]);
    parent.sub_issues = vec![sub.node_id.clone()];
    w.github.put_links(&repo(), parent);
    choose(&w).await;
    step(&w, 0).await;
    let mut item = project_item("P", 8, "Todo", 0);
    item.content_id = Some(sub.node_id.clone());
    item.updated_at = w.clock.now().to_iso();
    w.github
        .put_project_item_by(item, PROJECT_AUTOMATION_LOGIN, &w.clock.now().to_iso());
    step(&w, FOCUSED_MS).await;

    // Not covered after all: the next new issue waits, then is added.
    let next = new_issue(&w, &repo(), 9);
    step(&w, FOCUSED_MS).await;
    assert!(
        !in_project(&w).contains(&next.node_id),
        "not known yet: waits"
    );
    step(&w, FOCUSED_MS).await;
    step(&w, 0).await;
    assert!(in_project(&w).contains(&next.node_id));
}

/// Decision 7: another version of GitHub's auto-add (its `updatedAt`, `createdAt` or id moved)
/// forgets what was learned, seen once the Project's layout is read again on its long interval
/// (1 GraphQL point); seen off, pard adds every new issue at once and forgets too, so turned on
/// again it learns from the start even with the same dates.
#[tokio::test]
async fn another_version_of_the_workflow_or_turning_it_off_starts_the_learning_over() {
    let w = world(vec![
        workflow(AUTO_ADD_WORKFLOW, true, WORKFLOW_EDITED),
        workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED),
    ]);
    choose(&w).await;
    let first = new_issue(&w, &repo(), 8);
    step(&w, 0).await;
    step(&w, FOCUSED_MS).await;
    step(&w, 0).await;
    assert!(
        in_project(&w).contains(&first.node_id),
        "learned: not covered"
    );

    // The owner turns the workflow off and on again on github.com, and its date moves.
    let edited = w.clock.now().to_iso();
    let mut p = project(
        "P",
        "teste marco 0",
        vec![single_select("Status", &["Backlog", "Todo", "Done"])],
    );
    p.workflows = vec![
        workflow(AUTO_ADD_WORKFLOW, true, &edited),
        workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED),
    ];
    w.github.put_project(p.clone());
    w.clock.advance(10 * 60_000); // the layout's interval
    let spent = w.github.spent();
    step(&w, 0).await;
    assert_eq!(
        w.github.spent().graphql_points - spent.graphql_points,
        Usage::graphql(LINKS_PAGE_POINTS + 1).graphql_points,
        "the layout is read again, with the links due on the same interval"
    );
    let second = new_issue(&w, &repo(), 9);
    step(&w, FOCUSED_MS).await;
    step(&w, 0).await; // anything queued is sent
    assert!(
        !in_project(&w).contains(&second.node_id),
        "forgotten: not known yet, it waits"
    );
    step(&w, FOCUSED_MS).await;
    step(&w, 0).await;
    assert!(
        in_project(&w).contains(&second.node_id),
        "learned again after a cycle: not covered"
    );

    // Turned off: every new issue at once.
    p.workflows = vec![
        workflow(AUTO_ADD_WORKFLOW, false, &edited),
        workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED),
    ];
    w.github.put_project(p.clone());
    w.clock.advance(10 * 60_000);
    let third = new_issue(&w, &repo(), 10);
    step(&w, 0).await;
    step(&w, 0).await;
    let now = in_project(&w);
    assert!(now.contains(&third.node_id), "off: added at once");

    // On again with the very same id and dates: what was learned before (not covered) is gone.
    let fourth = new_issue(&w, &repo(), 11);
    step(&w, FOCUSED_MS).await;
    step(&w, 0).await;
    assert!(
        in_project(&w).contains(&fourth.node_id),
        "off: added at once"
    );
    p.workflows = vec![
        workflow(AUTO_ADD_WORKFLOW, true, &edited),
        workflow(ITEM_ADDED_WORKFLOW, true, WORKFLOW_EDITED),
    ];
    w.github.put_project(p);
    w.clock.advance(10 * 60_000);
    step(&w, 0).await;
    let fifth = new_issue(&w, &repo(), 12);
    step(&w, FOCUSED_MS).await;
    step(&w, 0).await; // anything queued is sent
    assert!(
        !in_project(&w).contains(&fifth.node_id),
        "not known yet again: it waits"
    );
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
