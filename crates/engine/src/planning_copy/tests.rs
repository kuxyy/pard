//! The planning copy through the facade, against `FakeGithub` (ADR-0012): the Projects it offers,
//! the read page by page, the preview that writes nothing, and the copy through the planning
//! write queue.

use std::sync::Arc;

use rusqlite::Connection;

use super::{Choices, CopyError, FieldPick, Reason};
use crate::clock::{FakeClock, Timestamp};
use crate::github::fake::planning::default_statuses;
use crate::github::fake::scenario::{iteration, single_select};
use crate::github::{
    CopyItem, CopyItemKind, CopyValue, CopyableProject, CopyableProjects, FakeGithub, GithubError,
    Usage,
};
use crate::model::{IssueState, ProjectField, RemoteIssue, RepoRef};
use crate::planning::{IssueStatus, PlanningField, PlanningOption, RepoPlanning, StatusCategory};
use crate::releases::RepoMilestone;
use crate::{Attention, Config, Deps, Engine, Sources};

/// 2026-12-17T10:00:00Z.
const START: Timestamp = Timestamp(1_796_774_400_000 + 8 * 86_400_000 + 10 * 3_600_000);

fn app() -> RepoRef {
    RepoRef::new("acme", "app")
}

struct World {
    dir: tempfile::TempDir,
    github: Arc<FakeGithub>,
    clock: Arc<FakeClock>,
    engine: Engine,
}

fn owned_field(name: &str, options: &[&str]) -> PlanningField {
    PlanningField {
        id: format!("F_{name}"),
        options: options
            .iter()
            .map(|o| PlanningOption {
                id: format!("O_{name}_{o}"),
                name: (*o).into(),
                color: String::new(),
            })
            .collect(),
    }
}

fn offers(repo: &RepoRef) -> RepoPlanning {
    RepoPlanning {
        repo: repo.clone(),
        in_organization: false,
        statuses: default_statuses(),
        priority: Some(owned_field(
            "Priority",
            &["Urgent", "High", "Medium", "Low"],
        )),
        effort: Some(owned_field("Effort", &["S", "M", "L"])),
    }
}

fn issue(number: u64) -> RemoteIssue {
    RemoteIssue {
        node_id: format!("I_{number}"),
        repo: app(),
        number,
        title: format!("Issue {number}"),
        body: String::new(),
        state: IssueState::Open,
        labels: vec![],
        assignees: vec![],
        updated_at: Timestamp(START.0 - 3_600_000).to_iso(),
        planning: Default::default(),
    }
}

fn project_info(closed: bool) -> CopyableProject {
    CopyableProject {
        id: "P".into(),
        title: "Roadmap".into(),
        owner: "acme".into(),
        url: "https://github.com/orgs/acme/projects/1".into(),
        closed,
    }
}

fn fields() -> Vec<ProjectField> {
    vec![
        single_select("Status", &["Todo", "Doing", "Done"]),
        single_select("Priority", &["Urgent", "High", "Medium", "Low"]),
        iteration("Sprint", 2),
    ]
}

fn item_of(number: u64, values: &[(&str, CopyValue)]) -> CopyItem {
    CopyItem {
        kind: CopyItemKind::Issue {
            node_id: format!("I_{number}"),
            repo: app(),
            number,
        },
        archived: false,
        values: values
            .iter()
            .map(|(f, v)| ((*f).to_string(), v.clone()))
            .collect(),
    }
}

fn option(name: &str) -> CopyValue {
    CopyValue::Option(format!("O_{name}"))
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

/// `issues` issues of acme/app (read once), and the Project `P` whose item `n` is issue `n`,
/// with Status `Doing` and Priority `High`.
async fn world(issues: u64) -> World {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    github.put_repo(app());
    github.set_repo_planning(offers(&app()));
    let mut items = Vec::new();
    for n in 1..=issues {
        github.put_issue(issue(n));
        items.push(item_of(
            n,
            &[
                ("F_Status", option("Doing")),
                ("F_Priority", option("High")),
            ],
        ));
    }
    github.put_project_to_copy(project_info(false), fields(), items);
    let engine = open_engine(&dir, &github, &clock);
    engine
        .set_sources(Sources {
            repos: vec![app()],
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

fn copy_reads(github: &FakeGithub) -> usize {
    github
        .calls()
        .iter()
        .filter(|c| **c == "read_project_for_copy")
        .count()
}

fn shown(engine: &Engine, id: &str) -> crate::model::Issue {
    engine
        .snapshot()
        .unwrap()
        .issues
        .into_iter()
        .find(|i| i.node_id == id)
        .unwrap()
}

fn queue_len(engine: &Engine) -> i64 {
    engine
        .storage
        .state
        .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
        .unwrap()
}

/// Every row of every table of both databases but the Budget's own accounting, which every call
/// to GitHub feeds.
fn dump(world: &World) -> Vec<String> {
    let mut out = Vec::new();
    for file in ["cache.db", "state.db"] {
        let conn = Connection::open(world.dir.path().join(file)).unwrap();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for table in tables.iter().filter(|t| !t.starts_with("rate_")) {
            let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
            let columns = stmt.column_count();
            let rows = stmt
                .query_map([], |r| {
                    (0..columns)
                        .map(|i| {
                            r.get::<_, rusqlite::types::Value>(i)
                                .map(|v| format!("{v:?}"))
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .unwrap();
            for row in rows {
                out.push(format!("{file}/{table}: {}", row.unwrap().join("|")));
            }
        }
    }
    out.sort();
    out
}

#[tokio::test]
async fn the_projects_offered_leave_the_closed_ones_out_and_cost_a_point() {
    let w = world(1).await;
    let mut closed = project_info(false);
    closed.id = "P_old".into();
    closed.closed = true;
    w.github.put_project_to_copy(closed, fields(), vec![]);
    let before = w.engine.spent_last_hour().await;

    let found = w.engine.copyable_projects().await.unwrap();

    let CopyableProjects::Found(projects) = found else {
        panic!("{found:?}");
    };
    assert_eq!(projects, [project_info(false)]);
    let spent = w.engine.spent_last_hour().await;
    assert_eq!(spent.graphql_points - before.graphql_points, 1);
}

#[tokio::test]
async fn a_token_without_the_projects_scope_is_told_to_ask_for_permission() {
    let w = world(1).await;
    w.github.set_copy_needs_permission(true);

    assert_eq!(
        w.engine.copyable_projects().await.unwrap(),
        CopyableProjects::NeedsPermission
    );
    let preview = w
        .engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await;
    assert!(
        matches!(preview, Err(CopyError::NeedsPermission)),
        "{preview:?}"
    );
    let copy = w.engine.copy_planning("P", &Choices::default()).await;
    assert!(matches!(copy, Err(CopyError::NeedsPermission)), "{copy:?}");
}

#[tokio::test]
async fn listing_the_projects_can_fail_with_a_rate_limit() {
    let w = world(1).await;
    w.github.set_copy_list_error(Some(GithubError::RateLimited {
        retry_after_secs: Some(60),
        reset_at: None,
    }));

    let error = w.engine.copyable_projects().await.unwrap_err();

    assert!(
        matches!(error, GithubError::RateLimited { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_project_of_many_pages_is_read_in_full() {
    let w = world(250).await;
    let before = copy_reads(&w.github);

    let plan = w
        .engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await
        .unwrap();

    assert_eq!(copy_reads(&w.github) - before, 3, "100 items a page");
    assert_eq!(plan.items, 250);
    assert_eq!(plan.issues_changed, 250);
    assert_eq!(plan.project_title, "Roadmap");
}

#[tokio::test]
async fn a_read_that_fails_midway_keeps_nothing_and_says_so() {
    let w = world(250).await;
    w.github
        .fail_copy_page_once(1, GithubError::Network("connection lost".into()));
    let before = copy_reads(&w.github);

    let failed = w
        .engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await;

    let Err(CopyError::Github(error)) = failed else {
        panic!("{failed:?}");
    };
    assert!(error.to_string().contains("connection lost"), "{error}");
    assert_eq!(
        copy_reads(&w.github) - before,
        2,
        "page 0 read, page 1 failed"
    );
    // Nothing was kept: the next preview reads the whole Project again.
    let plan = w
        .engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await
        .unwrap();
    assert_eq!(copy_reads(&w.github) - before, 5);
    assert_eq!(plan.items, 250);
}

#[tokio::test]
async fn the_pages_read_before_a_failure_still_count_against_the_budget() {
    let w = world(250).await;
    let before = w.engine.spent_last_hour().await;
    w.github.fail_copy_page_once(
        2,
        GithubError::RateLimited {
            retry_after_secs: None,
            reset_at: None,
        },
    );

    let failed = w
        .engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await;

    assert!(
        matches!(
            failed,
            Err(CopyError::Github(GithubError::RateLimited { .. }))
        ),
        "{failed:?}"
    );
    let spent = w.engine.spent_last_hour().await;
    assert_eq!(
        spent.graphql_points - before.graphql_points,
        2,
        "two pages answered, the third is refused and spends nothing"
    );
}

#[tokio::test]
async fn a_project_that_is_gone_is_not_found() {
    let w = world(1).await;

    let failed = w
        .engine
        .preview_planning_copy("P_gone", &Choices::default(), false)
        .await;

    assert!(
        matches!(failed, Err(CopyError::Github(GithubError::NotFound(_)))),
        "{failed:?}"
    );
}

#[tokio::test]
async fn a_project_read_without_its_fields_plans_nothing() {
    let w = world(2).await;
    w.github.set_copy_without_head(true);

    let plan = w
        .engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await
        .unwrap();

    assert_eq!(plan.items, 2);
    assert_eq!(plan.issues_changed, 0);
}

#[tokio::test]
async fn a_preview_writes_nothing_to_either_database() {
    let w = world(30).await;
    let before = dump(&w);
    let snapshot = w.engine.snapshot().unwrap();

    let plan = w
        .engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await
        .unwrap();

    assert_eq!(plan.issues_changed, 30);
    assert_eq!(dump(&w), before);
    assert_eq!(w.engine.snapshot().unwrap(), snapshot);
    assert_eq!(queue_len(&w.engine), 0, "nothing is queued");
}

#[tokio::test]
async fn a_changed_choice_costs_no_call_and_a_refresh_reads_again() {
    let w = world(150).await;
    w.engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await
        .unwrap();
    let calls = w.github.calls_len();
    assert_eq!(copy_reads(&w.github), 2);

    let off = Choices {
        priority: FieldPick::Off,
        ..Choices::default()
    };
    let plan = w
        .engine
        .preview_planning_copy("P", &off, false)
        .await
        .unwrap();
    assert_eq!(plan.counts.priority, 0);
    assert_eq!(plan.counts.status, 150);
    assert_eq!(w.github.calls_len(), calls, "not one call");

    w.engine
        .preview_planning_copy("P", &off, true)
        .await
        .unwrap();
    assert_eq!(
        copy_reads(&w.github),
        4,
        "a refresh reads the Project again"
    );
}

#[tokio::test]
async fn the_spend_of_a_600_item_project_is_six_points() {
    let w = world(600).await;
    let before = w.engine.spent_last_hour().await;

    w.engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await
        .unwrap();

    let spent = w.engine.spent_last_hour().await;
    assert_eq!(
        Usage {
            graphql_points: spent.graphql_points - before.graphql_points,
            rest_requests: spent.rest_requests - before.rest_requests
        },
        Usage::graphql(6),
        "600 items are 6 pages of 100, one point each, and nothing on REST"
    );
}

#[tokio::test]
async fn the_copy_shows_at_once_goes_in_batches_of_twenty_and_is_confirmed() {
    let w = world(45).await;
    let copy_calls = copy_reads(&w.github);

    let outcome = w
        .engine
        .copy_planning("P", &Choices::default())
        .await
        .unwrap();

    assert_eq!(outcome.issues_changed, 45);
    assert_eq!(
        copy_reads(&w.github),
        copy_calls + 1,
        "one read of the Project"
    );
    assert!(w.github.planning_writes().is_empty(), "nothing sent yet");
    let queued = shown(&w.engine, "I_7");
    assert_eq!(queued.planning.priority.as_deref(), Some("High"));
    assert_eq!(
        queued.planning.status.map(|s| s.name),
        Some("In progress".to_string()),
        "shown before GitHub answers"
    );

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(
        w.github.planning_writes().len(),
        90,
        "45 statuses, 45 priorities"
    );
    assert_eq!(w.github.issue_batch_sizes(), [20, 20, 20, 20, 10]);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(
        w.github
            .issue_by_id("I_7")
            .unwrap()
            .planning
            .priority
            .as_deref(),
        Some("High"),
        "GitHub has it"
    );
}

#[tokio::test]
async fn copying_twice_changes_nothing_the_second_time() {
    let w = world(5).await;
    let first = w
        .engine
        .copy_planning("P", &Choices::default())
        .await
        .unwrap();
    assert_eq!(first.issues_changed, 5);

    // Still queued: the second copy sees what the first shows.
    let again = w
        .engine
        .copy_planning("P", &Choices::default())
        .await
        .unwrap();
    assert_eq!(again.issues_changed, 0);
    assert!(again.changed.is_empty());
    let writes_after_queue = queue_len(&w.engine);

    // Confirmed: nothing to do either.
    w.engine.advance(Attention::Focused).await;
    let sent = w.github.planning_writes().len();
    let confirmed = w
        .engine
        .copy_planning("P", &Choices::default())
        .await
        .unwrap();
    assert_eq!(confirmed.issues_changed, 0);
    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(w.github.planning_writes().len(), sent);
    assert!(writes_after_queue > 0);
    let plan = w
        .engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await
        .unwrap();
    assert_eq!(plan.issues_changed, 0);
    assert_eq!(
        plan.left_out
            .iter()
            .find(|l| matches!(l.reason, Reason::AlreadyPlanned { .. }))
            .map(|l| l.count),
        Some(5),
        "what the copy planned now counts as planned"
    );
}

#[tokio::test]
async fn an_issue_planned_on_github_between_the_preview_and_the_copy_is_left_alone() {
    let w = world(3).await;
    let plan = w
        .engine
        .preview_planning_copy("P", &Choices::default(), false)
        .await
        .unwrap();
    assert_eq!(plan.counts.priority, 3);

    // Someone gives issue 2 a priority on GitHub, and pard reads it.
    let mut theirs = w.github.issue_by_id("I_2").unwrap();
    theirs.planning.priority = Some("Urgent".into());
    theirs.updated_at = Timestamp(START.0 + 30_000).to_iso();
    w.github.put_issue(theirs);
    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;

    let outcome = w
        .engine
        .copy_planning("P", &Choices::default())
        .await
        .unwrap();
    w.engine.advance(Attention::Focused).await;

    assert_eq!(outcome.issues_changed, 3, "issue 2 still gets its status");
    assert_eq!(
        w.github
            .issue_by_id("I_2")
            .unwrap()
            .planning
            .priority
            .as_deref(),
        Some("Urgent"),
        "theirs wins"
    );
    assert_eq!(
        w.github
            .issue_by_id("I_1")
            .unwrap()
            .planning
            .priority
            .as_deref(),
        Some("High")
    );
    let priority_of_2 = w
        .github
        .planning_writes()
        .iter()
        .filter(|w| w.issue_id == "I_2")
        .count();
    assert_eq!(priority_of_2, 1, "only its status was sent");
}

#[tokio::test]
async fn a_closed_issue_never_moves_and_an_open_one_is_never_closed() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    github.put_repo(app());
    github.set_repo_planning(offers(&app()));
    let mut closed = issue(1);
    closed.state = IssueState::Closed;
    closed.planning.status = Some(IssueStatus {
        name: "Done".into(),
        category: StatusCategory::Completed,
    });
    github.put_issue(closed);
    github.put_issue(issue(2));
    github.put_project_to_copy(
        project_info(false),
        fields(),
        vec![
            item_of(1, &[("F_Status", option("Todo"))]),
            item_of(2, &[("F_Status", option("Done"))]),
        ],
    );
    let engine = open_engine(&dir, &github, &clock);
    engine
        .set_sources(Sources {
            repos: vec![app()],
            projects: vec![],
        })
        .await
        .unwrap();
    engine.advance(Attention::Focused).await;

    let outcome = engine
        .copy_planning("P", &Choices::default())
        .await
        .unwrap();
    engine.advance(Attention::Focused).await;

    assert_eq!(outcome.issues_changed, 0);
    assert!(github.planning_writes().is_empty());
    assert_eq!(github.issue_by_id("I_1").unwrap().state, IssueState::Closed);
    assert_eq!(github.issue_by_id("I_2").unwrap().state, IssueState::Open);
    assert_eq!(
        shown(&engine, "I_1").planning.status.map(|s| s.name),
        Some("Done".to_string())
    );
}

#[tokio::test]
async fn offline_after_queueing_the_changes_wait_and_show() {
    let w = world(3).await;
    w.engine
        .copy_planning("P", &Choices::default())
        .await
        .unwrap();
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into()); 6]);

    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        shown(&w.engine, "I_1").planning.priority.as_deref(),
        Some("High")
    );
    assert!(queue_len(&w.engine) > 0, "kept for when GitHub is back");
    let again = w
        .engine
        .copy_planning("P", &Choices::default())
        .await
        .unwrap();
    assert_eq!(again.issues_changed, 0, "what is queued counts as planned");
}

#[tokio::test]
async fn an_iteration_goes_to_the_milestone_of_the_same_title_in_the_issues_repository() {
    let w = world(2).await;
    w.github.put_milestone(RepoMilestone {
        node_id: "MI_1".into(),
        repo: app(),
        number: 1,
        title: "it 1".into(),
        description: String::new(),
        state: "open".into(),
        due_on: None,
        open_issues: 0,
        closed_issues: 0,
        updated_at: START.to_iso(),
    });
    w.github.set_project_to_copy_items(
        "P",
        vec![
            item_of(1, &[("F_Sprint", CopyValue::Iteration("It 1".into()))]),
            item_of(2, &[("F_Sprint", CopyValue::Iteration("It 2".into()))]),
        ],
    );
    w.clock.advance(3_600_000);
    w.engine.advance(Attention::Focused).await;

    let plan = w
        .engine
        .preview_planning_copy("P", &Choices::default(), true)
        .await
        .unwrap();

    assert_eq!(plan.counts.milestone, 1);
    assert_eq!(
        plan.left_out
            .iter()
            .find(|l| matches!(l.reason, Reason::NoMilestone { .. }))
            .map(|l| (l.reason.clone(), l.count)),
        Some((
            Reason::NoMilestone {
                title: "It 2".into(),
                repo: "acme/app".into()
            },
            1
        ))
    );
}

#[test]
fn every_error_has_a_stable_code() {
    let code = |e: CopyError| e.code();
    assert_eq!(code(CopyError::NeedsPermission), "needs-permission");
    assert_eq!(
        code(CopyError::Github(GithubError::RateLimited {
            retry_after_secs: None,
            reset_at: None
        })),
        "rate-limited"
    );
    assert_eq!(
        code(CopyError::Github(GithubError::Network("x".into()))),
        "github"
    );
    assert_eq!(
        code(CopyError::Db(crate::DbError::Sqlite(
            rusqlite::Error::QueryReturnedNoRows
        ))),
        "storage"
    );
    assert_eq!(
        code(CopyError::Queue(crate::ActionError::EmptyTitle)),
        "queue"
    );
}
