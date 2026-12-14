//! M7 (PRs and checks) and M9 (Actions runs) feed the M8 Inbox through `Engine::advance`, offline
//! against `FakeGithub`: alerts are raised, enriched, kept as one occurrence, and retired on
//! recovery, a new head, a close, a cleared stuck condition or a successful re-run. Agents are
//! known from GitHub's bot flag before any is named, and an agent named late gets the alerts of
//! its PRs that are still open, once, across restarts.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests: a failure is a broken fixture or a real regression"
)]

use std::sync::Arc;

use engine::actions::{RunConclusion, RunStatus, STUCK_RUN_THRESHOLD_MS, WorkflowRun};
use engine::clock::{FakeClock, Timestamp};
use engine::github::FakeGithub;
use engine::inbox::{InboxItem, InboxReason, InboxTarget};
use engine::model::RepoRef;
use engine::prs::{
    ActionsJobRef, CheckContext, CheckKind, CheckRetryCapability, CheckRollupState, CheckStepInfo,
    FailedStep, MergeEligibility, MergeMethod, PrAuthor, PrState, RemotePullRequest,
    RequestedReviewer, ReviewDecision, check_run_context_key,
};
use engine::{Action, Attention, Config, Deps, Engine, Sources};
use tempfile::TempDir;

const START: Timestamp = Timestamp(1_765_540_800_000); // 2026-12-12T12:00:00Z
/// Past the focused PR list interval, so the next advance reads PRs again.
const NEXT_READ_MS: i64 = 3 * 60_000;

fn repo() -> RepoRef {
    RepoRef::new("kuxyy", "pard")
}

fn make_pr(number: u64, author: &str, rollup: CheckRollupState) -> RemotePullRequest {
    RemotePullRequest {
        node_id: format!("PR_{number}"),
        repo: repo(),
        repo_id: "R_pard".into(),
        number,
        title: format!("PR #{number}"),
        body: String::new(),
        author: PrAuthor {
            login: author.into(),
            avatar_url: String::new(),
            is_bot: false,
        },
        labels: Vec::new(),
        state: PrState::Open,
        is_draft: false,
        head_oid: format!("sha_{number}_v1"),
        head_ref_name: format!("feat/pr-{number}"),
        head_ref_id: Some(format!("REF_{number}")),
        head_repo: Some(repo()),
        head_repo_id: Some("R_pard".into()),
        base_ref_name: "main".into(),
        is_head_default_branch: false,
        head_branch_deleted: false,
        default_merge_method: MergeMethod::Squash,
        review_decision: ReviewDecision::None,
        requested_reviewers: Vec::new(),
        check_rollup: rollup,
        merge_eligibility: MergeEligibility::Mergeable,
        closing_issue_ids: Vec::new(),
        url: format!("https://github.com/kuxyy/pard/pull/{number}"),
        created_at: "2026-12-12T10:00:00Z".into(),
        updated_at: "2026-12-12T10:00:00Z".into(),
        merged_at: None,
        closed_at: None,
    }
}

fn failed_check(head_oid: &str, job_id: u64, run_id: u64) -> CheckContext {
    CheckContext {
        repo: repo(),
        head_oid: head_oid.into(),
        context_key: check_run_context_key(&job_id.to_string()),
        kind: CheckKind::CheckRun,
        name: "CI / test".into(),
        status: "completed".into(),
        conclusion: "failure".into(),
        details_url: None,
        provider: "GitHub Actions".into(),
        check_run_id: Some(job_id),
        check_suite_id: Some(888),
        actions_job: Some(ActionsJobRef {
            repo: repo(),
            run_id,
            job_id,
            check_suite_id: Some(888),
        }),
        step_info: CheckStepInfo::Pending,
        retry_capability: CheckRetryCapability::ActionsRun { run_id },
        updated_at: "2026-12-12T12:00:40Z".into(),
        started_at: None,
        completed_at: None,
    }
}

fn run(id: u64, attempt: u32, status: RunStatus, conclusion: Option<RunConclusion>) -> WorkflowRun {
    WorkflowRun {
        id,
        node_id: format!("WR_{id}"),
        repo: repo(),
        workflow_id: 1,
        workflow_name: "CI".into(),
        name: format!("CI #{id}"),
        run_number: id,
        attempt,
        status,
        conclusion,
        head_sha: format!("sha{id}"),
        head_branch: "main".into(),
        event: "push".into(),
        actor_login: "kuxyy".into(),
        actor_avatar_url: String::new(),
        html_url: format!("https://github.com/kuxyy/pard/actions/runs/{id}"),
        created_at: "2026-12-12T10:00:00Z".into(),
        started_at: Some("2026-12-12T10:00:00Z".into()),
        updated_at: format!("2026-12-12T10:0{attempt}:00Z"),
        completed_at: status
            .is_completed()
            .then(|| format!("2026-12-12T10:0{attempt}:30Z")),
        last_transition_at: 0,
        last_active_observed_at: None,
    }
}

async fn setup() -> (Engine, Arc<FakeGithub>, Arc<FakeClock>, TempDir) {
    setup_with_agents(&["codex-bot"]).await
}

/// An engine with `agents` named the way the PR screen names them (none: the UI never opened).
async fn setup_with_agents(agents: &[&str]) -> (Engine, Arc<FakeGithub>, Arc<FakeClock>, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.set_clock(clock.clone());
    github.put_repo(repo());
    let engine = open(&dir, &github, &clock);
    engine.viewer().await.unwrap();
    engine
        .set_sources(Sources {
            repos: vec![repo()],
            projects: vec![],
        })
        .await
        .unwrap();
    if !agents.is_empty() {
        engine
            .set_known_agents(agents.iter().map(|a| (*a).to_string()).collect())
            .await;
    }
    (engine, github, clock, dir)
}

/// Opens (or reopens, after a restart) the engine on `dir`.
fn open(dir: &TempDir, github: &Arc<FakeGithub>, clock: &Arc<FakeClock>) -> Engine {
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

fn bot(mut pr: RemotePullRequest) -> RemotePullRequest {
    pr.author.is_bot = true;
    pr
}

fn alerts(engine: &Engine, reason: &InboxReason) -> Vec<InboxItem> {
    engine
        .snapshot()
        .unwrap()
        .inbox
        .into_iter()
        .filter(|i| &i.reason == reason)
        .collect()
}

#[tokio::test]
async fn agent_pr_opened_and_a_review_requested_from_the_viewer_raise_pr_alerts_once() {
    let (engine, github, clock, _dir) = setup().await;
    let mut agent = make_pr(1, "codex-bot", CheckRollupState::Success);
    agent.requested_reviewers.push(RequestedReviewer {
        login: "kuxyy".into(),
        avatar_url: String::new(),
        is_team: false,
    });
    github.put_pr(agent);
    // Someone else's PR raises no "opened" alert.
    github.put_pr(make_pr(2, "octocat", CheckRollupState::Success));

    let first = engine.advance(Attention::Focused).await;
    let opened = alerts(&engine, &InboxReason::AgentPrOpened);
    assert_eq!(opened.len(), 1, "only the agent's PR: {opened:?}");
    assert_eq!(
        opened[0].target,
        Some(InboxTarget::PullRequest {
            repo: repo(),
            repo_id: Some("R_pard".into()),
            pr_id: Some("PR_1".into()),
            number: 1,
        })
    );
    assert!(first.changed.inbox.contains(&opened[0].key));
    let requested = alerts(&engine, &InboxReason::ReviewRequested);
    assert_eq!(requested.len(), 1);
    assert_eq!(requested[0].title, "PR #1");

    // A replayed read raises nothing new.
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    assert_eq!(alerts(&engine, &InboxReason::AgentPrOpened).len(), 1);
    assert_eq!(alerts(&engine, &InboxReason::ReviewRequested).len(), 1);
}

#[tokio::test]
async fn a_failing_rollup_raises_one_check_alert_enriched_by_details_and_recovery_retires_it() {
    let (engine, github, clock, _dir) = setup().await;
    let pr = make_pr(10, "codex-bot", CheckRollupState::Pending);
    github.put_pr(pr.clone());
    engine.advance(Attention::Focused).await;
    assert!(alerts(&engine, &InboxReason::CheckFailed).is_empty());

    // The rollup fails without moving the PR's timestamp, with a failed Actions job.
    let mut failing = pr.clone();
    failing.check_rollup = CheckRollupState::Failure;
    github.put_pr(failing.clone());
    github.put_pr_checks(
        repo(),
        &pr.head_oid,
        vec![failed_check(&pr.head_oid, 555, 777)],
    );
    github.put_actions_job_steps(
        555,
        vec![FailedStep {
            name: "Run cargo test".into(),
            number: 4,
            conclusion: "failure".into(),
        }],
    );
    clock.advance(50_000);
    engine.advance(Attention::Focused).await;
    let failed = alerts(&engine, &InboxReason::CheckFailed);
    assert_eq!(
        failed.len(),
        1,
        "one alert per failure occurrence: {failed:?}"
    );
    let alert = failed[0].clone();
    match alert.target.as_ref().unwrap() {
        InboxTarget::PullRequestChecks {
            pr_id,
            head_oid,
            job_id,
            ..
        } => {
            assert_eq!(pr_id.as_deref(), Some("PR_10"));
            assert_eq!(head_oid, &pr.head_oid);
            assert_eq!(*job_id, Some(555), "the job M9 opens");
        }
        other => panic!("unexpected target {other:?}"),
    }

    // Repeated failing samples stay one occurrence.
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    let again = alerts(&engine, &InboxReason::CheckFailed);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].key, alert.key);
    assert!(
        again[0]
            .detail
            .as_deref()
            .is_some_and(|d| d.contains("Run cargo test")),
        "enriched with the failed step: {:?}",
        again[0].detail
    );

    // Recovery retires the alert and tells the UI.
    let mut fixed = failing.clone();
    fixed.check_rollup = CheckRollupState::Success;
    fixed.updated_at = "2026-12-12T12:10:00Z".into();
    github.put_pr(fixed);
    clock.advance(NEXT_READ_MS);
    let recovered = engine.advance(Attention::Focused).await;
    assert!(alerts(&engine, &InboxReason::CheckFailed).is_empty());
    assert!(recovered.changed.inbox.contains(&alert.key));

    // Another failure after recovery is a new occurrence.
    let mut broken = failing;
    broken.updated_at = "2026-12-12T12:20:00Z".into();
    github.put_pr(broken);
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    let second = alerts(&engine, &InboxReason::CheckFailed);
    assert_eq!(second.len(), 1);
    assert_ne!(second[0].key, alert.key, "a new occurrence after recovery");
}

#[tokio::test]
async fn a_new_head_or_a_merge_retires_check_alerts_and_others_prs_raise_none() {
    let (engine, github, clock, _dir) = setup().await;
    let pr = make_pr(20, "kuxyy", CheckRollupState::Failure);
    github.put_pr(pr.clone());
    github.put_pr(make_pr(21, "octocat", CheckRollupState::Failure));
    engine.advance(Attention::Focused).await;
    let failed = alerts(&engine, &InboxReason::CheckFailed);
    assert_eq!(failed.len(), 1, "the viewer's PR only: {failed:?}");
    assert_eq!(failed[0].title, "PR #20");

    // A new head with pending checks detaches the old head's failure.
    let mut pushed = pr.clone();
    pushed.head_oid = "sha_20_v2".into();
    pushed.check_rollup = CheckRollupState::Pending;
    pushed.updated_at = "2026-12-12T12:05:00Z".into();
    github.put_pr(pushed.clone());
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    assert!(alerts(&engine, &InboxReason::CheckFailed).is_empty());

    // It fails again on the new head, then the PR is merged.
    pushed.check_rollup = CheckRollupState::Failure;
    pushed.updated_at = "2026-12-12T12:10:00Z".into();
    github.put_pr(pushed.clone());
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    assert_eq!(alerts(&engine, &InboxReason::CheckFailed).len(), 1);
    pushed.state = PrState::Merged;
    pushed.merged_at = Some("2026-12-12T12:15:00Z".into());
    pushed.updated_at = "2026-12-12T12:15:00Z".into();
    github.put_pr(pushed);
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    assert!(alerts(&engine, &InboxReason::CheckFailed).is_empty());
}

#[tokio::test]
async fn a_failed_run_alert_targets_its_attempt_and_a_successful_rerun_retires_it() {
    let (engine, github, clock, _dir) = setup().await;
    github.put_run(run(
        300,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
    ));
    let first = engine.advance(Attention::Focused).await;
    let failed = alerts(&engine, &InboxReason::RunFailed);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(
        failed[0].target,
        Some(InboxTarget::RunAttempt {
            repo: repo(),
            repo_id: None,
            run_id: "300".into(),
            attempt: 1,
        })
    );
    assert!(first.changed.inbox.contains(&failed[0].key));

    // Attempt 2 succeeds: the failure of attempt 1 is fixed.
    github.put_run(run(
        300,
        2,
        RunStatus::Completed,
        Some(RunConclusion::Success),
    ));
    clock.advance(NEXT_READ_MS);
    let rerun = engine.advance(Attention::Focused).await;
    assert!(alerts(&engine, &InboxReason::RunFailed).is_empty());
    assert!(rerun.changed.inbox.contains(&failed[0].key));
}

#[tokio::test]
async fn a_stuck_run_raises_an_alert_that_completion_retires() {
    let (engine, github, clock, _dir) = setup().await;
    github.put_run(run(88, 1, RunStatus::InProgress, None));
    engine.advance(Attention::Focused).await;
    clock.advance(STUCK_RUN_THRESHOLD_MS + 10_000);
    engine.advance(Attention::Focused).await;
    let stuck = alerts(&engine, &InboxReason::RunStuck);
    assert_eq!(stuck.len(), 1, "{stuck:?}");

    github.put_run(run(
        88,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Success),
    ));
    clock.advance(10_000);
    let done = engine.advance(Attention::Focused).await;
    assert!(alerts(&engine, &InboxReason::RunStuck).is_empty());
    assert!(done.changed.inbox.contains(&stuck[0].key));
}

#[tokio::test]
async fn a_bot_authored_pr_is_an_agent_on_first_sync_and_after_restart_before_any_agent_is_named() {
    // The PR screen never opened: no agent was ever named.
    let (engine, github, clock, dir) = setup_with_agents(&[]).await;
    let pr = bot(make_pr(30, "renovate[bot]", CheckRollupState::Failure));
    github.put_pr(pr.clone());
    github.put_pr_checks(
        repo(),
        &pr.head_oid,
        vec![failed_check(&pr.head_oid, 901, 300)],
    );
    // The viewer wins over a bot flag: their own PR is never an agent's.
    github.put_pr(bot(make_pr(31, "kuxyy", CheckRollupState::Success)));

    engine.advance(Attention::Focused).await;
    let opened = alerts(&engine, &InboxReason::AgentPrOpened);
    assert_eq!(opened.len(), 1, "only the bot's PR: {opened:?}");
    assert_eq!(opened[0].title, "PR #30");
    let failed = alerts(&engine, &InboxReason::CheckFailed);
    assert_eq!(failed.len(), 1, "its failing head is watched: {failed:?}");

    // After a restart nothing is named either; the bot's next failing head is still watched.
    drop(engine);
    let engine = open(&dir, &github, &clock);
    let mut moved = pr.clone();
    moved.head_oid = "sha_30_v2".into();
    moved.updated_at = "2026-12-12T12:10:00Z".into();
    github.put_pr(moved.clone());
    github.put_pr_checks(
        repo(),
        &moved.head_oid,
        vec![failed_check(&moved.head_oid, 902, 301)],
    );
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    let failed = alerts(&engine, &InboxReason::CheckFailed);
    assert_eq!(
        failed.len(),
        1,
        "the old head's alert is retired: {failed:?}"
    );
    match failed[0].target.as_ref().unwrap() {
        InboxTarget::PullRequestChecks {
            head_oid, job_id, ..
        } => {
            assert_eq!(head_oid, "sha_30_v2");
            assert_eq!(*job_id, Some(902));
        }
        other => panic!("unexpected target {other:?}"),
    }
    assert_eq!(alerts(&engine, &InboxReason::AgentPrOpened).len(), 1);
}

#[tokio::test]
async fn an_agent_named_late_raises_its_open_prs_alerts_once_and_nothing_stale() {
    let (engine, github, clock, _dir) = setup_with_agents(&[]).await;
    // Three PRs of an account GitHub does not flag as a bot.
    let open_pr = make_pr(40, "helper", CheckRollupState::Failure);
    github.put_pr(open_pr.clone());
    github.put_pr_checks(
        repo(),
        &open_pr.head_oid,
        vec![failed_check(&open_pr.head_oid, 911, 310)],
    );
    let closing = make_pr(41, "helper", CheckRollupState::Success);
    github.put_pr(closing.clone());
    let moving = make_pr(42, "helper", CheckRollupState::Failure);
    github.put_pr(moving.clone());
    github.put_pr_checks(
        repo(),
        &moving.head_oid,
        vec![failed_check(&moving.head_oid, 912, 311)],
    );
    engine.advance(Attention::Focused).await;
    assert!(alerts(&engine, &InboxReason::AgentPrOpened).is_empty());
    assert!(alerts(&engine, &InboxReason::CheckFailed).is_empty());
    // The other PRs' check facts exist only once a visible PR's checks are read.
    engine
        .set_visible_prs(vec!["PR_40".into(), "PR_42".into()])
        .await;
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    assert!(
        alerts(&engine, &InboxReason::CheckFailed).is_empty(),
        "not an agent yet"
    );

    // Before "helper" is named: #41 closes and #42 moves to a passing head.
    let mut closed = closing.clone();
    closed.state = PrState::Closed;
    closed.closed_at = Some("2026-12-12T12:20:00Z".into());
    closed.updated_at = "2026-12-12T12:20:00Z".into();
    github.put_pr(closed);
    let mut moved = moving.clone();
    moved.head_oid = "sha_42_v2".into();
    moved.check_rollup = CheckRollupState::Pending;
    moved.updated_at = "2026-12-12T12:20:00Z".into();
    github.put_pr(moved);
    engine.set_visible_prs(Vec::new()).await;
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;

    engine.set_known_agents(vec!["helper".into()]).await;
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    let mut opened: Vec<String> = alerts(&engine, &InboxReason::AgentPrOpened)
        .into_iter()
        .map(|a| a.title)
        .collect();
    opened.sort();
    // The open PRs, not #41, closed before its author was known.
    assert_eq!(opened, ["PR #40", "PR #42"]);
    let failed = alerts(&engine, &InboxReason::CheckFailed);
    assert_eq!(
        failed.len(),
        1,
        "only #40's current head, not #42's old one: {failed:?}"
    );
    assert_eq!(failed[0].title, "PR #40");

    // Named again on later advances: no duplicate.
    for _ in 0..2 {
        clock.advance(NEXT_READ_MS);
        engine.advance(Attention::Focused).await;
    }
    assert_eq!(alerts(&engine, &InboxReason::AgentPrOpened).len(), 2);
    assert_eq!(alerts(&engine, &InboxReason::CheckFailed).len(), 1);
}

#[tokio::test]
async fn replayed_facts_after_restarts_keep_one_alert_and_its_read_state() {
    let (engine, github, clock, dir) = setup_with_agents(&[]).await;
    github.put_pr(bot(make_pr(50, "renovate[bot]", CheckRollupState::Success)));
    github.put_pr(make_pr(51, "helper", CheckRollupState::Success));
    engine.advance(Attention::Focused).await;
    let opened = alerts(&engine, &InboxReason::AgentPrOpened);
    assert_eq!(opened.len(), 1);
    engine
        .execute(Action::MarkInboxRead {
            key: opened[0].key.clone(),
            observed_revision: opened[0].revision.clone(),
        })
        .unwrap();

    // A restart replays what the cache holds: the read alert stays one, and read.
    drop(engine);
    let engine = open(&dir, &github, &clock);
    for _ in 0..2 {
        clock.advance(NEXT_READ_MS);
        engine.advance(Attention::Focused).await;
    }
    let opened = alerts(&engine, &InboxReason::AgentPrOpened);
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert!(
        !opened[0].unread,
        "a replay does not bring a read alert back"
    );

    // #51's opening waited through the restart; naming its author raises it once.
    engine.set_known_agents(vec!["helper".into()]).await;
    for _ in 0..2 {
        clock.advance(NEXT_READ_MS);
        engine.advance(Attention::Focused).await;
    }
    let mut titles: Vec<String> = alerts(&engine, &InboxReason::AgentPrOpened)
        .into_iter()
        .map(|a| a.title)
        .collect();
    titles.sort();
    assert_eq!(titles, ["PR #50", "PR #51"]);
}

#[tokio::test]
async fn a_pr_closed_and_reopened_on_the_same_failing_head_raises_a_new_occurrence() {
    let (engine, github, clock, _dir) = setup().await;
    let pr = make_pr(30, "kuxyy", CheckRollupState::Failure);
    github.put_pr(pr.clone());
    engine.advance(Attention::Focused).await;
    let first = alerts(&engine, &InboxReason::CheckFailed);
    assert_eq!(first.len(), 1);

    // Closed: its checks no longer need anyone.
    let mut closed = pr.clone();
    closed.state = PrState::Closed;
    closed.closed_at = Some("2026-12-12T12:05:00Z".into());
    closed.updated_at = "2026-12-12T12:05:00Z".into();
    github.put_pr(closed);
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    assert!(alerts(&engine, &InboxReason::CheckFailed).is_empty());

    // Reopened on the same head, still failing: a new episode, not the old one.
    let mut reopened = pr;
    reopened.updated_at = "2026-12-12T12:10:00Z".into();
    github.put_pr(reopened);
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    let again = alerts(&engine, &InboxReason::CheckFailed);
    assert_eq!(
        again.len(),
        1,
        "the failure needs the viewer again: {again:?}"
    );
    assert_ne!(
        again[0].key, first[0].key,
        "a new occurrence after the close"
    );
}
