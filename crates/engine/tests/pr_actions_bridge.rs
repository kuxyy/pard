//! M7 (PR checks) shares M9's job lookup and failed-job retry through `M7ActionsBridge`, offline
//! against `FakeGithub`: a check's job names its own attempt, a shared run gets one retry
//! whichever screen asks first, and a retry of an active or superseded attempt is refused.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests: a failure is a broken fixture or a real regression"
)]

use std::sync::Arc;

use engine::actions::{JobStep, RunConclusion, RunStatus, WorkflowJob, WorkflowRun};
use engine::clock::{FakeClock, Timestamp};
use engine::github::FakeGithub;
use engine::model::RepoRef;
use engine::prs::{
    ActionsJobRef, CheckContext, CheckKind, CheckRetryCapability, CheckRollupState, CheckStepInfo,
    MergeEligibility, MergeMethod, PrAuthor, PrState, RemotePullRequest, RetryCheckTarget,
    ReviewDecision, check_run_context_key,
};
use engine::{Action, ActionError, Attention, Config, Deps, Engine, Sources};
use tempfile::TempDir;

const START: Timestamp = Timestamp(1_765_540_800_000); // 2026-12-12T12:00:00Z
/// Past the focused Actions runs interval, so the next advance reads the runs again.
const NEXT_READ_MS: i64 = 30_000;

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
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.set_clock(clock.clone());
    github.put_repo(repo());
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
    engine.viewer().await.unwrap();
    engine
        .set_sources(Sources {
            repos: vec![repo()],
            projects: vec![],
        })
        .await
        .unwrap();
    engine.set_known_agents(vec!["codex-bot".into()]).await;
    (engine, github, clock, dir)
}

fn failed_job(id: u64, run_id: u64, attempt: u32) -> WorkflowJob {
    WorkflowJob {
        id,
        run_id,
        run_attempt: attempt,
        repo: repo(),
        name: format!("job-{id}"),
        status: RunStatus::Completed,
        conclusion: Some(RunConclusion::Failure),
        started_at: Some("2026-12-12T10:00:00Z".into()),
        completed_at: Some("2026-12-12T10:01:00Z".into()),
        html_url: format!("https://github.com/kuxyy/pard/actions/runs/{run_id}/job/{id}"),
        steps: vec![JobStep {
            number: 3,
            name: "clippy".into(),
            status: RunStatus::Completed,
            conclusion: Some(RunConclusion::Failure),
            started_at: None,
            completed_at: None,
        }],
    }
}

fn retry(engine: &Engine, head_oid: &str) -> Result<(), ActionError> {
    engine
        .execute(Action::RetryFailedCheck {
            pr_id: "PR_40".into(),
            head_oid: head_oid.into(),
            target: RetryCheckTarget::ActionsRun { run_id: 300 },
        })
        .map(|_| ())
}

#[tokio::test]
async fn a_check_retries_the_attempt_it_failed_on_once_through_the_shared_bridge() {
    let (engine, github, clock, _dir) = setup().await;
    let pr = make_pr(40, "codex-bot", CheckRollupState::Failure);
    github.put_pr(pr.clone());
    github.put_pr_checks(
        repo(),
        &pr.head_oid,
        vec![failed_check(&pr.head_oid, 901, 300)],
    );
    github.put_run(run(
        300,
        1,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
    ));
    github.put_job(failed_job(901, 300, 1));
    engine.advance(Attention::Focused).await;

    // M7 knows the run and the job, not the attempt: the job names it.
    let bridge = engine.m7_actions_bridge();
    assert_eq!(
        bridge.lookup_job(&repo(), 300, 901).unwrap(),
        None,
        "not read yet"
    );
    bridge.request_job_lookup(repo(), 300, 1);
    engine.advance(Attention::Focused).await;
    let job = engine
        .m7_actions_bridge()
        .lookup_job(&repo(), 300, 901)
        .unwrap()
        .expect("the job M9 read");
    assert_eq!((job.run_id, job.attempt, job.job_id), (300, 1, 901));
    assert_eq!(job.failed_step_names, ["clippy"]);

    // The Actions screen retries first; the PR's retry of the same run queues nothing more.
    engine
        .m7_actions_bridge()
        .retry_failed_jobs(repo(), 300, 1)
        .unwrap();
    retry(&engine, &pr.head_oid).unwrap();
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.actions_reruns().len(),
        1,
        "one retry for the shared run"
    );
    assert!(
        github.rerun_actions_calls().is_empty(),
        "M7 sent none of its own"
    );

    // Attempt 2 is running: no retry of it from the PR.
    github.put_run(run(300, 2, RunStatus::InProgress, None));
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    let running = retry(&engine, &pr.head_oid).unwrap_err();
    assert!(running.to_string().contains("attempt 2"), "{running}");

    // Attempt 2 failed too, but the PR's check is still attempt 1's job: refused as stale.
    github.put_run(run(
        300,
        2,
        RunStatus::Completed,
        Some(RunConclusion::Failure),
    ));
    clock.advance(NEXT_READ_MS);
    engine.advance(Attention::Focused).await;
    let stale = retry(&engine, &pr.head_oid).unwrap_err();
    assert!(stale.to_string().contains("failed on attempt 1"), "{stale}");
    assert_eq!(github.actions_reruns().len(), 1);
    assert!(github.rerun_actions_calls().is_empty());
}
