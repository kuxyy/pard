//! A detail the person can open from a visible list is already in memory (architecture rule 14).
//!
//! For each kind of detail, a workspace is read as the app reads it, then every item of the
//! kind's visible list is opened as the UI opens it: from the snapshot or from `cache.db`, with
//! its body. Opening asks GitHub nothing (`FakeGithub` counts every call), and the body is there
//! on the first read. The `match` on `DetailKind` has no catch-all: a new kind of detail fails to
//! compile until it says how it is opened, and `every_kind_is_opened_from_a_list` runs them all.

#![allow(clippy::unwrap_used, reason = "integration test")]

use std::sync::Arc;

use engine::actions::{
    RunConclusion, RunStatus, Workflow, WorkflowJob, WorkflowRun, WorkflowState,
};
use engine::clock::{FakeClock, Timestamp};
use engine::github::FakeGithub;
use engine::inbox::{InboxTarget, RemoteNotification};
use engine::model::{IssueState, RemoteIssue, RepoRef};
use engine::prs::{
    CheckRollupState, MergeEligibility, MergeMethod, PrAuthor, PrState, RemotePullRequest,
    ReviewDecision,
};
use engine::releases::RemoteRelease;
use engine::{Attention, Config, Deps, Engine, Sources};
use tempfile::tempdir;

const START: Timestamp = Timestamp(1_765_540_800_000);

fn repo() -> RepoRef {
    RepoRef::new("kuxyy", "pard")
}

/// Every kind of detail a person opens from a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DetailKind {
    Issue,
    PullRequest,
    ActionsRun,
    Release,
    /// What a row of the Inbox leads to: one of the others.
    InboxTarget,
}

const ALL_KINDS: [DetailKind; 5] = [
    DetailKind::Issue,
    DetailKind::PullRequest,
    DetailKind::ActionsRun,
    DetailKind::Release,
    DetailKind::InboxTarget,
];

/// How many items of this kind the workspace has in its visible list.
async fn open_every_item(kind: DetailKind, engine: &Engine) -> usize {
    let snapshot = engine.snapshot().unwrap();
    match kind {
        DetailKind::Issue => {
            for issue in &snapshot.issues {
                assert!(
                    !issue.body.is_empty(),
                    "issue #{} opens with its body",
                    issue.number
                );
            }
            snapshot.issues.len()
        }
        DetailKind::PullRequest => {
            for pr in &snapshot.pull_requests {
                assert!(
                    !pr.body.is_empty(),
                    "PR #{}: the snapshot has the description",
                    pr.number
                );
                let detail = engine.pr_detail(&pr.node_id).await.unwrap().unwrap();
                assert!(
                    detail.fresh,
                    "PR #{}: its detail was read before it was opened",
                    pr.number
                );
                assert_eq!(detail.body, pr.body);
            }
            snapshot.pull_requests.len()
        }
        DetailKind::ActionsRun => {
            for run in &snapshot.actions_runs {
                let detail = engine
                    .run_detail(&run.repo, run.id, run.attempt, None)
                    .unwrap();
                assert!(
                    !detail.jobs.is_empty(),
                    "run {}: its jobs are in the cache",
                    run.id
                );
            }
            snapshot.actions_runs.len()
        }
        DetailKind::Release => {
            for release in &snapshot.releases {
                assert!(
                    !release.body.is_empty(),
                    "release {}: the snapshot has its notes",
                    release.tag_name
                );
            }
            snapshot.releases.len()
        }
        DetailKind::InboxTarget => {
            let mut seen = 0;
            for row in &snapshot.inbox {
                match &row.target {
                    Some(InboxTarget::Issue { number, .. }) => {
                        let issue = snapshot.issues.iter().find(|i| i.number == *number);
                        assert!(
                            issue.is_some_and(|i| !i.body.is_empty()),
                            "inbox issue #{number}"
                        );
                    }
                    Some(
                        InboxTarget::PullRequest { number, .. }
                        | InboxTarget::PullRequestChecks { number, .. },
                    ) => {
                        let pr = snapshot
                            .pull_requests
                            .iter()
                            .find(|p| p.number == *number)
                            .unwrap();
                        assert!(engine.pr_detail(&pr.node_id).await.unwrap().unwrap().fresh);
                    }
                    Some(InboxTarget::RunAttempt {
                        repo,
                        run_id,
                        attempt,
                        ..
                    }) => {
                        let detail = engine
                            .run_detail(repo, run_id.parse().unwrap(), *attempt, None)
                            .unwrap();
                        assert!(!detail.jobs.is_empty(), "inbox run {run_id}");
                    }
                    Some(InboxTarget::Release { tag_name, .. }) => {
                        assert!(
                            snapshot
                                .releases
                                .iter()
                                .any(|r| &r.tag_name == tag_name && !r.body.is_empty())
                        );
                    }
                    None => continue,
                }
                seen += 1;
            }
            seen
        }
    }
}

fn workspace(github: &FakeGithub) {
    let at = "2026-12-12T10:00:00Z";
    github.put_repo(repo());
    for n in 1..=3u64 {
        github.put_issue(RemoteIssue {
            node_id: format!("I_{n}"),
            repo: repo(),
            number: n,
            title: format!("Issue {n}"),
            body: format!("Body of issue {n}"),
            state: IssueState::Open,
            labels: Vec::new(),
            assignees: Vec::new(),
            updated_at: at.into(),
            planning: Default::default(),
        });
    }
    for n in 11..=13u64 {
        github.put_pr(RemotePullRequest {
            node_id: format!("PR_{n}"),
            repo: repo(),
            repo_id: "R_pard".into(),
            number: n,
            title: format!("PR {n}"),
            body: format!("Body of PR {n}"),
            author: PrAuthor {
                login: "ana".into(),
                avatar_url: String::new(),
                is_bot: false,
            },
            labels: Vec::new(),
            state: PrState::Open,
            is_draft: false,
            head_oid: format!("sha{n}"),
            head_ref_name: format!("feat/{n}"),
            head_ref_id: Some(format!("REF_{n}")),
            head_repo: Some(repo()),
            head_repo_id: Some("R_pard".into()),
            base_ref_name: "main".into(),
            is_head_default_branch: false,
            head_branch_deleted: false,
            default_merge_method: MergeMethod::Squash,
            review_decision: ReviewDecision::None,
            requested_reviewers: Vec::new(),
            check_rollup: CheckRollupState::Success,
            merge_eligibility: MergeEligibility::Mergeable,
            closing_issue_ids: Vec::new(),
            url: format!("https://github.com/kuxyy/pard/pull/{n}"),
            created_at: at.into(),
            updated_at: at.into(),
            merged_at: None,
            closed_at: None,
        });
    }
    github.put_workflow(Workflow {
        id: 10,
        node_id: "W_10".into(),
        repo: repo(),
        name: "CI".into(),
        path: ".github/workflows/ci.yml".into(),
        state: WorkflowState::Active,
        dispatchable: false,
        html_url: String::new(),
        updated_at: at.into(),
    });
    for id in 500..503u64 {
        github.put_run(WorkflowRun {
            id,
            node_id: format!("WR_{id}"),
            repo: repo(),
            workflow_id: 10,
            workflow_name: "CI".into(),
            name: "CI".into(),
            run_number: id,
            attempt: 1,
            status: RunStatus::Completed,
            // The last one failed: its alert is in the Inbox.
            conclusion: Some(if id == 502 {
                RunConclusion::Failure
            } else {
                RunConclusion::Success
            }),
            head_sha: "sha11".into(),
            head_branch: "main".into(),
            event: "push".into(),
            actor_login: "ana".into(),
            actor_avatar_url: String::new(),
            html_url: String::new(),
            created_at: at.into(),
            started_at: Some(at.into()),
            updated_at: at.into(),
            completed_at: Some(at.into()),
            last_transition_at: 0,
            last_active_observed_at: None,
        });
        github.put_job(WorkflowJob {
            id: id * 10,
            run_id: id,
            run_attempt: 1,
            repo: repo(),
            name: "test".into(),
            status: RunStatus::Completed,
            conclusion: Some(RunConclusion::Success),
            started_at: Some(at.into()),
            completed_at: Some(at.into()),
            html_url: String::new(),
            steps: Vec::new(),
        });
    }
    for (n, draft) in [(1u64, false), (2, true)] {
        github.put_release(RemoteRelease {
            node_id: format!("RE_{n}"),
            database_id: 300 + n,
            repo: repo(),
            tag_name: format!("v1.{n}.0"),
            target_commitish: "main".into(),
            name: format!("v1.{n}.0"),
            body: format!("Notes of release {n}"),
            draft,
            prerelease: false,
            author_login: "ana".into(),
            author_avatar_url: String::new(),
            created_at: at.into(),
            published_at: (!draft).then(|| at.into()),
            updated_at: at.into(),
            html_url: String::new(),
        });
    }
    for (id, kind, number) in [(1u64, "Issue", 1u64), (2, "PullRequest", 12)] {
        github.put_notification(RemoteNotification {
            thread_id: id.to_string(),
            repo: repo(),
            repo_id: Some("R_pard".into()),
            reason: "mention".into(),
            subject_type: kind.into(),
            subject_title: format!("Thread {id}"),
            subject_url: None,
            latest_comment_url: None,
            subject_id: None,
            subject_number: Some(number),
            unread: true,
            updated_at: at.into(),
            last_read_at: None,
        });
    }
}

#[tokio::test]
async fn every_kind_is_opened_from_a_list_with_its_body_and_no_request() {
    let dir = tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.set_clock(clock.clone());
    workspace(&github);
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
        })
        .await
        .unwrap();
    // The app's two loops, until nothing is left to warm.
    for _ in 0..12 {
        engine.advance(Attention::Focused).await;
        engine.serve_demands().await;
        clock.advance(3_000);
    }
    let before = github.calls_len();
    for kind in ALL_KINDS {
        let opened = open_every_item(kind, &engine).await;
        assert!(
            opened > 0,
            "{kind:?}: the workspace has nothing of this kind to open"
        );
    }
    assert_eq!(
        github.calls_len(),
        before,
        "opening every item of every list asked GitHub for something: {:?}",
        github.call_log_since(before)
    );
}
