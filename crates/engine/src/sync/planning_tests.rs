//! Reading an issue's planning and the definitions it is chosen from (ADR-0012): the issues
//! Reader stores them from the answer it already has, one batched read brings every chosen
//! repository's definitions, and an issue that shows what they lack asks for them at once.

use std::sync::Arc;

use crate::clock::{FakeClock, Timestamp};
use crate::github::FakeGithub;
use crate::github::fake::planning::default_statuses;
use crate::model::{Issue, RemoteIssue, RepoRef};
use crate::planning::{
    IssueMilestone, IssueStatus, PlanningField, PlanningOption, RepoPlanning, StatusCategory,
};
use crate::{Attention, Config, Deps, Engine, Sources};

/// 2026-12-13T10:00:00Z.
const START: Timestamp = Timestamp(1_796_774_400_000 + 10 * 3_600_000);

struct World {
    dir: tempfile::TempDir,
    github: Arc<FakeGithub>,
    clock: Arc<FakeClock>,
    engine: Engine,
}

fn repo_n(n: usize) -> RepoRef {
    RepoRef::new("acme", &format!("r{n}"))
}

fn field(name: &str, options: &[&str]) -> PlanningField {
    PlanningField {
        id: format!("F_{name}"),
        options: options
            .iter()
            .map(|o| PlanningOption {
                id: format!("O_{name}_{o}"),
                name: (*o).into(),
                color: "RED".into(),
            })
            .collect(),
    }
}

fn offers(repo: &RepoRef) -> RepoPlanning {
    RepoPlanning {
        repo: repo.clone(),
        in_organization: false,
        statuses: default_statuses(),
        priority: Some(field("Priority", &["High", "Low"])),
        effort: Some(field("Effort", &["Small", "Large"])),
    }
}

fn issue_in(repo: &RepoRef, number: u64, minute: i64) -> RemoteIssue {
    RemoteIssue {
        node_id: format!("I_{}_{number}", repo.name),
        repo: repo.clone(),
        number,
        title: format!("Issue {number}"),
        body: String::new(),
        state: crate::model::IssueState::Open,
        labels: vec![],
        assignees: vec![],
        updated_at: Timestamp(START.0 - 3_600_000 + minute * 60_000).to_iso(),
        planning: Default::default(),
    }
}

fn open_engine(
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

/// `repos` repositories with `per_repo` issues each, read once.
async fn world(repos: usize, per_repo: u64) -> World {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    let chosen: Vec<RepoRef> = (0..repos).map(repo_n).collect();
    for repo in &chosen {
        github.put_repo(repo.clone());
        github.set_repo_planning(offers(repo));
        for n in 1..=per_repo {
            github.put_issue(issue_in(repo, n, n as i64));
        }
    }
    let engine = open_engine(&dir, &github, &clock);
    engine
        .set_sources(Sources {
            repos: chosen,
            projects: vec![],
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

fn definitions_reads(github: &FakeGithub) -> usize {
    github
        .calls()
        .iter()
        .filter(|c| **c == "list_planning")
        .count()
}

fn issue(engine: &Engine, id: &str) -> Issue {
    engine
        .snapshot()
        .unwrap()
        .issues
        .into_iter()
        .find(|i| i.node_id == id)
        .unwrap()
}

#[tokio::test]
async fn an_issue_carries_the_planning_github_answered_with_it() {
    let w = world(1, 2).await;
    let repo = repo_n(0);
    let mut planned = issue_in(&repo, 1, 5);
    planned.planning.status = Some(IssueStatus {
        name: "In review".into(),
        category: StatusCategory::Started,
    });
    planned.planning.priority = Some("High".into());
    planned.planning.effort = Some("Large".into());
    planned.planning.milestone = Some(IssueMilestone {
        number: 3,
        title: "v3".into(),
    });
    w.github.put_issue(planned.clone());
    w.clock.advance(60_000);

    w.engine.advance(Attention::Focused).await;

    assert_eq!(issue(&w.engine, "I_r0_1").planning, planned.planning);
    assert_eq!(
        issue(&w.engine, "I_r0_2").planning,
        Default::default(),
        "an issue with none shows none"
    );
}

/// ADR-0012: an agent changing one issue's planning on GitHub moves its `updated_at`, so the
/// issues Reader brings that issue only, for the one REST request it already spends.
#[tokio::test]
async fn an_agent_change_brings_only_that_issue_for_one_request() {
    let w = world(1, 3).await;
    let mut theirs = w.github.issue_by_id("I_r0_2").unwrap();
    theirs.planning.priority = Some("Low".into());
    theirs.updated_at = Timestamp(START.0 + 30_000).to_iso();
    w.github.put_issue(theirs);
    w.clock.advance(60_000);

    let advanced = w.engine.advance(Attention::Focused).await;

    assert_eq!(advanced.changed.issues, ["I_r0_2"]);
    assert_eq!(advanced.spent.rest_requests, 1);
    assert_eq!(
        issue(&w.engine, "I_r0_2").planning.priority.as_deref(),
        Some("Low")
    );
}

#[tokio::test]
async fn the_definitions_of_ten_repositories_are_one_read() {
    let w = world(10, 1).await;

    assert_eq!(definitions_reads(&w.github), 1);
    let planning = w.engine.snapshot().unwrap().planning;
    assert_eq!(planning.len(), 10);
    assert_eq!(planning[0], offers(&repo_n(0)));
    let fetched = w
        .engine
        .fetch(
            crate::Entity::Planning,
            &["acme/r3".to_string(), "acme/r7".to_string()],
        )
        .unwrap()
        .planning;
    assert_eq!(fetched, [offers(&repo_n(3)), offers(&repo_n(7))]);
}

#[tokio::test]
async fn a_refresh_reads_the_definitions_again_and_names_only_what_changed() {
    let w = world(3, 1).await;
    // Nothing changed on GitHub: the answer is read, and no event names a repository.
    w.engine.refresh_now().await;
    let same = w.engine.advance(Attention::Focused).await;
    assert_eq!(definitions_reads(&w.github), 2);
    assert!(same.changed.planning.is_empty(), "{:?}", same.changed);

    let mut edited = offers(&repo_n(1));
    edited.priority = Some(field("Priority", &["High", "Medium", "Low"]));
    w.github.set_repo_planning(edited.clone());
    w.engine.refresh_now().await;
    let changed = w.engine.advance(Attention::Focused).await;

    assert_eq!(changed.changed.planning, ["acme/r1"]);
    let stored = w.engine.snapshot().unwrap().planning;
    assert_eq!(stored[1], edited);
    assert_eq!(stored[0], offers(&repo_n(0)));
}

#[tokio::test]
async fn the_definitions_are_read_every_hour_focused_and_every_six_background() {
    let w = world(1, 1).await;
    assert_eq!(definitions_reads(&w.github), 1);

    w.clock.advance(59 * 60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(definitions_reads(&w.github), 1, "not before the hour");
    w.clock.advance(2 * 60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(definitions_reads(&w.github), 2, "every hour focused");

    w.clock.advance(5 * 60 * 60_000);
    w.engine.advance(Attention::Background).await;
    assert_eq!(definitions_reads(&w.github), 2, "not yet in the background");
    w.clock.advance(60 * 60_000 + 60_000);
    w.engine.advance(Attention::Background).await;
    assert_eq!(
        definitions_reads(&w.github),
        3,
        "every 6 hours in the background"
    );
}

/// An issue that shows an option the stored definitions lack asks for them at once: one read,
/// however many issues show it, and not again at the next advance.
#[tokio::test]
async fn an_unknown_option_asks_for_the_definitions_once() {
    let w = world(1, 3).await;
    // GitHub gained the option and an agent used it on every issue.
    let mut edited = offers(&repo_n(0));
    edited.priority = Some(field("Priority", &["High", "Low", "Critical"]));
    w.github.set_repo_planning(edited.clone());
    for n in 1..=3 {
        let mut theirs = w.github.issue_by_id(&format!("I_r0_{n}")).unwrap();
        theirs.planning.priority = Some("Critical".into());
        theirs.updated_at = Timestamp(START.0 + 30_000).to_iso();
        w.github.put_issue(theirs);
    }
    w.clock.advance(60_000);
    let before = definitions_reads(&w.github);

    let advanced = w.engine.advance(Attention::Focused).await;

    assert_eq!(definitions_reads(&w.github), before + 1);
    assert_eq!(advanced.changed.planning, ["acme/r0"]);
    assert_eq!(w.engine.snapshot().unwrap().planning[0], edited);

    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(definitions_reads(&w.github), before + 1, "not again");
}

/// An option GitHub still does not offer after the read is not asked for again and again.
#[tokio::test]
async fn an_option_the_definitions_still_lack_is_not_read_for_again_and_again() {
    let w = world(1, 1).await;
    let mut theirs = w.github.issue_by_id("I_r0_1").unwrap();
    theirs.planning.priority = Some("Ghost".into());
    theirs.updated_at = Timestamp(START.0 + 30_000).to_iso();
    w.github.put_issue(theirs);
    w.clock.advance(60_000);
    let before = definitions_reads(&w.github);

    w.engine.advance(Attention::Focused).await;
    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(definitions_reads(&w.github), before + 1);
}

#[tokio::test]
async fn an_owner_without_issue_fields_has_status_and_milestone_only() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    let repo = repo_n(0);
    github.put_repo(repo.clone());
    let mut bare = offers(&repo);
    bare.priority = None;
    bare.effort = None;
    github.set_repo_planning(bare.clone());
    github.put_issue(issue_in(&repo, 1, 1));
    let engine = open_engine(&dir, &github, &clock);
    engine
        .set_sources(Sources {
            repos: vec![repo],
            projects: vec![],
        })
        .await
        .unwrap();

    let first = engine.advance(Attention::Focused).await;

    assert_eq!(first.failed, []);
    assert_eq!(engine.snapshot().unwrap().planning, [bare]);
    assert_eq!(engine.snapshot().unwrap().issues.len(), 1);
}

#[tokio::test]
async fn a_repository_no_longer_chosen_loses_its_definitions() {
    let w = world(3, 1).await;

    w.engine
        .set_sources(Sources {
            repos: vec![repo_n(0), repo_n(2)],
            projects: vec![],
        })
        .await
        .unwrap();

    let kept: Vec<String> = w
        .engine
        .snapshot()
        .unwrap()
        .planning
        .iter()
        .map(|p| p.repo.full_name())
        .collect();
    assert_eq!(kept, ["acme/r0", "acme/r2"]);
    assert_eq!(stored_definitions(&w.engine), 2, "dropped, not just hidden");

    w.engine
        .set_sources(Sources {
            repos: vec![],
            projects: vec![],
        })
        .await
        .unwrap();
    assert_eq!(w.engine.snapshot().unwrap().planning, []);
    assert_eq!(stored_definitions(&w.engine), 0);
}

fn stored_definitions(engine: &Engine) -> i64 {
    engine
        .storage
        .cache
        .call(|c| c.query_row("SELECT count(*) FROM repo_planning", [], |r| r.get(0)))
        .unwrap()
}

#[tokio::test]
async fn the_definitions_survive_a_restart_without_another_read() {
    let w = world(2, 1).await;
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);
    let engine = open_engine(&dir, &github, &clock);

    let planning = engine.snapshot().unwrap().planning;

    assert_eq!(planning.len(), 2);
    assert_eq!(definitions_reads(&github), 1);
}

/// A Project item's issue comes without planning (the Project answer does not carry it): what
/// the issues Reader stored must not be erased by it.
#[tokio::test]
async fn a_project_read_does_not_erase_the_planning_of_its_issue() {
    use crate::github::fake::scenario::{project, project_item, single_select};
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    let repo = crate::github::fake::scenario::repo();
    github.set_repo_planning(offers(&repo));
    let mut planned = crate::github::fake::scenario::issue(1, 0);
    planned.planning.priority = Some("High".into());
    github.put_issue(planned);
    // Issue 2 is in a repository that is not chosen: only the Project shows it.
    let mut elsewhere = crate::github::fake::scenario::issue(2, 0);
    elsewhere.repo = RepoRef::new("other", "place");
    elsewhere.planning.priority = Some("Low".into());
    github.put_issue(elsewhere);
    github.put_project(project(
        "P",
        "Roadmap",
        vec![single_select("Status", &["Todo"])],
    ));
    github.put_project_item(project_item("P", 1, "Todo", 0));
    github.put_project_item(project_item("P", 2, "Todo", 0));
    let engine = open_engine(&dir, &github, &clock);
    engine
        .set_sources(Sources {
            repos: vec![repo],
            projects: vec!["P".into()],
        })
        .await
        .unwrap();

    let first = engine.advance(Attention::Focused).await;

    assert_eq!(first.failed, []);
    assert_eq!(
        issue(&engine, "I_1").planning.priority.as_deref(),
        Some("High"),
        "the Project's copy did not erase it"
    );
    let shown = issue(&engine, "I_2");
    assert_eq!(shown.repo.full_name(), "other/place");
    assert_eq!(
        shown.planning,
        Default::default(),
        "an issue only the Project shows has none"
    );
}

/// What the status line says while a read of the definitions fails, for one repository and for
/// several.
#[tokio::test]
async fn a_failing_definitions_read_is_named_for_people() {
    for (repos, said) in [
        (1, "planning options of acme/r0"),
        (3, "planning options of 3 repositories"),
    ] {
        let w = world(repos, 1).await;
        w.github.fail_reads_of(
            &repo_n(0),
            Some(crate::github::GithubError::Network("offline".into())),
        );
        w.engine.refresh_now().await;

        let advanced = w.engine.advance(Attention::Focused).await;

        let named: Vec<&str> = advanced.failed.iter().map(|f| f.what.as_str()).collect();
        assert!(named.contains(&said), "{named:?}");
    }
}

/// A stored definition this build cannot read is an error the caller sees, not a panic or a
/// silently empty list.
#[tokio::test]
async fn a_damaged_stored_definition_is_an_error() {
    let w = world(1, 1).await;
    w.engine
        .storage
        .cache
        .call(|c| c.execute("UPDATE repo_planning SET definition = '{not json'", []))
        .unwrap();

    assert!(w.engine.snapshot().is_err());
}

#[tokio::test]
async fn an_issue_nobody_has_asks_for_nothing() {
    let w = world(1, 1).await;

    let unknown =
        crate::replica::planning::any_unknown(&w.engine.storage.cache, vec!["I_404".into()]);

    assert!(!unknown.unwrap());
}

/// The Project's copy of an issue can be newer than the stored one (an agent renamed it) and
/// has no planning: the title follows and the planning stays.
#[tokio::test]
async fn a_newer_project_copy_of_an_issue_keeps_the_stored_planning() {
    let w = world(1, 1).await;
    let mut planned = w.github.issue_by_id("I_r0_1").unwrap();
    planned.planning.priority = Some("High".into());
    planned.updated_at = Timestamp(START.0 + 10_000).to_iso();
    w.github.put_issue(planned.clone());
    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        issue(&w.engine, "I_r0_1").planning.priority.as_deref(),
        Some("High")
    );

    let content = RemoteIssue {
        title: "Renamed in the Project".into(),
        updated_at: Timestamp(START.0 + 20_000).to_iso(),
        planning: Default::default(),
        ..planned
    };
    crate::replica::apply_content_issues(&w.engine.storage.cache, vec![content]).unwrap();

    let shown = issue(&w.engine, "I_r0_1");
    assert_eq!(shown.title, "Renamed in the Project");
    assert_eq!(shown.planning.priority.as_deref(), Some("High"));
}

/// Writes one row into `state.db` the way the build before planning existed left it.
fn leave_in_state_db(dir: &tempfile::TempDir, state: &str, payload: &str, body: Option<&str>) {
    let conn = rusqlite::Connection::open(dir.path().join("state.db")).unwrap();
    conn.execute(
        "INSERT INTO write_queue (state, payload, response_body) VALUES (?1, ?2, ?3)",
        rusqlite::params![state, payload, body],
    )
    .unwrap();
}

/// What the previous build stored for the answer to an issue write: no `planning` key.
fn old_answer(issue: &RemoteIssue, title: &str) -> String {
    serde_json::json!({
        "node_id": issue.node_id,
        "repo": { "owner": issue.repo.owner, "name": issue.repo.name },
        "number": issue.number,
        "title": title,
        "body": "",
        "state": "open",
        "labels": [],
        "assignees": [],
        "updated_at": issue.updated_at,
    })
    .to_string()
}

/// A crash between the answer and the cache write, in the build before planning: the app must
/// open, keep the planning it has, and still take the copy the issues Reader brings at the same
/// `updated_at` (ADR-0005 point 6 compares `Newer::Strictly`).
#[tokio::test]
async fn an_answer_left_by_the_build_before_planning_opens_keeps_the_planning_and_gives_way_to_the_reader()
 {
    let w = world(1, 1).await;
    let repo = repo_n(0);
    let mut planned = issue_in(&repo, 1, 2);
    planned.planning.priority = Some("Low".into());
    w.github.put_issue(planned);
    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        issue(&w.engine, "I_r0_1").planning.priority.as_deref(),
        Some("Low")
    );
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);

    let mut answered = issue_in(&repo, 1, 5);
    leave_in_state_db(
        &dir,
        "confirmed",
        r#"{"kind":"set_issue_text","issue_id":"I_r0_1","field":"title","target":"Edited","base":"Issue 1"}"#,
        Some(&old_answer(&answered, "Edited")),
    );
    answered.title = "Edited".into();
    answered.planning.priority = Some("High".into());
    github.put_issue(answered);

    let engine = open_engine(&dir, &github, &clock);
    let shown = issue(&engine, "I_r0_1");
    assert_eq!(shown.title, "Edited");
    assert_eq!(
        shown.planning.priority.as_deref(),
        Some("Low"),
        "an old answer says nothing about planning: the stored one stays"
    );

    clock.advance(60_000);
    engine
        .set_sources(Sources {
            repos: vec![repo],
            projects: vec![],
        })
        .await
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert_eq!(
        issue(&engine, "I_r0_1").planning.priority.as_deref(),
        Some("High"),
        "the Reader's copy of the same updated_at is not hidden by the old answer"
    );
}

/// The same for an issue the old answer brings for the first time: it opens with no planning,
/// and the Reader's copy of the same `updated_at` still fills it.
#[tokio::test]
async fn an_old_answer_for_an_issue_not_stored_yet_still_takes_the_readers_copy() {
    let w = world(1, 1).await;
    let repo = repo_n(0);
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);
    let mut answered = issue_in(&repo, 7, 5);
    leave_in_state_db(
        &dir,
        "confirmed",
        r#"{"kind":"set_issue_text","issue_id":"I_r0_7","field":"title","target":"Seven","base":"Issue 7"}"#,
        Some(&old_answer(&answered, "Seven")),
    );
    answered.title = "Seven".into();
    answered.planning.priority = Some("High".into());
    github.put_issue(answered);

    let engine = open_engine(&dir, &github, &clock);
    assert_eq!(issue(&engine, "I_r0_7").planning.priority, None);
    clock.advance(60_000);
    engine
        .set_sources(Sources {
            repos: vec![repo],
            projects: vec![],
        })
        .await
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert_eq!(
        issue(&engine, "I_r0_7").planning.priority.as_deref(),
        Some("High")
    );
}

/// A create left pending by the build before planning had no `picks`: it opens, shows the new
/// issue, and is still sent.
#[tokio::test]
async fn a_create_queued_by_the_build_before_planning_opens_and_is_sent() {
    let w = world(1, 0).await;
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);
    leave_in_state_db(
        &dir,
        "pending",
        r#"{"kind":"create_issue","issue_id":"new-1","repo":{"owner":"acme","name":"r0"},"title":"Old create","body":""}"#,
        None,
    );

    let engine = open_engine(&dir, &github, &clock);
    assert_eq!(issue(&engine, "new-1").title, "Old create");
    engine.advance(Attention::Focused).await;
    let sent = engine
        .snapshot()
        .unwrap()
        .issues
        .into_iter()
        .find(|i| i.title == "Old create")
        .unwrap();
    assert!(!sent.node_id.starts_with("new-"), "{}", sent.node_id);
}

/// GitHub stops showing one repository (as `rN: null` with an error under its alias): the others
/// are read as usual and the one left out keeps the definitions it had.
#[tokio::test]
async fn a_repository_github_stops_showing_keeps_its_definitions_and_spares_the_others() {
    let w = world(3, 1).await;
    let before = w.engine.snapshot().unwrap().planning;
    assert_eq!(before.len(), 3);

    w.github.hide_planning(&repo_n(1));
    let mut edited = offers(&repo_n(2));
    edited.priority = Some(field("Priority", &["High", "Medium", "Low"]));
    w.github.set_repo_planning(edited.clone());
    w.engine.refresh_now().await;
    let advanced = w.engine.advance(Attention::Focused).await;

    assert_eq!(advanced.failed, []);
    assert_eq!(advanced.changed.planning, ["acme/r2"]);
    let stored = w.engine.snapshot().unwrap().planning;
    assert_eq!(stored[0], before[0]);
    assert_eq!(stored[1], before[1], "the one left out keeps what it had");
    assert_eq!(stored[2], edited);
}

/// The request for fresh definitions is not lost when the GraphQL limit holds the read: it runs
/// when the hold ends, once, and not an hour or six later.
#[tokio::test]
async fn a_request_for_definitions_held_by_the_budget_runs_when_the_hold_ends() {
    let w = world(1, 1).await;
    let mut edited = offers(&repo_n(0));
    edited.priority = Some(field("Priority", &["High", "Low", "Critical"]));
    w.github.set_repo_planning(edited.clone());
    let mut theirs = w.github.issue_by_id("I_r0_1").unwrap();
    theirs.planning.priority = Some("Critical".into());
    theirs.updated_at = Timestamp(START.0 + 30_000).to_iso();
    w.github.put_issue(theirs);
    // The minute's share of GraphQL points is spent: the definitions wait, the issues (REST) do not.
    w.clock.advance(60_000);
    w.engine.scheduler.lock().await.record(
        &w.engine.storage.cache,
        crate::github::Usage::graphql(crate::sync::budget::GRAPHQL_PER_MINUTE),
    );
    let before = definitions_reads(&w.github);

    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        definitions_reads(&w.github),
        before,
        "held: nothing is spent"
    );

    w.clock.advance(61_000);
    let advanced = w.engine.advance(Attention::Focused).await;
    assert_eq!(definitions_reads(&w.github), before + 1, "{advanced:?}");
    assert_eq!(w.engine.snapshot().unwrap().planning[0], edited);

    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(definitions_reads(&w.github), before + 1, "once");
}

/// A database error while looking for what the definitions lack is a failure of the issues read,
/// like the other cache errors there, not "nothing is unknown".
#[tokio::test]
async fn a_cache_error_while_looking_for_unknown_options_fails_the_issues_read() {
    let w = world(1, 1).await;
    let mut theirs = w.github.issue_by_id("I_r0_1").unwrap();
    theirs.planning.priority = Some("High".into());
    theirs.updated_at = Timestamp(START.0 + 30_000).to_iso();
    w.github.put_issue(theirs);
    w.engine
        .storage
        .cache
        .call(|c| c.execute("UPDATE repo_planning SET definition = 'not json'", []))
        .unwrap();
    w.clock.advance(60_000);

    let advanced = w.engine.advance(Attention::Focused).await;

    assert!(
        advanced
            .failed
            .iter()
            .any(|f| f.what == "issues of acme/r0"),
        "{:?}",
        advanced.failed
    );
}

/// A confirmed answer that no build could read is an error on open, not a silent loss.
#[tokio::test]
async fn an_unreadable_stored_answer_fails_the_open() {
    let w = world(1, 0).await;
    let World {
        dir,
        github,
        clock,
        engine,
    } = w;
    drop(engine);
    leave_in_state_db(
        &dir,
        "confirmed",
        r#"{"kind":"set_issue_text","issue_id":"I_r0_1","field":"title","target":"x","base":"y"}"#,
        Some("{\"nothing\": true}"),
    );

    let opened = Engine::open(
        Config {
            data_dir: dir.path().to_path_buf(),
        },
        Deps {
            github: github.clone(),
            clock: clock.clone(),
        },
    );

    assert!(opened.is_err());
}
