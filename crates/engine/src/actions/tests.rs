//! Offline deterministic tests for Milestone 9 (Actions).

use std::collections::BTreeMap;
use std::sync::Arc;

use super::dispatch::{
    DispatchValidationError, parse_workflow_dispatch_yaml, resolve_and_validate_inputs,
};
use super::log_tail::compute_tail_range;
use super::model::{
    ActionsCommandKind, ActionsCommandState, DispatchRequest, JobStep, LogTailScope, LogTailState,
    LogTailUnavailableReason, RunConclusion, RunStatus, RunTransitionKind, STUCK_RUN_THRESHOLD_MS,
    Workflow, WorkflowJob, WorkflowRun, WorkflowState,
};
use crate::clock::{Clock, FakeClock, Timestamp};
use crate::github::fake::actions::FakeJobLog;
use crate::github::{FakeGithub, GithubError};
use crate::model::RepoRef;
use crate::sync::Attention;
use crate::sync::held_in_tests::{Held, rate_limited};
use crate::{Config, Deps, Engine, Sources};

fn repo() -> RepoRef {
    RepoRef::new("kuxyy", "pard")
}

fn sample_workflow(id: u64, name: &str, path: &str, dispatchable: bool) -> Workflow {
    Workflow {
        id,
        node_id: format!("W_{id}"),
        repo: repo(),
        name: name.into(),
        path: path.into(),
        state: WorkflowState::Active,
        dispatchable,
        html_url: format!("https://github.com/kuxyy/pard/actions/workflows/{id}"),
        updated_at: "2026-12-12T10:00:00Z".into(),
    }
}

fn sample_run(
    id: u64,
    workflow_id: u64,
    attempt: u32,
    status: RunStatus,
    conclusion: Option<RunConclusion>,
    created_at: &str,
    updated_at: &str,
) -> WorkflowRun {
    WorkflowRun {
        id,
        node_id: format!("WR_{id}"),
        repo: repo(),
        workflow_id,
        workflow_name: "CI".into(),
        name: format!("CI #{id}"),
        run_number: id,
        attempt,
        status,
        conclusion,
        head_sha: format!("sha{id}a{attempt}"),
        head_branch: "main".into(),
        event: "workflow_dispatch".into(),
        actor_login: "kuxyy".into(),
        actor_avatar_url: "https://avatars.githubusercontent.com/u/1".into(),
        html_url: format!("https://github.com/kuxyy/pard/actions/runs/{id}"),
        created_at: created_at.into(),
        started_at: Some(created_at.into()),
        updated_at: updated_at.into(),
        completed_at: status.is_completed().then(|| updated_at.into()),
        last_transition_at: 0,
        last_active_observed_at: None,
    }
}

fn sample_job(
    id: u64,
    run_id: u64,
    attempt: u32,
    status: RunStatus,
    conclusion: Option<RunConclusion>,
    steps: Vec<JobStep>,
) -> WorkflowJob {
    WorkflowJob {
        id,
        run_id,
        run_attempt: attempt,
        repo: repo(),
        name: format!("job-{id}"),
        status,
        conclusion,
        started_at: Some("2026-12-12T10:00:00Z".into()),
        completed_at: status.is_completed().then(|| "2026-12-12T10:01:00Z".into()),
        html_url: format!("https://github.com/kuxyy/pard/actions/runs/{run_id}/job/{id}"),
        steps,
    }
}

async fn setup_engine(
    github: Arc<FakeGithub>,
    clock: Arc<FakeClock>,
    dir: &std::path::Path,
) -> Engine {
    let engine = Engine::open(
        Config {
            data_dir: dir.to_path_buf(),
        },
        Deps { github, clock },
    )
    .unwrap();
    engine
        .set_sources(Sources {
            repos: vec![repo()],
        })
        .await
        .unwrap();
    engine
}

#[test]
fn dispatch_yaml_parses_defaults_types_and_choices_and_validates() {
    let yaml = r#"
name: Deploy
on:
  workflow_dispatch:
    inputs:
      env:
        description: Target environment
        required: true
        type: choice
        default: staging
        options:
          - staging
          - prod
      dry_run:
        type: boolean
        default: true
      retries:
        type: number
        required: true
      tag:
        type: string
        required: false
"#;
    let schema = parse_workflow_dispatch_yaml(repo(), 10, "main".into(), yaml);
    assert!(schema.dispatchable);
    assert_eq!(schema.inputs.len(), 4);

    // Missing required `retries` fails.
    let err = resolve_and_validate_inputs(&schema, "main", &BTreeMap::new()).unwrap_err();
    assert_eq!(
        err,
        DispatchValidationError::MissingRequired("retries".into())
    );

    // Invalid choice fails.
    let mut bad_choice = BTreeMap::new();
    bad_choice.insert("env".into(), "dev".into());
    bad_choice.insert("retries".into(), "3".into());
    assert!(matches!(
        resolve_and_validate_inputs(&schema, "main", &bad_choice),
        Err(DispatchValidationError::InvalidChoice { .. })
    ));

    // Invalid boolean fails.
    let mut bad_bool = BTreeMap::new();
    bad_bool.insert("retries".into(), "2".into());
    bad_bool.insert("dry_run".into(), "maybe".into());
    assert!(matches!(
        resolve_and_validate_inputs(&schema, "main", &bad_bool),
        Err(DispatchValidationError::InvalidBoolean { .. })
    ));

    // Valid with defaults applied.
    let mut valid = BTreeMap::new();
    valid.insert("retries".into(), "3".into());
    let resolved = resolve_and_validate_inputs(&schema, "main", &valid).unwrap();
    assert_eq!(resolved.get("env").map(String::as_str), Some("staging"));
    assert_eq!(resolved.get("dry_run").map(String::as_str), Some("true"));
    assert_eq!(resolved.get("retries").map(String::as_str), Some("3"));
    assert!(!resolved.contains_key("tag"));
}

#[tokio::test]
async fn delayed_dispatch_two_matching_runs_and_lost_response_never_replays() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_workflow(sample_workflow(
        10,
        "Release",
        ".github/workflows/release.yml",
        true,
    ));
    github.put_workflow_file(
        repo(),
        ".github/workflows/release.yml",
        "main",
        "on:\n  workflow_dispatch:\n    inputs:\n      target:\n        required: true\n        type: choice\n        options: [alpha, beta]\n",
    );
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;

    // Initial sync brings the workflow.
    engine.advance_and_serve(Attention::Focused).await;

    // Load dispatch schema on demand via advance.
    engine.request_dispatch_schema(repo(), 10, "main".into());
    engine.advance_and_serve(Attention::Focused).await;

    // Invalid input queues nothing.
    let mut bad = BTreeMap::new();
    bad.insert("target".into(), "gamma".into());
    let err = engine
        .dispatch_workflow(DispatchRequest {
            repo: repo(),
            workflow_id: 10,
            git_ref: "main".into(),
            inputs: bad,
        })
        .unwrap_err();
    assert!(err.to_string().contains("alpha, beta"));
    assert!(engine.snapshot().unwrap().actions_commands.is_empty());

    // Valid dispatch queues Pending, then Accepted on 204 without synthesizing a run ID.
    let mut good = BTreeMap::new();
    good.insert("target".into(), "alpha".into());
    let (action_id, _) = engine
        .dispatch_workflow(DispatchRequest {
            repo: repo(),
            workflow_id: 10,
            git_ref: "main".into(),
            inputs: good.clone(),
        })
        .unwrap();
    let snap = engine.snapshot().unwrap();
    assert_eq!(snap.actions_commands.len(), 1);
    assert_eq!(snap.actions_commands[0].action_id, action_id);
    assert_eq!(snap.actions_commands[0].state, ActionsCommandState::Pending);
    assert!(snap.actions_runs.is_empty(), "must not synthesize a run ID");

    engine.advance_and_serve(Attention::Focused).await;
    let snap = engine.snapshot().unwrap();
    assert_eq!(
        snap.actions_commands[0].state,
        ActionsCommandState::Accepted
    );
    assert!(
        snap.actions_runs.is_empty(),
        "delayed dispatch: run not visible yet, acceptance shown separately"
    );

    // Two matching concurrent runs appear later on GitHub.
    clock.advance(30_000);
    github.put_run(sample_run(
        201,
        10,
        1,
        RunStatus::Queued,
        None,
        "2026-12-12T10:00:30Z",
        "2026-12-12T10:00:30Z",
    ));
    github.put_run(sample_run(
        202,
        10,
        1,
        RunStatus::InProgress,
        None,
        "2026-12-12T10:00:31Z",
        "2026-12-12T10:00:31Z",
    ));
    engine.advance_and_serve(Attention::Focused).await;
    let snap = engine.snapshot().unwrap();
    assert_eq!(snap.actions_runs.len(), 2);
    assert_eq!(github.actions_dispatches().len(), 1);

    // Lost dispatch response (`NoAnswer`) becomes `Unknown` and is NEVER replayed.
    github.fail_next_actions_command(GithubError::NoAnswer("timeout".into()));
    let (lost_id, _) = engine
        .dispatch_workflow(DispatchRequest {
            repo: repo(),
            workflow_id: 10,
            git_ref: "main".into(),
            inputs: good,
        })
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;
    let lost_cmd = engine
        .snapshot()
        .unwrap()
        .actions_commands
        .into_iter()
        .find(|c| c.action_id == lost_id)
        .unwrap();
    assert!(matches!(
        lost_cmd.state,
        ActionsCommandState::Unknown { .. }
    ));

    // Advancing again must NOT replay the lost dispatch.
    clock.advance(60_000);
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(github.actions_dispatches().len(), 1);
}

#[tokio::test]
async fn old_run_reappearing_as_attempt_2_and_stale_attempt_1_jobs_stay_isolated() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    // Force page size 2 so old run #1 is beyond page 1.
    github.set_actions_runs_page_size(2);
    github.put_workflow(sample_workflow(1, "CI", ".github/workflows/ci.yml", false));
    github.put_run(sample_run(
        1,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        "2026-12-01T10:00:00Z",
        "2026-12-01T10:05:00Z",
    ));
    for n in 2..=8 {
        github.put_run(sample_run(
            n,
            1,
            1,
            RunStatus::Completed,
            Some(RunConclusion::Success),
            &format!("2026-12-12T10:0{n}:00Z"),
            &format!("2026-12-12T10:0{n}:30Z"),
        ));
    }
    github.put_job(sample_job(
        1001,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        vec![JobStep {
            number: 1,
            name: "cargo test".into(),
            status: RunStatus::Completed,
            conclusion: Some(RunConclusion::Failure),
            started_at: None,
            completed_at: None,
        }],
    ));

    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;

    // Now old run #1 (created 11 days ago, past page 3!) reappears as attempt 2 in_progress.
    clock.advance(30_000);
    github.put_run(sample_run(
        1,
        1,
        2,
        RunStatus::InProgress,
        None,
        "2026-12-01T10:00:00Z",
        "2026-12-12T10:30:00Z",
    ));
    github.put_job(sample_job(
        2001,
        1,
        2,
        RunStatus::InProgress,
        None,
        vec![JobStep {
            number: 1,
            name: "cargo test".into(),
            status: RunStatus::InProgress,
            conclusion: None,
            started_at: None,
            completed_at: None,
        }],
    ));

    engine.advance_and_serve(Attention::Focused).await;
    let run = engine
        .snapshot()
        .unwrap()
        .actions_runs
        .into_iter()
        .find(|r| r.id == 1)
        .expect("old run reappearing as attempt 2 must be discovered via active status query");
    assert_eq!(run.attempt, 2);
    assert_eq!(run.status, RunStatus::InProgress);

    // Fetch jobs for attempt 2, then fetch late jobs for attempt 1.
    engine.request_run_detail(repo(), 1, 2);
    engine.advance_and_serve(Attention::Focused).await;
    engine.request_run_detail(repo(), 1, 1);
    engine.advance_and_serve(Attention::Focused).await;

    let detail_a2 = engine.run_detail(&repo(), 1, 2, None).unwrap();
    let detail_a1 = engine.run_detail(&repo(), 1, 1, None).unwrap();
    assert_eq!(detail_a2.jobs.len(), 1);
    assert_eq!(detail_a2.jobs[0].id, 2001);
    assert_eq!(detail_a1.jobs.len(), 1);
    assert_eq!(detail_a1.jobs[0].id, 1001);

    // Stale attempt 1 cancel/rerun must be rejected before sending.
    let err = engine.cancel_workflow_run(repo(), 1, 1).unwrap_err();
    assert!(err.to_string().contains("stale attempt 1"));
    assert!(github.actions_cancels().is_empty());
}

#[tokio::test]
async fn cancellation_racing_completion_rejects_and_preserves_completed_state() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(sample_run(
        50,
        1,
        1,
        RunStatus::InProgress,
        None,
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:00:10Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;

    // User queues cancel while local cache sees InProgress.
    let (action_id, _) = engine.cancel_workflow_run(repo(), 50, 1).unwrap();

    // Before advance sends the cancel, the run completes remotely!
    github.put_run(sample_run(
        50,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Success),
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:00:20Z",
    ));

    clock.advance(12_000);
    engine.advance_and_serve(Attention::Focused).await;

    let snap = engine.snapshot().unwrap();
    let cmd = snap
        .actions_commands
        .into_iter()
        .find(|c| c.action_id == action_id)
        .unwrap();
    assert_eq!(cmd.kind, ActionsCommandKind::Cancel);
    assert!(matches!(cmd.state, ActionsCommandState::Rejected { .. }));

    let run = snap.actions_runs.into_iter().find(|r| r.id == 50).unwrap();
    assert_eq!(run.status, RunStatus::Completed);
    assert_eq!(run.conclusion, Some(RunConclusion::Success));
}

#[tokio::test]
async fn active_run_refreshes_within_15_seconds_and_follows_to_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(sample_run(
        77,
        1,
        1,
        RunStatus::InProgress,
        None,
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path())
        .await
        .with_warm_up(false);
    let first = engine.advance_and_serve(Attention::Focused).await;

    // Next wake must be within 15 s because an active run exists.
    assert!(
        first.next_wake.0 - clock.now().0 <= 15_000,
        "expected next_wake <= 15s, got {}ms",
        first.next_wake.0 - clock.now().0
    );

    // Run completes remotely; advancing to next_wake observes it within 15 s.
    let change_at = clock.now().0 + 1_000;
    github.put_run(sample_run(
        77,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Success),
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:00:11Z",
    ));
    clock.advance(first.next_wake.0 - clock.now().0);
    engine.advance_and_serve(Attention::Focused).await;
    let observed_at = clock.now().0;
    assert!(observed_at - change_at <= 15_000);

    let run = engine
        .snapshot()
        .unwrap()
        .actions_runs
        .into_iter()
        .find(|r| r.id == 77)
        .unwrap();
    assert_eq!(run.status, RunStatus::Completed);
    assert_eq!(run.conclusion, Some(RunConclusion::Success));
}

#[tokio::test]
async fn stuck_threshold_just_before_at_threshold_stalled_reader_and_clearing() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    let start_ms = 1_765_536_000_000i64; // 2025-12-12T...
    github.put_run(sample_run(
        88,
        1,
        1,
        RunStatus::InProgress,
        None,
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(start_ms)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    // First observation sets last_transition_at = start_ms.
    engine.advance_and_serve(Attention::Focused).await;

    // Just before threshold (30m - 1ms): NOT stuck.
    clock.advance(STUCK_RUN_THRESHOLD_MS - 1);
    engine.advance_and_serve(Attention::Focused).await;
    assert!(
        engine.snapshot().unwrap().actions_transitions.is_empty(),
        "must not emit stuck before 30 min threshold"
    );

    // At threshold, if the Reader fails (stalled), must NOT establish a stuck run.
    clock.advance(10_000);
    github.fail_next_actions_read(GithubError::Network("offline".into()));
    engine.advance_and_serve(Attention::Focused).await;
    assert!(
        engine.snapshot().unwrap().actions_transitions.is_empty(),
        "a stalled Reader alone cannot establish a stuck run"
    );

    // Next fresh active observation establishes the stuck transition once.
    clock.advance(10_000);
    engine.advance_and_serve(Attention::Focused).await;
    let transitions = engine.snapshot().unwrap().actions_transitions;
    assert_eq!(transitions.len(), 1);
    assert_eq!(transitions[0].kind, RunTransitionKind::Stuck);
    assert!(transitions[0].active);

    // Completion clears stuck and emits Failed when conclusion is failure.
    clock.advance(10_000);
    github.put_run(sample_run(
        88,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:31:00Z",
    ));
    engine.advance_and_serve(Attention::Focused).await;
    let transitions = engine.snapshot().unwrap().actions_transitions;
    let stuck = transitions
        .iter()
        .find(|t| t.kind == RunTransitionKind::Stuck)
        .unwrap();
    let failed = transitions
        .iter()
        .find(|t| t.kind == RunTransitionKind::Failed)
        .unwrap();
    assert!(!stuck.active, "stuck must clear on completion");
    assert!(
        failed.active,
        "failed transition emitted on failed conclusion"
    );
}

#[tokio::test]
async fn bounded_log_tail_exact_range_empty_short_ignored_expired_and_step_label() {
    // Exact contract math: L = 45,765, N = 2,048 => bytes=43717-45764
    assert_eq!(compute_tail_range(45_765, 2_048), Some((43_717, 45_764)));

    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(sample_run(
        90,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:01:00Z",
    ));
    github.put_job(sample_job(
        501,
        90,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        vec![JobStep {
            number: 2,
            name: "Run tests".into(),
            status: RunStatus::Completed,
            conclusion: Some(RunConclusion::Failure),
            started_at: None,
            completed_at: None,
        }],
    ));

    // Build a 45,765-byte log ending with known step markers (a header starts a line).
    let tail_marker = "\n##[group]Run tests\n##[endgroup]\nerror: assertion failed\n";
    let mut big_log = vec![b'x'; 45_765 - tail_marker.len()];
    big_log.extend_from_slice(tail_marker.as_bytes());
    assert_eq!(big_log.len(), 45_765);
    github.put_job_log(repo(), 501, FakeJobLog::Bytes(big_log));

    // Empty, short, ignored, expired, missing-length logs on other job IDs.
    github.put_job_log(repo(), 502, FakeJobLog::Bytes(Vec::new()));
    github.put_job_log(
        repo(),
        503,
        FakeJobLog::Bytes(b"short plain output\n".to_vec()),
    );
    github.put_job_log(
        repo(),
        504,
        FakeJobLog::IgnoredRange {
            total_bytes: 50_000,
        },
    );
    github.put_job_log(repo(), 505, FakeJobLog::ExpiredOnHead);
    github.put_job_log(
        repo(),
        506,
        FakeJobLog::ExpiredOnGet {
            total_bytes: 10_000,
        },
    );
    github.put_job_log(repo(), 507, FakeJobLog::MissingLength);

    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;
    engine.request_run_detail(repo(), 90, 1);
    engine.advance_and_serve(Attention::Focused).await;

    // 1. L = 45,765, N = 2,048 -> bytes=43717-45764 and FailedStep label.
    engine.request_log_tail(repo(), 90, 1, 501, 2_048);
    engine.advance_and_serve(Attention::Focused).await;
    let ranges = github.actions_range_requests();
    assert_eq!(ranges.len(), 1);
    assert_eq!(
        (ranges[0].1, ranges[0].2, ranges[0].3),
        (43_717, 45_764, 2_048)
    );
    let detail = engine.run_detail(&repo(), 90, 1, Some(501)).unwrap();
    match detail.log_tail.unwrap() {
        LogTailState::Ready {
            text,
            scope,
            byte_start,
            byte_end,
            total_bytes,
            truncated,
        } => {
            assert_eq!(
                (byte_start, byte_end, total_bytes, truncated),
                (43_717, 45_764, 45_765, true)
            );
            assert_eq!(
                scope,
                LogTailScope::FailedStep {
                    step_name: "Run tests".into()
                }
            );
            assert!(text.contains("error: assertion failed"));
        }
        other => panic!("expected Ready, got {other:?}"),
    }

    // 2. Empty log (L = 0) -> Empty, no extra range GET.
    engine.request_log_tail(repo(), 90, 1, 502, 2_048);
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        engine
            .run_detail(&repo(), 90, 1, Some(502))
            .unwrap()
            .log_tail,
        Some(LogTailState::Empty)
    );
    assert_eq!(github.actions_range_requests().len(), 1);

    // 3. Short log without step markers -> JobTail, truncated = false.
    engine.request_log_tail(repo(), 90, 1, 503, 2_048);
    engine.advance_and_serve(Attention::Focused).await;
    match engine
        .run_detail(&repo(), 90, 1, Some(503))
        .unwrap()
        .log_tail
        .unwrap()
    {
        LogTailState::Ready {
            text,
            scope,
            truncated,
            ..
        } => {
            assert_eq!(text, "short plain output\n");
            assert_eq!(scope, LogTailScope::JobTail);
            assert!(!truncated);
        }
        other => panic!("expected Ready JobTail, got {other:?}"),
    }

    // 4. Ignored range -> Unavailable(IgnoredRange)
    engine.request_log_tail(repo(), 90, 1, 504, 2_048);
    engine.advance_and_serve(Attention::Focused).await;
    assert!(matches!(
        engine
            .run_detail(&repo(), 90, 1, Some(504))
            .unwrap()
            .log_tail,
        Some(LogTailState::Unavailable {
            reason: LogTailUnavailableReason::IgnoredRange,
            ..
        })
    ));

    // 5. Expired on HEAD & Expired on GET -> Unavailable(ExpiredUrl)
    for jid in [505, 506] {
        engine.request_log_tail(repo(), 90, 1, jid, 2_048);
        engine.advance_and_serve(Attention::Focused).await;
        assert!(matches!(
            engine
                .run_detail(&repo(), 90, 1, Some(jid))
                .unwrap()
                .log_tail,
            Some(LogTailState::Unavailable {
                reason: LogTailUnavailableReason::ExpiredUrl,
                ..
            })
        ));
    }

    // 6. Missing Content-Length -> Unavailable(MissingLength)
    engine.request_log_tail(repo(), 90, 1, 507, 2_048);
    engine.advance_and_serve(Attention::Focused).await;
    assert!(matches!(
        engine
            .run_detail(&repo(), 90, 1, Some(507))
            .unwrap()
            .log_tail,
        Some(LogTailState::Unavailable {
            reason: LogTailUnavailableReason::MissingLength,
            ..
        })
    ));

    // Startup Snapshot never carries log text.
    let snap_debug = format!("{:?}", engine.snapshot().unwrap());
    assert!(!snap_debug.contains("error: assertion failed"));
}

#[tokio::test]
async fn m7_bridge_lookup_and_failed_job_retry_and_cache_rebuild_preserves_state() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(sample_run(
        300,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:02:00Z",
    ));
    github.put_job(sample_job(
        901,
        300,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        vec![JobStep {
            number: 1,
            name: "clippy".into(),
            status: RunStatus::Completed,
            conclusion: Some(RunConclusion::Failure),
            started_at: None,
            completed_at: None,
        }],
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path())
        .await
        .with_warm_up(false);
    engine.advance_and_serve(Attention::Focused).await;

    // Before lookup demand, M7 sees None (distinct from loaded).
    let bridge = engine.m7_actions_bridge();
    assert_eq!(bridge.lookup_job_steps(&repo(), 300, 1, 901).unwrap(), None);
    bridge.request_job_lookup(repo(), 300, 1);
    engine.advance_and_serve(Attention::Focused).await;

    let summary = engine
        .m7_actions_bridge()
        .lookup_job_steps(&repo(), 300, 1, 901)
        .unwrap()
        .unwrap();
    assert_eq!(summary.failed_step_names, vec!["clippy"]);

    // Retry failed jobs through M7 bridge.
    let (action_id, _) = engine
        .m7_actions_bridge()
        .retry_failed_jobs(repo(), 300, 1)
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(github.actions_reruns().len(), 1);
    assert!(github.actions_reruns()[0].failed_only);

    // Delete cache.db and reopen: state.db command acceptance survives, cache rebuilds.
    drop(engine);
    std::fs::remove_file(dir.path().join("cache.db")).unwrap();
    let reopened = Engine::open(
        Config {
            data_dir: dir.path().to_path_buf(),
        },
        Deps {
            github: github.clone(),
            clock: clock.clone(),
        },
    )
    .unwrap();
    let snap = reopened.snapshot().unwrap();
    assert!(snap.actions_runs.is_empty(), "cache.db was deleted");
    assert!(
        snap.actions_commands
            .iter()
            .any(|c| c.action_id == action_id && c.state == ActionsCommandState::Accepted),
        "state.db command acceptance must survive cache rebuild"
    );
    reopened.advance_and_serve(Attention::Focused).await;
    assert_eq!(reopened.snapshot().unwrap().actions_runs.len(), 1);
}

#[tokio::test]
async fn simulated_day_with_10_repos_including_actions_stays_under_30_percent() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    let repos: Vec<RepoRef> = (1..=10)
        .map(|i| RepoRef::new("kuxyy", &format!("repo-{i}")))
        .collect();
    for (idx, r) in repos.iter().enumerate() {
        github.add_repo(r.clone());
        let mut wf = sample_workflow(100 + idx as u64, "CI", ".github/workflows/ci.yml", false);
        wf.repo = r.clone();
        github.put_workflow(wf);
        let mut run = sample_run(
            1000 + idx as u64,
            100 + idx as u64,
            1,
            RunStatus::Completed,
            Some(RunConclusion::Success),
            "2026-12-12T08:00:00Z",
            "2026-12-12T08:02:00Z",
        );
        run.repo = r.clone();
        github.put_run(run);
    }

    let start = Timestamp(1_765_536_000_000);
    let clock = Arc::new(FakeClock::at(start));
    let engine = Engine::open(
        Config {
            data_dir: dir.path().to_path_buf(),
        },
        Deps {
            github: github.clone(),
            clock: clock.clone(),
        },
    )
    .unwrap();
    engine
        .set_sources(Sources {
            repos: repos.clone(),
        })
        .await
        .unwrap();

    // Simulate a full 24-hour day (8 focused hours + 16 background hours) across 10 repositories,
    // tracking a rolling 60-minute window and asserting successful advances and real activity.
    use crate::github::Usage;
    use std::collections::VecDeque;

    let day_end = start.0 + 24 * 60 * 60_000;
    let focused_end = start.0 + 8 * 60 * 60_000;
    let focused_run_start = start.0 + 60 * 60_000;
    let focused_run_done = focused_run_start + 2 * 60_000;
    let bg_run_start = start.0 + 10 * 60 * 60_000;
    let bg_run_done = bg_run_start + 10 * 60_000;

    let mut window: VecDeque<(i64, Usage)> = VecDeque::new();
    let mut peak = Usage::NONE;
    let mut total_spent = Usage::NONE;
    let mut focused_ticks = 0u32;
    let mut background_ticks = 0u32;
    let mut focused_run_seeded = false;
    let mut focused_run_completed = false;
    let mut bg_run_seeded = false;
    let mut bg_run_completed = false;
    let mut observed_active_run = false;

    while clock.now().0 < day_end {
        let now = clock.now();
        if !focused_run_seeded && now.0 >= focused_run_start {
            focused_run_seeded = true;
            let mut active = sample_run(
                9001,
                100,
                1,
                RunStatus::InProgress,
                None,
                "2026-12-12T09:10:00Z",
                "2026-12-12T09:10:00Z",
            );
            active.repo = repos[0].clone();
            github.put_run(active);
        }
        if !focused_run_completed && now.0 >= focused_run_done {
            focused_run_completed = true;
            let mut done = sample_run(
                9001,
                100,
                1,
                RunStatus::Completed,
                Some(RunConclusion::Success),
                "2026-12-12T09:10:00Z",
                "2026-12-12T09:12:00Z",
            );
            done.repo = repos[0].clone();
            github.put_run(done);
        }
        if !bg_run_seeded && now.0 >= bg_run_start {
            bg_run_seeded = true;
            let mut active = sample_run(
                9002,
                101,
                1,
                RunStatus::InProgress,
                None,
                "2026-12-12T18:00:00Z",
                "2026-12-12T18:00:00Z",
            );
            active.repo = repos[1].clone();
            github.put_run(active);
        }
        if !bg_run_completed && now.0 >= bg_run_done {
            bg_run_completed = true;
            let mut done = sample_run(
                9002,
                101,
                1,
                RunStatus::Completed,
                Some(RunConclusion::Success),
                "2026-12-12T18:00:00Z",
                "2026-12-12T18:10:00Z",
            );
            done.repo = repos[1].clone();
            github.put_run(done);
        }

        let attention = if now.0 < focused_end {
            focused_ticks += 1;
            Attention::Focused
        } else {
            background_ticks += 1;
            Attention::Background
        };

        let adv = engine.advance(attention).await;
        assert!(
            adv.failed.is_empty(),
            "unexpected failure during simulated day: {:?}",
            adv.failed
        );

        if focused_run_seeded && !focused_run_completed && !observed_active_run {
            observed_active_run = engine
                .snapshot()
                .unwrap()
                .actions_runs
                .iter()
                .any(|r| r.id == 9001 && r.status == RunStatus::InProgress);
        }

        total_spent = total_spent.plus(adv.spent);
        window.push_back((now.0, adv.spent));
        while window
            .front()
            .is_some_and(|(t, _)| now.0 - *t >= 60 * 60_000)
        {
            window.pop_front();
        }
        let hour = window.iter().fold(Usage::NONE, |acc, (_, u)| acc.plus(*u));
        peak.rest_requests = peak.rest_requests.max(hour.rest_requests);
        peak.graphql_points = peak.graphql_points.max(hour.graphql_points);

        let next = adv.next_wake.0.max(now.0 + 1_000).min(day_end);
        clock.advance(next - now.0);
    }

    assert!(focused_ticks > 0, "must exercise Focused attention");
    assert!(background_ticks > 0, "must exercise Background attention");
    assert!(
        total_spent.rest_requests > 0,
        "simulated day must perform real Actions reads"
    );
    assert!(
        observed_active_run,
        "focused simulated day must observe the active run in progress"
    );

    let snap = engine.snapshot().unwrap();
    assert_eq!(snap.actions_workflows.len(), 10);
    assert!(
        snap.actions_runs
            .iter()
            .any(|r| r.id == 9001 && r.status == RunStatus::Completed),
        "focused active run must be followed to completion"
    );
    assert!(
        snap.actions_runs
            .iter()
            .any(|r| r.id == 9002 && r.status == RunStatus::Completed),
        "background active run must be followed to completion"
    );

    // 30% of 5,000 = 1,500 requests/hour across any rolling 60-minute window.
    assert!(
        peak.rest_requests <= 1_500,
        "rolling peak REST hour {} exceeded 30% budget (1,500)",
        peak.rest_requests
    );
    assert!(
        peak.graphql_points <= 1_500,
        "rolling peak GraphQL hour {} exceeded 30% budget (1,500)",
        peak.graphql_points
    );
}

/// 2026-12-12T10:00:00Z: run, job and step times in these tests are on the same clock.
const STUCK_START_MS: i64 = 1_797_069_600_000;
const MINUTE: i64 = 60_000;

fn iso_at(minutes: i64) -> String {
    Timestamp(STUCK_START_MS + minutes * MINUTE).to_iso()
}

fn running_run(id: u64, status: RunStatus, updated_minute: i64) -> WorkflowRun {
    sample_run(id, 1, 1, status, None, &iso_at(0), &iso_at(updated_minute))
}

/// A running job whose first `done` steps finished five minutes apart and whose next step
/// started at `started_minute`.
fn advancing_job(id: u64, run_id: u64, done: u32, started_minute: i64) -> WorkflowJob {
    let mut steps: Vec<JobStep> = (1..=done)
        .map(|n| JobStep {
            number: n,
            name: format!("step {n}"),
            status: RunStatus::Completed,
            conclusion: Some(RunConclusion::Success),
            started_at: Some(iso_at(i64::from(n - 1) * 5)),
            completed_at: Some(iso_at(i64::from(n) * 5)),
        })
        .collect();
    steps.push(JobStep {
        number: done + 1,
        name: format!("step {}", done + 1),
        status: RunStatus::InProgress,
        conclusion: None,
        started_at: Some(iso_at(started_minute)),
        completed_at: None,
    });
    let mut job = sample_job(id, run_id, 1, RunStatus::InProgress, None, steps);
    job.started_at = Some(iso_at(0));
    job
}

fn stuck_transitions(engine: &Engine) -> Vec<(u64, bool)> {
    engine
        .snapshot()
        .unwrap()
        .actions_transitions
        .into_iter()
        .filter(|t| t.kind == RunTransitionKind::Stuck)
        .map(|t| (t.run_id, t.active))
        .collect()
}

#[tokio::test]
async fn a_run_whose_steps_advance_is_never_stuck_even_with_its_detail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(running_run(300, RunStatus::InProgress, 0));
    github.put_job(advancing_job(3001, 300, 0, 0));
    let clock = Arc::new(FakeClock::at(Timestamp(STUCK_START_MS)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;
    let before = github.calls_len();

    // Every five minutes a step finishes and the next starts. Nobody opens the run, and the
    // run's status never changes: only its jobs show the progress.
    for done in 1..=8u32 {
        clock.advance(5 * MINUTE);
        let minute = i64::from(done) * 5;
        github.put_run(running_run(300, RunStatus::InProgress, minute));
        github.put_job(advancing_job(3001, 300, done, minute));
        engine.advance_and_serve(Attention::Focused).await;
        assert_eq!(
            stuck_transitions(&engine),
            Vec::<(u64, bool)>::new(),
            "minute {minute}: a run with step progress is not stuck"
        );
    }

    // Only a run about to cross the threshold has its jobs read, not every run on every read.
    let job_reads = github.count_calls_since(before, |c| c == "list_run_jobs");
    assert!(
        (1..=2).contains(&job_reads),
        "40 minutes of progress cost {job_reads} job reads"
    );
}

#[tokio::test]
async fn updated_at_moving_without_step_progress_is_still_stuck() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(running_run(301, RunStatus::InProgress, 0));
    github.put_job(advancing_job(3011, 301, 0, 0));
    let clock = Arc::new(FakeClock::at(Timestamp(STUCK_START_MS)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;

    for minute in (5..=25).step_by(5) {
        clock.advance(5 * MINUTE);
        github.put_run(running_run(301, RunStatus::InProgress, minute));
        engine.advance_and_serve(Attention::Focused).await;
    }
    assert!(stuck_transitions(&engine).is_empty());

    clock.advance(5 * MINUTE);
    github.put_run(running_run(301, RunStatus::InProgress, 30));
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        stuck_transitions(&engine),
        vec![(301, true)],
        "a newer updated_at alone does not prove progress"
    );
}

#[tokio::test]
async fn a_queued_run_gets_stuck_and_clears_when_it_starts() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(running_run(302, RunStatus::Queued, 0));
    let clock = Arc::new(FakeClock::at(Timestamp(STUCK_START_MS)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;

    clock.advance(STUCK_RUN_THRESHOLD_MS - 1);
    engine.advance_and_serve(Attention::Focused).await;
    assert!(
        stuck_transitions(&engine).is_empty(),
        "29:59.999 is not stuck"
    );

    clock.advance(10_000);
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        stuck_transitions(&engine),
        vec![(302, true)],
        "queued 30 min"
    );

    clock.advance(MINUTE);
    github.put_run(running_run(302, RunStatus::InProgress, 31));
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        stuck_transitions(&engine),
        vec![(302, false)],
        "starting is a status transition and clears the stuck run"
    );
}

#[tokio::test]
async fn step_progress_after_stuck_clears_it_without_the_detail() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(running_run(303, RunStatus::InProgress, 0));
    github.put_job(advancing_job(3031, 303, 0, 0));
    let clock = Arc::new(FakeClock::at(Timestamp(STUCK_START_MS)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;
    clock.advance(30 * MINUTE);
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(stuck_transitions(&engine), vec![(303, true)]);

    // While stuck, each read does not read the jobs again.
    let before = github.calls_len();
    for _ in 0..6 {
        clock.advance(10_000);
        engine.advance_and_serve(Attention::Focused).await;
    }
    assert_eq!(
        github.count_calls_since(before, |c| c == "list_run_jobs"),
        0,
        "a stuck run's jobs are read again only after an interval"
    );

    // The step finally finishes at minute 33; nobody opens the run.
    github.put_job(advancing_job(3031, 303, 1, 33));
    for _ in 0..60 {
        clock.advance(10_000);
        engine.advance_and_serve(Attention::Focused).await;
    }
    assert_eq!(
        stuck_transitions(&engine),
        vec![(303, false)],
        "step progress clears the stuck run"
    );
}

/// Issue #31 Proof A: a stuck run's jobs page answers `304` while nothing moves, and GitHub
/// does not charge a `304`.
async fn stuck_run_with_jobs(
    run_id: u64,
    jobs: &[WorkflowJob],
    dir: &std::path::Path,
) -> (Arc<FakeGithub>, Arc<FakeClock>, Engine) {
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(running_run(run_id, RunStatus::InProgress, 0));
    for job in jobs {
        github.put_job(job.clone());
    }
    let clock = Arc::new(FakeClock::at(Timestamp(STUCK_START_MS)));
    let engine = setup_engine(github.clone(), clock.clone(), dir).await;
    engine.advance_and_serve(Attention::Focused).await;
    clock.advance(30 * MINUTE);
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(stuck_transitions(&engine), vec![(run_id, true)]);
    (github, clock, engine)
}

fn is_jobs_read(call: &'static str) -> bool {
    call == "list_run_jobs"
}

/// Architecture rule 14: the jobs of the latest runs are in `cache.db` before a run is opened,
/// asked for three a cycle, and a run read once is not asked for again.
#[tokio::test]
async fn the_jobs_of_the_latest_runs_are_cached_before_a_run_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    for id in 400..410 {
        github.put_run(sample_run(
            id,
            1,
            1,
            RunStatus::Completed,
            Some(RunConclusion::Success),
            &iso_at(i64::try_from(id).unwrap()),
            &iso_at(i64::try_from(id).unwrap()),
        ));
        github.put_job(sample_job(
            id * 10,
            id,
            1,
            RunStatus::Completed,
            Some(RunConclusion::Success),
            Vec::new(),
        ));
    }
    let clock = Arc::new(FakeClock::at(Timestamp(STUCK_START_MS)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;

    let before = github.calls_len();
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        github.count_calls_since(before, is_jobs_read),
        3,
        "three runs a cycle: the warm-up is paced"
    );
    for _ in 0..6 {
        clock.advance(3_000);
        engine.advance_and_serve(Attention::Focused).await;
    }
    for id in 400..410u64 {
        let detail = engine.run_detail(&repo(), id, 1, None).unwrap();
        assert_eq!(
            detail.jobs.len(),
            1,
            "run {id} has its jobs before it is opened"
        );
    }
    // Opening them reads the cache: no request, and a second round asks for none either.
    let calls = github.calls_len();
    for id in 400..410u64 {
        engine.run_detail(&repo(), id, 1, None).unwrap();
    }
    clock.advance(3_000);
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(github.count_calls_since(calls, is_jobs_read), 0);
}

#[tokio::test]
async fn an_unchanged_stuck_run_rereads_its_jobs_for_free_on_its_interval_only() {
    let dir = tempfile::tempdir().unwrap();
    let (github, clock, engine) =
        stuck_run_with_jobs(320, &[advancing_job(3201, 320, 0, 0)], dir.path()).await;

    let before = github.calls_len();
    for _ in 0..20 {
        clock.advance(MINUTE);
        engine.advance_and_serve(Attention::Focused).await;
    }
    let checks = github.count_calls_since(before, is_jobs_read);
    assert!(
        (1..=4).contains(&checks),
        "20 minutes stuck re-read the jobs {checks} times: once per interval, not every read"
    );
    assert_eq!(
        github.spent_since(before, is_jobs_read),
        crate::github::Usage::NONE,
        "unchanged jobs answer 304, which is free"
    );
    assert_eq!(stuck_transitions(&engine), vec![(320, true)]);
}

#[tokio::test]
async fn step_progress_on_a_stuck_run_changes_the_jobs_etag_and_clears_it() {
    let dir = tempfile::tempdir().unwrap();
    let (github, clock, engine) =
        stuck_run_with_jobs(321, &[advancing_job(3211, 321, 0, 0)], dir.path()).await;
    for _ in 0..6 {
        clock.advance(MINUTE);
        engine.advance_and_serve(Attention::Focused).await;
    }

    // The step finishes at minute 36; nobody opens the run.
    github.put_job(advancing_job(3211, 321, 1, 36));
    let before = github.calls_len();
    for _ in 0..6 {
        clock.advance(MINUTE);
        engine.advance_and_serve(Attention::Focused).await;
    }
    assert_eq!(
        github.spent_since(before, is_jobs_read),
        crate::github::Usage::rest(1),
        "the moved step changes the ETag: one 200"
    );
    assert_eq!(
        stuck_transitions(&engine),
        vec![(321, false)],
        "step progress clears the stuck run"
    );
    let detail = engine.run_detail(&repo(), 321, 1, None).unwrap();
    let steps = &detail.jobs[0].steps;
    assert_eq!(
        steps[0].status,
        RunStatus::Completed,
        "the new step state is kept"
    );
    assert_eq!(steps[1].status, RunStatus::InProgress);
}

#[tokio::test]
async fn a_stuck_run_with_jobs_over_one_page_never_hides_page_two_behind_a_304() {
    let dir = tempfile::tempdir().unwrap();
    let jobs: Vec<WorkflowJob> = (1..=crate::github::ACTIONS_PER_PAGE as u64 + 1)
        .map(|id| advancing_job(id, 322, 0, 0))
        .collect();
    let (github, clock, engine) = stuck_run_with_jobs(322, &jobs, dir.path()).await;

    // Only the last job, alone on page 2, moves.
    let last = crate::github::ACTIONS_PER_PAGE as u64 + 1;
    github.put_job(advancing_job(last, 322, 1, 31));
    let before = github.calls_len();
    for _ in 0..6 {
        clock.advance(MINUTE);
        engine.advance_and_serve(Attention::Focused).await;
    }
    assert_eq!(
        github.spent_since(before, is_jobs_read),
        crate::github::Usage::rest(2),
        "no page-1 ETag is kept, so both pages are read"
    );
    assert_eq!(
        stuck_transitions(&engine),
        vec![(322, false)],
        "progress on page 2 clears the stuck run"
    );
}

#[tokio::test]
async fn an_opened_run_detail_reads_unchanged_jobs_again_for_free() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(running_run(323, RunStatus::InProgress, 0));
    github.put_job(advancing_job(3231, 323, 1, 5));
    let clock = Arc::new(FakeClock::at(Timestamp(STUCK_START_MS)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path())
        .await
        .with_warm_up(false);
    engine.advance_and_serve(Attention::Focused).await;

    engine.request_run_detail(repo(), 323, 1);
    let before = github.calls_len();
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        github.spent_since(before, is_jobs_read),
        crate::github::Usage::rest(1)
    );

    clock.advance(MINUTE);
    engine.request_run_detail(repo(), 323, 1);
    let before = github.calls_len();
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(github.count_calls_since(before, is_jobs_read), 1);
    assert_eq!(
        github.spent_since(before, is_jobs_read),
        crate::github::Usage::NONE,
        "the same jobs answer 304"
    );
    let detail = engine.run_detail(&repo(), 323, 1, None).unwrap();
    assert_eq!(detail.jobs_read, super::model::ReadPhase::Complete);
    assert_eq!(detail.jobs.len(), 1, "the cached jobs stay");
    assert_eq!(detail.jobs[0].steps.len(), 2);
}

#[tokio::test]
async fn job_reads_for_stuck_candidates_are_capped_per_read() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    for id in 310..314 {
        github.put_run(running_run(id, RunStatus::InProgress, 0));
    }
    let clock = Arc::new(FakeClock::at(Timestamp(STUCK_START_MS)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;

    clock.advance(30 * MINUTE);
    let before = github.calls_len();
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        github.count_calls_since(before, |c| c == "list_run_jobs"),
        2,
        "at most two job reads per runs read"
    );
    assert_eq!(
        stuck_transitions(&engine).len(),
        2,
        "a run whose jobs were not read waits for its read before it is stuck"
    );

    clock.advance(10_000);
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(stuck_transitions(&engine).len(), 4);
}

#[tokio::test]
async fn an_unchanged_active_list_costs_no_read_per_running_run() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    for id in [401, 402, 403] {
        github.put_run(sample_run(
            id,
            1,
            1,
            RunStatus::InProgress,
            None,
            "2026-12-12T10:00:00Z",
            "2026-12-12T10:00:00Z",
        ));
    }
    let clock = Arc::new(FakeClock::at(Timestamp(1_797_069_600_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;

    let before = github.calls_len();
    for _ in 0..6 {
        clock.advance(10_000);
        engine.advance_and_serve(Attention::Focused).await;
    }
    assert_eq!(
        github.count_calls_since(before, |c| c == "get_workflow_run"),
        0,
        "a 304 on the in-progress list already says those runs are still running"
    );
    let running = engine
        .snapshot()
        .unwrap()
        .actions_runs
        .into_iter()
        .filter(|r| r.status == RunStatus::InProgress)
        .count();
    assert_eq!(running, 3);

    // A run that finishes changes the list: it is followed to its end at once.
    github.put_run(sample_run(
        402,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Success),
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:05:00Z",
    ));
    clock.advance(10_000);
    engine.advance_and_serve(Attention::Focused).await;
    let done = engine
        .snapshot()
        .unwrap()
        .actions_runs
        .into_iter()
        .find(|r| r.id == 402)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
}

/// Marks every queued write `sending`, as a crash in the middle of a send leaves it.
fn crash_while_sending(engine: &Engine) {
    engine
        .storage
        .state
        .call(|c| {
            c.execute(
                "UPDATE write_queue SET state = 'sending' WHERE state = 'pending'",
                [],
            )
        })
        .unwrap();
}

fn queued_writes(engine: &Engine) -> i64 {
    engine
        .storage
        .state
        .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
        .unwrap()
}

#[tokio::test]
async fn a_dispatch_and_a_rerun_left_sending_by_a_crash_become_unknown_and_are_never_replayed() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_workflow(sample_workflow(
        10,
        "Release",
        ".github/workflows/release.yml",
        true,
    ));
    github.put_workflow_file(
        repo(),
        ".github/workflows/release.yml",
        "main",
        "on:\n  workflow_dispatch:\n",
    );
    github.put_run(sample_run(
        301,
        10,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:05:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;
    engine.request_dispatch_schema(repo(), 10, "main".into());
    engine.advance_and_serve(Attention::Focused).await;

    let (dispatch_id, _) = engine
        .dispatch_workflow(DispatchRequest {
            repo: repo(),
            workflow_id: 10,
            git_ref: "main".into(),
            inputs: BTreeMap::new(),
        })
        .unwrap();
    let (rerun_id, _) = engine
        .rerun_workflow_run(repo(), 301, 1, super::model::RerunMode::All)
        .unwrap();
    // Queue and status were written together.
    assert_eq!(queued_writes(&engine), 2);
    assert_eq!(engine.snapshot().unwrap().actions_commands.len(), 2);

    // The app stops while both are `sending`: GitHub may or may not have them.
    crash_while_sending(&engine);
    drop(engine);
    let reopened = setup_engine(github.clone(), clock.clone(), dir.path()).await;

    let commands = reopened.snapshot().unwrap().actions_commands;
    for id in [dispatch_id, rerun_id] {
        let command = commands.iter().find(|c| c.action_id == id).unwrap();
        assert!(
            matches!(command.state, ActionsCommandState::Unknown { .. }),
            "command {id} must show an unknown outcome, got {:?}",
            command.state
        );
    }
    assert_eq!(
        queued_writes(&reopened),
        0,
        "an unknown command leaves the queue"
    );

    for _ in 0..3 {
        clock.advance(60_000);
        reopened.advance_and_serve(Attention::Focused).await;
    }
    assert!(
        github.actions_dispatches().is_empty(),
        "never dispatched again"
    );
    assert!(github.actions_reruns().is_empty(), "never re-run again");
}

#[tokio::test]
async fn an_actions_command_left_unknown_mid_run_settles_unknown_and_reports_the_change() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(sample_run(
        302,
        10,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:05:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;
    let (rerun_id, _) = engine
        .rerun_workflow_run(repo(), 302, 1, super::model::RerunMode::FailedJobs)
        .unwrap();
    // A database error cut the send short: the entry is `sending` in this run.
    crash_while_sending(&engine);

    let report = engine.advance_and_serve(Attention::Focused).await;
    assert!(
        report
            .changed
            .actions_commands
            .contains(&rerun_id.to_string()),
        "the UI hears that the command's outcome is unknown"
    );
    let command = engine
        .snapshot()
        .unwrap()
        .actions_commands
        .into_iter()
        .find(|c| c.action_id == rerun_id)
        .unwrap();
    assert!(matches!(command.state, ActionsCommandState::Unknown { .. }));
    assert_eq!(queued_writes(&engine), 0);
    assert!(github.actions_reruns().is_empty());
}

#[tokio::test]
async fn two_run_details_asked_together_both_finish_and_report_even_with_no_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    for id in [601, 602] {
        github.put_run(sample_run(
            id,
            1,
            1,
            RunStatus::Completed,
            Some(RunConclusion::Failure),
            "2026-12-12T10:00:00Z",
            "2026-12-12T10:05:00Z",
        ));
    }
    github.put_job(sample_job(
        701,
        601,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        Vec::new(),
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;

    // The UI opens run 601, then (say, the M7 bridge) asks for run 602 before an advance.
    engine.request_run_detail(repo(), 601, 1);
    engine.request_run_detail(repo(), 602, 1);
    let report = engine.advance_and_serve(Attention::Focused).await;
    for id in [601, 602] {
        assert!(
            report
                .changed
                .actions_runs
                .contains(&WorkflowRun::store_key(&repo(), id)),
            "run {id} reports its detail read, jobs or not"
        );
        let detail = engine.run_detail(&repo(), id, 1, None).unwrap();
        assert_eq!(
            detail.jobs_read,
            super::model::ReadPhase::Complete,
            "run {id} leaves Loading"
        );
    }

    // A schema that cannot be read fails, and says so.
    engine.request_dispatch_schema(repo(), 999, "main".into());
    let report = engine.advance_and_serve(Attention::Focused).await;
    assert!(
        report
            .changed
            .actions_workflows
            .contains(&"kuxyy/pard:999".to_string())
    );
    assert!(matches!(
        engine.dispatch_schema(&repo(), 999, "main").0,
        super::model::ReadPhase::Failed { .. }
    ));
}

#[tokio::test]
async fn an_exhausted_rest_limit_holds_detail_reads_until_its_reset() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(sample_run(
        611,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:05:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;

    let reset_at = Timestamp(clock.now().0 + 60_000);
    github.set_rate_limit(crate::github::RateReading {
        resource: crate::github::RateResource::Rest,
        limit: 5_000,
        remaining: 0,
        used: 5_000,
        reset_at,
    });
    engine.request_run_detail(repo(), 611, 1);
    let before = github.calls_len();
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        github.count_calls_since(before, |c| c == "list_run_jobs"),
        0,
        "no detail read while the limit is spent"
    );
    assert_eq!(
        engine.run_detail(&repo(), 611, 1, None).unwrap().jobs_read,
        super::model::ReadPhase::Loading,
        "the demand waits"
    );

    clock.advance(61_000);
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        engine.run_detail(&repo(), 611, 1, None).unwrap().jobs_read,
        super::model::ReadPhase::Complete
    );
}

#[test]
fn dispatch_yaml_reads_quoted_on_hash_values_quoted_commas_and_block_descriptions() {
    let yaml = r#"
name: Deploy
'on':
  workflow_dispatch:
    inputs:
      target:
        description: |
          Where to deploy: pick one.
          required: this line is text, not a key
        type: choice
        options: ["eu, west", 'us', plain] # trailing comment
        default: "eu, west"
      tag:
        description: Tag for PR #123
        default: v1#rc
      note:
        description: >-
          Folded: text
          goes here
        required: false
"#;
    let schema = parse_workflow_dispatch_yaml(repo(), 10, "main".into(), yaml);
    assert!(schema.dispatchable, "'on': is the on key");
    assert_eq!(schema.inputs.len(), 3);
    let target = &schema.inputs[0];
    assert_eq!(
        target.description.as_deref(),
        Some("Where to deploy: pick one.\nrequired: this line is text, not a key")
    );
    assert!(!target.required, "a colon inside the description is no key");
    assert_eq!(
        target.input_type,
        super::model::WorkflowInputType::Choice {
            options: vec!["eu, west".into(), "us".into(), "plain".into()]
        }
    );
    assert_eq!(target.default.as_deref(), Some("eu, west"));
    let tag = &schema.inputs[1];
    assert_eq!(
        tag.description.as_deref(),
        Some("Tag for PR"),
        "` #` starts a comment"
    );
    assert_eq!(
        tag.default.as_deref(),
        Some("v1#rc"),
        "`#` inside a word is text"
    );
    assert_eq!(
        schema.inputs[2].description.as_deref(),
        Some("Folded: text goes here")
    );

    let flow = parse_workflow_dispatch_yaml(
        repo(),
        11,
        "main".into(),
        "on: [push, \"workflow_dispatch\"]\n",
    );
    assert!(flow.dispatchable);
}

#[tokio::test]
async fn completing_attempt_2_retires_the_stuck_alert_of_attempt_1() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    let mut run = sample_run(
        801,
        1,
        1,
        RunStatus::InProgress,
        None,
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:00:00Z",
    );
    github.put_run(run.clone());
    engine.advance_and_serve(Attention::Focused).await;
    clock.advance(STUCK_RUN_THRESHOLD_MS + 1_000);
    engine.advance_and_serve(Attention::Focused).await;
    // Jobs are read before a run is called stuck; the next read may call it.
    clock.advance(15_000);
    engine.advance_and_serve(Attention::Focused).await;
    let stuck_key = super::model::RunTransition::key_for(&repo(), 801, 1, RunTransitionKind::Stuck);
    assert!(
        engine
            .snapshot()
            .unwrap()
            .actions_transitions
            .iter()
            .any(|t| t.key == stuck_key && t.active),
        "attempt 1 is stuck"
    );

    // Attempt 2 starts and completes before pard sees it running.
    run.attempt = 2;
    run.status = RunStatus::Completed;
    run.conclusion = Some(RunConclusion::Success);
    run.updated_at = "2026-12-12T11:00:00Z".into();
    run.completed_at = Some("2026-12-12T11:00:00Z".into());
    github.put_run(run);
    clock.advance(15_000);
    let report = engine.advance_and_serve(Attention::Focused).await;
    assert!(
        report.changed.actions_transitions.contains(&stuck_key),
        "the attempt-1 key is reported cleared, got {:?}",
        report.changed.actions_transitions
    );
    assert!(
        !engine
            .snapshot()
            .unwrap()
            .actions_transitions
            .iter()
            .any(|t| t.key == stuck_key && t.active)
    );
}

#[tokio::test]
async fn an_unchanged_active_run_seen_again_is_not_reported_changed() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.put_run(sample_run(
        811,
        1,
        1,
        RunStatus::InProgress,
        None,
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    let first = engine.advance_and_serve(Attention::Focused).await;
    assert!(
        first
            .changed
            .actions_runs
            .contains(&WorkflowRun::store_key(&repo(), 811))
    );

    clock.advance(15_000);
    let again = engine.advance_and_serve(Attention::Focused).await;
    assert!(
        !again
            .changed
            .actions_runs
            .contains(&WorkflowRun::store_key(&repo(), 811)),
        "nothing the UI shows changed"
    );
}

#[tokio::test]
async fn an_active_run_on_page_two_is_never_hidden_behind_a_page_one_304() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    github.set_actions_runs_page_size(2);
    for id in 1..=3 {
        github.put_run(sample_run(
            1_000 + id,
            1,
            1,
            RunStatus::InProgress,
            None,
            "2026-12-12T10:00:00Z",
            "2026-12-12T10:00:00Z",
        ));
    }
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;
    let cursor = crate::replica::load_cursor(
        &engine.storage.cache,
        super::sync::READER_RUNS_IN_PROGRESS,
        repo().full_name(),
    )
    .unwrap();
    assert_eq!(
        cursor.etag, None,
        "a two-page active list keeps no ETag, so page 2 is always read"
    );
}

#[tokio::test]
async fn an_old_failed_run_read_for_the_first_time_keeps_its_completed_at_in_the_inbox() {
    // A fresh cache reads a dependabot run that failed 14 days ago. Stamping it with the clock
    // brought weeks of old failures to the top of the Inbox as "just now".
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.add_repo(repo());
    let now = Timestamp::from_iso("2026-12-13T12:00:00Z").unwrap();
    let completed_at = "2026-11-29T12:00:00Z";
    let mut run = sample_run(
        950,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        "2026-11-29T11:50:00Z",
        // GitHub moves `updated_at` after completion (logs expire, artifacts are deleted).
        "2026-12-01T08:00:00Z",
    );
    run.head_branch = "dependabot/cargo/serde-1.0.230".into();
    run.completed_at = Some(completed_at.into());
    github.put_run(run.clone());
    // An old failed run without `completed_at` falls back to its `updated_at`.
    let mut no_completed = sample_run(
        951,
        1,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        "2026-11-20T09:00:00Z",
        "2026-11-20T09:10:00Z",
    );
    no_completed.completed_at = None;
    github.put_run(no_completed);
    let clock = Arc::new(FakeClock::at(now));
    let engine = setup_engine(github.clone(), clock.clone(), dir.path()).await;
    engine.advance_and_serve(Attention::Focused).await;

    let failed_at = |run_id: u64| {
        engine
            .snapshot()
            .unwrap()
            .actions_transitions
            .into_iter()
            .find(|t| t.run_id == run_id && t.kind == RunTransitionKind::Failed)
            .map(|t| t.occurred_at)
    };
    assert_eq!(
        failed_at(950),
        Some(Timestamp::from_iso(completed_at).unwrap().0),
        "occurred_at is the run's completed_at, not the clock"
    );
    assert_eq!(
        failed_at(951),
        Some(Timestamp::from_iso("2026-11-20T09:10:00Z").unwrap().0),
        "without completed_at, occurred_at is the run's updated_at"
    );

    let alert = |run_id: &str| {
        engine
            .snapshot()
            .unwrap()
            .inbox
            .into_iter()
            .find(|i| {
                i.reason == crate::inbox::InboxReason::RunFailed
                    && matches!(&i.target, Some(crate::inbox::InboxTarget::RunAttempt { run_id: id, .. }) if id == run_id)
            })
            .map(|i| i.event_time)
    };
    assert_eq!(alert("950").as_deref(), Some(completed_at));
    assert_eq!(alert("951").as_deref(), Some("2026-11-20T09:10:00Z"));
    assert_ne!(alert("950"), Some(now.to_iso()));
}

/// An engine that has read everything once in the background, so the next `advance` has no
/// scheduled read due soon: only a demand can move `next_wake` earlier.
async fn quiet_engine_with_a_run(
    github: &Arc<FakeGithub>,
    clock: &Arc<FakeClock>,
    dir: &std::path::Path,
) -> Engine {
    github.add_repo(repo());
    github.put_workflow(sample_workflow(
        10,
        "Release",
        ".github/workflows/release.yml",
        true,
    ));
    github.put_workflow_file(
        repo(),
        ".github/workflows/release.yml",
        "main",
        "on:\n  workflow_dispatch:\n",
    );
    github.put_run(sample_run(
        611,
        10,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
        "2026-12-12T10:00:00Z",
        "2026-12-12T10:05:00Z",
    ));
    let engine = setup_engine(github.clone(), clock.clone(), dir).await;
    engine.advance_and_serve(Attention::Background).await;
    engine
}

#[tokio::test]
async fn every_on_demand_actions_read_waits_while_rest_is_held_and_goes_when_it_frees() {
    use crate::github::RateResource::Rest;
    for held in [Held::Hour(Rest), Held::Minute(Rest)] {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("kuxyy"));
        let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
        let engine = quiet_engine_with_a_run(&github, &clock, dir.path()).await;
        let frees = held.put_on(&github, &engine, clock.now()).await;

        engine.request_run_detail(repo(), 611, 1);
        engine.request_log_tail(repo(), 611, 1, 9, 1_000);
        engine.request_dispatch_schema(repo(), 10, "main".into());
        let before = github.calls_len();
        let waiting = engine.advance_and_serve(Attention::Background).await;
        assert!(
            matches!(
                engine
                    .run_detail(&repo(), 611, 1, Some(9))
                    .unwrap()
                    .log_tail,
                Some(LogTailState::Loading)
            ),
            "{held:?}: the log tail waits"
        );

        assert_eq!(
            github.count_calls_since(before, |c| matches!(
                c,
                "list_run_jobs" | "get_job_log_redirect" | "get_workflow_file"
            )),
            0,
            "{held:?}: nothing goes to the network while REST is held"
        );
        assert_eq!(
            engine.run_detail(&repo(), 611, 1, None).unwrap().jobs_read,
            super::model::ReadPhase::Loading,
            "{held:?}: the demand waits"
        );
        assert_eq!(
            engine.dispatch_schema(&repo(), 10, "main").0,
            super::model::ReadPhase::Loading,
            "{held:?}"
        );
        assert!(
            waiting.next_wake <= frees,
            "{held:?}: the demand wakes advance as soon as REST is free, not at the next scheduled read ({:?} after {:?})",
            waiting.next_wake,
            frees
        );

        clock.advance(frees.0 - clock.now().0 + 1);
        engine.advance_and_serve(Attention::Background).await;
        assert_eq!(
            engine.run_detail(&repo(), 611, 1, None).unwrap().jobs_read,
            super::model::ReadPhase::Complete,
            "{held:?}: answered once free"
        );
        assert_eq!(
            engine.dispatch_schema(&repo(), 10, "main").0,
            super::model::ReadPhase::Complete,
            "{held:?}"
        );
        assert!(
            !matches!(
                engine
                    .run_detail(&repo(), 611, 1, Some(9))
                    .unwrap()
                    .log_tail,
                Some(LogTailState::Loading)
            ),
            "{held:?}: the log tail went too"
        );
    }
}

#[tokio::test]
async fn a_held_graphql_limit_does_not_hold_the_rest_reads_of_actions() {
    use crate::github::RateResource::Graphql;
    for held in [Held::Hour(Graphql), Held::Minute(Graphql)] {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("kuxyy"));
        let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
        let engine = quiet_engine_with_a_run(&github, &clock, dir.path()).await;
        held.put_on(&github, &engine, clock.now()).await;

        engine.request_run_detail(repo(), 611, 1);
        engine.advance_and_serve(Attention::Background).await;
        assert_eq!(
            engine.run_detail(&repo(), 611, 1, None).unwrap().jobs_read,
            super::model::ReadPhase::Complete,
            "{held:?}"
        );
    }
}

#[tokio::test]
async fn a_rate_limited_jobs_read_waits_as_loading_instead_of_failing() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = quiet_engine_with_a_run(&github, &clock, dir.path()).await;
    let start = clock.now();
    engine.request_run_detail(repo(), 611, 1);
    engine.request_run_detail(repo(), 612, 1);
    engine.request_log_tail(repo(), 611, 1, 9, 1_000);
    engine.request_dispatch_schema(repo(), 10, "main".into());
    github.fail_next_actions_read(rate_limited(30));

    let limited = engine.advance_and_serve(Attention::Background).await;
    assert_eq!(
        engine.run_detail(&repo(), 611, 1, None).unwrap().jobs_read,
        super::model::ReadPhase::Loading,
        "the answer was a rate limit: the demand stays, nothing failed"
    );
    assert_eq!(
        engine.run_detail(&repo(), 612, 1, None).unwrap().jobs_read,
        super::model::ReadPhase::Loading,
        "the next demand does not go either"
    );
    assert!(matches!(
        engine
            .run_detail(&repo(), 611, 1, Some(9))
            .unwrap()
            .log_tail,
        Some(LogTailState::Loading)
    ));
    assert_eq!(
        engine.dispatch_schema(&repo(), 10, "main").0,
        super::model::ReadPhase::Loading
    );
    assert!(limited.next_wake.0 <= start.0 + 30_000);

    clock.advance(10_000);
    let before = github.calls_len();
    engine.advance_and_serve(Attention::Background).await;
    assert_eq!(
        github.count_calls_since(before, |c| c == "list_run_jobs"),
        0,
        "nothing is read while the retry-after runs"
    );

    clock.advance(21_000);
    engine.advance_and_serve(Attention::Background).await;
    for run in [611, 612] {
        assert_eq!(
            engine.run_detail(&repo(), run, 1, None).unwrap().jobs_read,
            super::model::ReadPhase::Complete,
            "run {run}"
        );
    }
    assert_eq!(
        engine.dispatch_schema(&repo(), 10, "main").0,
        super::model::ReadPhase::Complete
    );
    assert!(!matches!(
        engine
            .run_detail(&repo(), 611, 1, Some(9))
            .unwrap()
            .log_tail,
        Some(LogTailState::Loading)
    ));
}

#[tokio::test]
async fn a_rate_limited_schema_read_waits_as_loading_instead_of_failing() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = quiet_engine_with_a_run(&github, &clock, dir.path()).await;
    engine.request_dispatch_schema(repo(), 10, "main".into());
    github.fail_next_actions_read(rate_limited(30));

    engine.advance_and_serve(Attention::Background).await;
    assert_eq!(
        engine.dispatch_schema(&repo(), 10, "main").0,
        super::model::ReadPhase::Loading
    );

    clock.advance(31_000);
    engine.advance_and_serve(Attention::Background).await;
    assert_eq!(
        engine.dispatch_schema(&repo(), 10, "main").0,
        super::model::ReadPhase::Complete
    );
}

#[tokio::test]
async fn a_run_asked_again_while_its_read_waits_is_still_one_read() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_536_000_000)));
    let engine = quiet_engine_with_a_run(&github, &clock, dir.path()).await;
    engine.request_run_detail(repo(), 611, 1);
    github.fail_next_actions_read(rate_limited(30));
    engine.advance_and_serve(Attention::Background).await;

    // Asked again while it waits: still one demand, read once the limit passes.
    engine.request_run_detail(repo(), 611, 1);
    clock.advance(31_000);
    let before = github.calls_len();
    engine.advance_and_serve(Attention::Background).await;
    assert_eq!(
        github.count_calls_since(before, |c| c == "list_run_jobs"),
        1
    );
}
