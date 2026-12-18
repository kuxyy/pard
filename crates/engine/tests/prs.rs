//! End-to-end offline tests for Milestone 7 (PRs and checks) against `FakeGithub`.

use std::sync::Arc;

use engine::clock::{FakeClock, Timestamp};
use engine::github::FakeGithub;
use engine::model::RepoRef;
use engine::prs::{
    ActionsJobRef, AuthorClass, CheckContext, CheckKind, CheckRetryCapability, CheckRollupState,
    CheckStepInfo, CollectionLoadState, FailedStep, MergeEligibility, MergeMethod, PrAuthor,
    PrDetailCollection, PrFact, PrGroup, PrState, RemotePullRequest, RequestedReviewer,
    RetryCheckTarget, ReviewDecision, ReviewEvent, check_run_context_key, classify_author,
    pr_group, status_context_key,
};
use engine::{Action, Attention, Config, Deps, Engine, Sources};
use tempfile::tempdir;

const START: Timestamp = Timestamp(1_765_540_800_000); // 2026-12-12T12:00:00Z

/// Runs what a click asked for, as the app's demand loop does: apart from `advance`.
async fn serve(engine: &Engine) -> engine::Served {
    engine.serve_demands().await
}

fn repo() -> RepoRef {
    RepoRef::new("kuxyy", "pard")
}

fn make_pr(number: u64, author: &str, updated_at: &str) -> RemotePullRequest {
    RemotePullRequest {
        node_id: format!("PR_{number}"),
        repo: repo(),
        repo_id: "R_pard".into(),
        number,
        title: format!("PR #{number}"),
        body: format!("Body of PR #{number}"),
        author: PrAuthor {
            login: author.into(),
            avatar_url: String::new(),
            is_bot: author.contains("bot"),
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
        check_rollup: CheckRollupState::Success,
        merge_eligibility: MergeEligibility::Mergeable,
        closing_issue_ids: Vec::new(),
        url: format!("https://github.com/kuxyy/pard/pull/{number}"),
        created_at: updated_at.into(),
        updated_at: updated_at.into(),
        merged_at: None,
        closed_at: None,
    }
}

#[allow(
    clippy::unwrap_used,
    reason = "test setup outside #[test]: a failure here is a broken fixture"
)]
async fn setup() -> (Engine, Arc<FakeGithub>, Arc<FakeClock>, tempfile::TempDir) {
    let dir = tempdir().unwrap();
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
    .unwrap()
    // These tests read what each Reader and each demand does alone: `warm_up.rs` has the warm-up.
    .with_warm_up(false);
    engine.viewer().await.unwrap();
    engine
        .set_sources(Sources {
            repos: vec![repo()],
        })
        .await
        .unwrap();
    engine.set_known_agents(vec!["codex-bot".into()]).await;
    (engine, github, clock, dir)
}

#[tokio::test]
async fn tied_timestamps_and_adaptive_502_page_shrink() {
    let (engine, github, clock, _dir) = setup().await;
    // Simulate a large repo that 502s at per_page=50 and succeeds at per_page=20.
    github.fail_pr_page_over(repo(), 20);
    for n in 1..=25 {
        let pr = make_pr(n, "codex-bot", "2026-12-12T10:00:00Z");
        github.put_pr(pr);
    }

    let adv = engine.advance(Attention::Focused).await;
    assert!(
        adv.failed.is_empty(),
        "502 should recover via 50->20 shrink: {:?}",
        adv.failed
    );
    let snap = engine.snapshot().unwrap();
    assert_eq!(snap.pull_requests.len(), 25, "all 25 tied PRs synced");

    // Add a new PR sharing the exact same watermark timestamp (tie) and advance past PR list interval.
    github.put_pr(make_pr(26, "codex-bot", "2026-12-12T10:00:00Z"));
    clock.advance(3 * 60_000);
    let adv2 = engine.advance(Attention::Focused).await;
    assert!(adv2.failed.is_empty());
    let snap2 = engine.snapshot().unwrap();
    assert_eq!(
        snap2.pull_requests.len(),
        26,
        "tied timestamp PR is not missed and no duplicates"
    );
}

#[tokio::test]
async fn failed_check_detected_with_unchanged_pr_timestamp_within_60s_and_fetches_failed_step() {
    let (engine, github, clock, _dir) = setup().await;
    let mut pr = make_pr(10, "codex-bot", "2026-12-12T10:00:00Z");
    pr.check_rollup = CheckRollupState::Pending;
    pr.requested_reviewers.push(RequestedReviewer {
        login: "kuxyy".into(),
        avatar_url: String::new(),
        is_team: false,
    });
    github.put_pr(pr.clone());

    engine.advance(Attention::Focused).await;
    let snap = engine.snapshot().unwrap();
    assert_eq!(
        snap.pull_requests[0].check_rollup,
        CheckRollupState::Pending
    );

    // Check fails on GitHub WITHOUT moving PR.updated_at (proven in M6).
    let mut updated_pr = pr.clone();
    updated_pr.check_rollup = CheckRollupState::Failure;
    github.put_pr(updated_pr);

    let job_ref = ActionsJobRef {
        repo: repo(),
        run_id: 777,
        job_id: 555,
        check_suite_id: Some(888),
    };
    github.put_pr_checks(
        repo(),
        &pr.head_oid,
        vec![
            CheckContext {
                repo: repo(),
                head_oid: pr.head_oid.clone(),
                context_key: check_run_context_key("555"),
                kind: CheckKind::CheckRun,
                name: "CI / test".into(),
                status: "completed".into(),
                conclusion: "failure".into(),
                details_url: Some("https://github.com/kuxyy/pard/actions/runs/777/job/555".into()),
                provider: "GitHub Actions".into(),
                check_run_id: Some(555),
                check_suite_id: Some(888),
                actions_job: Some(job_ref.clone()),
                step_info: CheckStepInfo::Pending,
                retry_capability: CheckRetryCapability::ActionsRun { run_id: 777 },
                updated_at: "2026-12-12T12:00:40Z".into(),
                started_at: None,
                completed_at: None,
            },
            CheckContext {
                repo: repo(),
                head_oid: pr.head_oid.clone(),
                context_key: status_context_key("vercel/preview", "vercel"),
                kind: CheckKind::StatusContext,
                name: "vercel/preview".into(),
                status: "failure".into(),
                conclusion: "failure".into(),
                details_url: Some("https://vercel.com/preview".into()),
                provider: "vercel".into(),
                check_run_id: None,
                check_suite_id: None,
                actions_job: None,
                step_info: CheckStepInfo::NotApplicableExternal,
                retry_capability: CheckRetryCapability::Unsupported,
                updated_at: "2026-12-12T12:00:41Z".into(),
                started_at: None,
                completed_at: None,
            },
        ],
    );
    github.put_actions_job_steps(
        555,
        vec![FailedStep {
            name: "Run cargo test".into(),
            number: 4,
            conclusion: "failure".into(),
        }],
    );

    // Advance 50s (< 60s focused check budget).
    clock.advance(50_000);
    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.changed.pull_requests.contains(&"PR_10".to_string()));

    let detail = engine.pr_detail("PR_10").await.unwrap().unwrap();
    assert_eq!(detail.summary.check_rollup, CheckRollupState::Failure);
    assert_eq!(pr_group(&detail.summary), Some(PrGroup::ChecksFailed));
    assert_eq!(detail.checks.len(), 2);

    let ci_check = detail
        .checks
        .iter()
        .find(|c| c.name == "CI / test")
        .unwrap();
    assert_eq!(ci_check.actions_job, Some(job_ref.clone()));
    assert_eq!(
        ci_check.step_info,
        CheckStepInfo::Available {
            failed_steps: vec![FailedStep {
                name: "Run cargo test".into(),
                number: 4,
                conclusion: "failure".into(),
            }],
        }
    );

    let ext_check = detail
        .checks
        .iter()
        .find(|c| c.name == "vercel/preview")
        .unwrap();
    assert_eq!(ext_check.step_info, CheckStepInfo::NotApplicableExternal);
    assert_eq!(
        ext_check.retry_capability,
        CheckRetryCapability::Unsupported
    );

    // M8 typed facts emitted with stable source IDs.
    let facts = engine.pr_facts().unwrap();
    assert!(
        facts
            .iter()
            .any(|f| matches!(f, PrFact::PrOpened { pr_id, .. } if pr_id == "PR_10"))
    );
    assert!(facts.iter().any(
        |f| matches!(f, PrFact::ReviewRequested { reviewer_login, .. } if reviewer_login == "kuxyy")
    ));
    assert!(facts.iter().any(|f| matches!(
        f,
        PrFact::CheckFailed { pr_id, actions_job, .. } if pr_id == "PR_10" && *actions_job == Some(job_ref.clone())
    )));
    // The Inbox rows name the repository by its stable id and show the PR's title.
    for fact in facts.iter().filter(|f| {
        matches!(f, PrFact::ReviewRequested { pr_id, .. } | PrFact::CheckFailed { pr_id, .. } if pr_id == "PR_10")
    }) {
        let (PrFact::ReviewRequested { repo_id, title, .. } | PrFact::CheckFailed { repo_id, title, .. }) = fact
        else {
            unreachable!()
        };
        assert_eq!(repo_id, "R_pard", "{fact:?}");
        assert_eq!(title, "PR #10", "{fact:?}");
    }
}

#[tokio::test]
async fn new_head_detaches_old_checks_and_discards_late_old_head_response() {
    let (engine, github, clock, _dir) = setup().await;
    let mut pr = make_pr(20, "codex-bot", "2026-12-12T10:00:00Z");
    pr.head_oid = "sha_old".into();
    pr.check_rollup = CheckRollupState::Failure;
    github.put_pr(pr.clone());
    github.put_pr_checks(
        repo(),
        "sha_old",
        vec![CheckContext {
            repo: repo(),
            head_oid: "sha_old".into(),
            context_key: check_run_context_key("1"),
            kind: CheckKind::CheckRun,
            name: "old-check".into(),
            status: "completed".into(),
            conclusion: "failure".into(),
            details_url: None,
            provider: "GitHub Actions".into(),
            check_run_id: Some(1),
            check_suite_id: None,
            actions_job: None,
            step_info: CheckStepInfo::MissingSteps,
            retry_capability: CheckRetryCapability::Unsupported,
            updated_at: "2026-12-12T10:00:00Z".into(),
            started_at: None,
            completed_at: None,
        }],
    );

    engine.advance(Attention::Focused).await;
    let detail_old = engine.pr_detail("PR_20").await.unwrap().unwrap();
    assert_eq!(detail_old.checks.len(), 1);
    assert_eq!(detail_old.checks[0].name, "old-check");

    // Push a new head commit.
    pr.head_oid = "sha_new".into();
    pr.check_rollup = CheckRollupState::Success;
    pr.updated_at = "2026-12-12T10:05:00Z".into();
    github.put_pr(pr);

    clock.advance(3 * 60_000);
    engine.advance(Attention::Focused).await;

    // Old head checks are detached immediately.
    let detail_new = engine.pr_detail("PR_20").await.unwrap().unwrap();
    assert_eq!(detail_new.summary.head_oid, "sha_new");
    assert!(
        detail_new.checks.is_empty(),
        "old head checks must detach immediately on new head"
    );

    // Deliver a genuinely late check-contexts page for sha_old after sha_new has landed.
    let late_job_ref = ActionsJobRef {
        repo: repo(),
        run_id: 20_001,
        job_id: 20_002,
        check_suite_id: None,
    };
    github.put_pr_checks(
        repo(),
        "sha_old",
        vec![CheckContext {
            repo: repo(),
            head_oid: "sha_old".into(),
            context_key: check_run_context_key("20002"),
            kind: CheckKind::CheckRun,
            name: "late-old-check".into(),
            status: "completed".into(),
            conclusion: "failure".into(),
            details_url: None,
            provider: "GitHub Actions".into(),
            check_run_id: Some(20_002),
            check_suite_id: None,
            actions_job: Some(late_job_ref),
            step_info: CheckStepInfo::Pending,
            retry_capability: CheckRetryCapability::ActionsRun { run_id: 20_001 },
            updated_at: "2026-12-12T10:04:00Z".into(),
            started_at: None,
            completed_at: None,
        }],
    );
    github.put_actions_job_steps(
        20_002,
        vec![FailedStep {
            name: "Should never be fetched".into(),
            number: 1,
            conclusion: "failure".into(),
        }],
    );
    github.return_stale_pr_checks_head_once("PR_20", "sha_old");

    let before_late = github.calls_len();
    engine
        .request_pr_detail("PR_20".into(), PrDetailCollection::Checks, None)
        .await
        .unwrap();
    let late_adv = serve(&engine).await;
    assert!(late_adv.failed.is_empty());
    assert_eq!(
        github.count_calls_since(before_late, |c| c == "read_pr_detail_collection"),
        1,
        "late old-head checks page must actually be delivered"
    );
    assert_eq!(
        github.count_calls_since(before_late, |c| c == "read_actions_job_steps"),
        0,
        "discarded late old-head checks must not trigger job step lookups"
    );
    assert!(
        !late_adv
            .changed
            .pull_requests
            .contains(&"PR_20".to_string()),
        "discarded late old-head checks must not emit PR_20 change"
    );

    let after_late = engine.pr_detail("PR_20").await.unwrap().unwrap();
    assert_eq!(after_late.summary.head_oid, "sha_new");
    assert!(
        after_late.checks.is_empty(),
        "late old-head checks must never attach to sha_new"
    );
    let stored_old = engine.pr_checks(&repo(), "sha_old").unwrap();
    assert!(
        !stored_old.iter().any(|c| c.name == "late-old-check"),
        "discarded late old-head checks must not be written to cache.db"
    );
}

#[tokio::test]
async fn multiple_issue_links_join_to_current_pr_summaries() {
    let (engine, github, _clock, _dir) = setup().await;
    let mut pr1 = make_pr(30, "codex-bot", "2026-12-12T10:00:00Z");
    pr1.closing_issue_ids = vec!["I_1".into(), "I_2".into()];
    pr1.check_rollup = CheckRollupState::Failure;

    let mut pr2 = make_pr(31, "kuxyy", "2026-12-12T10:01:00Z");
    pr2.closing_issue_ids = vec!["I_1".into()];
    pr2.check_rollup = CheckRollupState::Success;

    github.put_pr(pr1);
    github.put_pr(pr2);
    engine.advance(Attention::Focused).await;

    let linked = |issue: &str| -> Vec<_> {
        let issue = issue.to_string();
        let mut prs = engine.snapshot().unwrap().pull_requests;
        prs.retain(|pr| pr.closing_issue_ids.contains(&issue));
        prs
    };
    let linked_i1 = linked("I_1");
    assert_eq!(linked_i1.len(), 2);
    let linked_i2 = linked("I_2");
    assert_eq!(linked_i2.len(), 1);
    assert_eq!(linked_i2[0].node_id, "PR_30");
    assert_eq!(linked_i2[0].check_rollup, CheckRollupState::Failure);
}

#[tokio::test]
async fn shared_run_gets_one_retry_and_keeps_previous_result_until_reader_observes_change() {
    let (engine, github, _clock, _dir) = setup().await;
    let mut pr = make_pr(40, "codex-bot", "2026-12-12T10:00:00Z");
    pr.check_rollup = CheckRollupState::Failure;
    github.put_pr(pr.clone());
    engine.advance(Attention::Focused).await;

    // Queue retry twice for two failed jobs sharing run_id 900.
    let target = RetryCheckTarget::ActionsRun { run_id: 900 };
    engine
        .execute(Action::RetryFailedCheck {
            pr_id: "PR_40".into(),
            head_oid: pr.head_oid.clone(),
            target: target.clone(),
        })
        .unwrap();
    engine
        .execute(Action::RetryFailedCheck {
            pr_id: "PR_40".into(),
            head_oid: pr.head_oid.clone(),
            target,
        })
        .unwrap();

    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.actions_reruns(),
        vec![engine::github::RerunWorkflowCall {
            repo: repo(),
            run_id: 900,
            failed_only: true,
        }],
        "shared run must get exactly one retry of its failed jobs"
    );
    // Previous check rollup remains Failure until a Reader observes a change.
    let snap = engine.snapshot().unwrap();
    assert_eq!(
        snap.pull_requests[0].check_rollup,
        CheckRollupState::Failure
    );
}

#[tokio::test]
async fn lost_pr_comment_response_reconciles_without_duplicate() {
    let (engine, github, clock, _dir) = setup().await;
    github.put_pr(make_pr(50, "codex-bot", "2026-12-12T10:00:00Z"));
    engine.advance(Attention::Focused).await;

    // Next write succeeds on GitHub but loses its answer.
    github.lose_next_answers(1);
    engine
        .execute(Action::PostPrComment {
            pr_id: "PR_50".into(),
            local_id: "pending:pr-comment-1".into(),
            body: "Looks good, please fix lint".into(),
        })
        .unwrap();

    engine.advance(Attention::Focused).await;
    assert_eq!(github.pr_comments("PR_50").len(), 1);

    // Advance 6s so reconciliation lookup runs.
    clock.advance(6_000);
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.pr_comments("PR_50").len(),
        1,
        "reconciliation must confirm existing comment without posting a duplicate"
    );
    let detail = engine.pr_detail("PR_50").await.unwrap().unwrap();
    assert_eq!(detail.comments.len(), 1);
    assert!(detail.comments[0].write.is_none());
}

#[tokio::test]
async fn review_validation_refused_merge_confirmed_merge_and_separate_branch_delete() {
    let (engine, github, _clock, _dir) = setup().await;
    let viewer_pr = make_pr(60, "kuxyy", "2026-12-12T10:00:00Z");
    let agent_pr = make_pr(61, "codex-bot", "2026-12-12T10:00:00Z");
    github.put_pr(viewer_pr.clone());
    github.put_pr(agent_pr.clone());
    engine.advance(Attention::Focused).await;

    // Self-approval rejected locally; queues nothing.
    assert!(
        engine
            .execute(Action::SubmitPrReview {
                pr_id: "PR_60".into(),
                local_id: "pending:rev-self".into(),
                head_oid: viewer_pr.head_oid.clone(),
                event: ReviewEvent::Approve,
                body: String::new(),
            })
            .is_err()
    );

    // Request changes requires text.
    assert!(
        engine
            .execute(Action::SubmitPrReview {
                pr_id: "PR_61".into(),
                local_id: "pending:rev-empty".into(),
                head_oid: agent_pr.head_oid.clone(),
                event: ReviewEvent::RequestChanges,
                body: "   ".into(),
            })
            .is_err()
    );

    // Approve agent PR succeeds.
    engine
        .execute(Action::SubmitPrReview {
            pr_id: "PR_61".into(),
            local_id: "pending:rev-1".into(),
            head_oid: agent_pr.head_oid.clone(),
            event: ReviewEvent::Approve,
            body: "Ship it!".into(),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    let detail = engine.pr_detail("PR_61").await.unwrap().unwrap();
    assert_eq!(detail.summary.review_decision, ReviewDecision::Approved);
    assert_eq!(detail.reviews.len(), 1);
    assert_eq!(detail.reviews[0].commit_oid, agent_pr.head_oid);

    // Merge with stale head OID is refused; PR stays Open.
    engine
        .execute(Action::MergePr {
            pr_id: "PR_61".into(),
            expected_head_oid: "wrong_sha".into(),
            method: None,
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    let after_refusal = engine.pr_detail("PR_61").await.unwrap().unwrap();
    assert_eq!(after_refusal.summary.state, PrState::Open);
    assert!(matches!(
        after_refusal.summary.write,
        Some(engine::model::ItemWrite::Rejected { .. })
    ));

    // Merge with matching head OID succeeds; PR transitions to Merged only after confirmation.
    engine
        .execute(Action::MergePr {
            pr_id: "PR_61".into(),
            expected_head_oid: agent_pr.head_oid.clone(),
            method: None,
        })
        .unwrap();
    // Before advance, PR is still Open (only confirmed merge removes it as merged).
    let pending_merge = engine.pr_detail("PR_61").await.unwrap().unwrap();
    assert_eq!(pending_merge.summary.state, PrState::Open);

    engine.advance(Attention::Focused).await;
    let merged = engine.pr_detail("PR_61").await.unwrap().unwrap();
    assert_eq!(merged.summary.state, PrState::Merged);
    assert_eq!(pr_group(&merged.summary), None);

    // Separate branch deletion: failure leaves merge intact; success marks branch deleted.
    github.set_pr_branch_delete_refusal("REF_61", "branch protected");
    engine
        .execute(Action::DeletePrBranch {
            pr_id: "PR_61".into(),
            head_repo: repo(),
            head_ref_id: "REF_61".into(),
            head_ref_name: "feat/pr-61".into(),
            expected_head_oid: agent_pr.head_oid.clone(),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    let after_failed_del = engine.pr_detail("PR_61").await.unwrap().unwrap();
    assert_eq!(after_failed_del.summary.state, PrState::Merged);
    assert!(!after_failed_del.summary.head_branch_deleted);

    // Refusal for changed ref (head OID mismatch): rejected locally with no remote mutation.
    let before_refusals = github.calls_len();
    assert!(
        engine
            .execute(Action::DeletePrBranch {
                pr_id: "PR_61".into(),
                head_repo: repo(),
                head_ref_id: "REF_61".into(),
                head_ref_name: "feat/pr-61".into(),
                expected_head_oid: "changed_sha_after_merge".into(),
            })
            .is_err(),
        "changed ref must be rejected before queueing"
    );

    // Refusal for default branch: rejected locally with no remote mutation.
    let mut default_branch_pr = make_pr(62, "codex-bot", "2026-12-12T10:02:00Z");
    default_branch_pr.state = PrState::Merged;
    default_branch_pr.merged_at = Some("2026-12-12T10:02:00Z".into());
    default_branch_pr.head_ref_name = "main".into();
    default_branch_pr.head_ref_id = Some("REF_MAIN".into());
    default_branch_pr.is_head_default_branch = true;
    github.put_pr(default_branch_pr.clone());
    let _ = engine.advance(Attention::Focused).await;
    // Ensure PR_62 is synced even if PR list reader wasn't due yet.
    let pr62_in_cache = engine.pr_detail("PR_62").await.unwrap();
    if pr62_in_cache.is_none() {
        _clock.advance(3 * 60_000);
        engine.advance(Attention::Focused).await;
    }
    assert!(
        engine
            .execute(Action::DeletePrBranch {
                pr_id: "PR_62".into(),
                head_repo: repo(),
                head_ref_id: "REF_MAIN".into(),
                head_ref_name: "main".into(),
                expected_head_oid: default_branch_pr.head_oid.clone(),
            })
            .is_err(),
        "default branch deletion must be rejected before queueing"
    );
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.count_calls_since(before_refusals, |c| c == "delete_pr_branch"),
        0,
        "rejected default-branch and changed-ref deletions must not mutate GitHub"
    );

    // Successful branch deletion marks head_branch_deleted=true while keeping PR merged.
    github.clear_pr_branch_delete_refusal("REF_61");
    let before_success = github.calls_len();
    engine
        .execute(Action::DeletePrBranch {
            pr_id: "PR_61".into(),
            head_repo: repo(),
            head_ref_id: "REF_61".into(),
            head_ref_name: "feat/pr-61".into(),
            expected_head_oid: agent_pr.head_oid.clone(),
        })
        .unwrap();
    let del_adv = engine.advance(Attention::Focused).await;
    assert!(del_adv.failed.is_empty());
    assert_eq!(
        github.count_calls_since(before_success, |c| c == "delete_pr_branch"),
        1
    );
    let after_success = engine.pr_detail("PR_61").await.unwrap().unwrap();
    assert_eq!(after_success.summary.state, PrState::Merged);
    assert!(after_success.summary.head_branch_deleted);
    assert!(after_success.summary.write.is_none());
}

#[tokio::test]
async fn detail_collection_paging_and_cache_rebuild_preserves_local_drafts() {
    let (engine, github, clock, dir) = setup().await;
    github.put_pr(make_pr(70, "codex-bot", "2026-12-12T10:00:00Z"));
    github.set_pr_detail_page_size(1);
    github.put_pr_files(
        "PR_70",
        vec![
            engine::prs::PrFile {
                pr_id: "PR_70".into(),
                path: "src/a.rs".into(),
                additions: 10,
                deletions: 2,
                status: "modified".into(),
            },
            engine::prs::PrFile {
                pr_id: "PR_70".into(),
                path: "src/b.rs".into(),
                additions: 5,
                deletions: 0,
                status: "added".into(),
            },
        ],
    );
    engine.advance(Attention::Focused).await;

    // Request page 1 of files.
    engine
        .request_pr_detail("PR_70".into(), PrDetailCollection::Files, None)
        .await
        .unwrap();
    serve(&engine).await;
    let d1 = engine.pr_detail("PR_70").await.unwrap().unwrap();
    assert_eq!(d1.files.len(), 1);
    let next_cursor = match d1.load_states.get(&PrDetailCollection::Files) {
        Some(CollectionLoadState::Partial { next_cursor }) => next_cursor.clone(),
        other => panic!("expected Partial, got {other:?}"),
    };
    assert!(next_cursor.is_some());

    // Request page 2 of files.
    engine
        .request_pr_detail("PR_70".into(), PrDetailCollection::Files, next_cursor)
        .await
        .unwrap();
    serve(&engine).await;
    let d2 = engine.pr_detail("PR_70").await.unwrap().unwrap();
    assert_eq!(d2.files.len(), 2);
    assert_eq!(
        d2.load_states.get(&PrDetailCollection::Files),
        Some(&CollectionLoadState::Complete)
    );

    // Save local PR drafts, delete cache.db, reopen Engine, verify drafts survive and PRs rebuild.
    engine
        .set_pr_review_draft("PR_70", "Needs a test".into())
        .unwrap();
    drop(engine);

    std::fs::remove_file(dir.path().join("cache.db")).unwrap();
    let reopened = Engine::open(
        Config {
            data_dir: dir.path().to_path_buf(),
        },
        Deps {
            github: github.clone(),
            clock,
        },
    )
    .unwrap();
    assert_eq!(reopened.pr_review_draft("PR_70").unwrap(), "Needs a test");
    reopened.advance(Attention::Focused).await;
    assert_eq!(reopened.snapshot().unwrap().pull_requests.len(), 1);
    assert_eq!(
        classify_author("kuxyy", Some("kuxyy"), &["codex-bot".into()]),
        AuthorClass::Viewer
    );
}

#[tokio::test]
async fn simulated_day_10_repos_with_prs_and_checks_stays_under_30_percent() {
    use engine::clock::Clock;
    use engine::github::Usage;
    use std::collections::VecDeque;

    let dir = tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.set_clock(clock.clone());

    let repos: Vec<RepoRef> = (0..10)
        .map(|i| RepoRef::new("kuxyy", &format!("repo-{i}")))
        .collect();
    for (i, r) in repos.iter().enumerate() {
        github.put_repo(r.clone());
        let mut pr = make_pr((i as u64) + 1, "codex-bot", "2026-12-12T10:00:00Z");
        pr.node_id = format!("PR_repo{i}_1");
        pr.repo = r.clone();
        pr.head_repo = Some(r.clone());
        github.put_pr(pr);
    }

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
    engine.set_sources(Sources { repos }).await.unwrap();
    engine.set_known_agents(vec!["codex-bot".into()]).await;

    let day_end = START.0 + 24 * 60 * 60_000;
    let mut window: VecDeque<(i64, Usage)> = VecDeque::new();
    let mut peak = Usage::NONE;

    while clock.now().0 < day_end {
        let now = clock.now();
        let attention = if now.0 - START.0 < 8 * 60 * 60_000 {
            Attention::Focused
        } else {
            Attention::Background
        };
        let adv = engine.advance(attention).await;
        assert!(
            adv.failed.is_empty(),
            "unexpected failure: {:?}",
            adv.failed
        );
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

    assert!(
        peak.rest_requests <= 1_500 && peak.graphql_points <= 1_500,
        "peak hour {peak:?} exceeded 30% (1,500) target"
    );
    println!("M7 10-repo simulated day peak hour: {peak:?} (target <= 1500 each)");
}

#[allow(clippy::unwrap_used, reason = "test helper")]
fn group_and_write(engine: &Engine, pr_id: &str) -> (Option<PrGroup>, bool) {
    let snap = engine.snapshot().unwrap();
    let pr = snap
        .pull_requests
        .iter()
        .find(|p| p.node_id == pr_id)
        .unwrap();
    (pr_group(pr), pr.write.is_some())
}

/// Sends the queued writes with the clock still, so no read is due: every call made is the
/// write itself.
async fn send_only(engine: &Engine, github: &FakeGithub, write: &'static str) {
    let before = github.calls_len();
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.count_calls_since(before, |c| c == write),
        1,
        "{write} is sent once"
    );
    assert_eq!(
        github.count_calls_since(before, |c| c != write),
        0,
        "a confirmed {write} is never followed by a read: {:?}",
        github.calls().get(before..)
    );
}

#[tokio::test]
async fn draft_and_ready_regroup_at_once_and_settle_without_reading_the_pr_again() {
    let (engine, github, _clock, _dir) = setup().await;
    let mut pr = make_pr(70, "codex-bot", "2026-12-12T10:00:00Z");
    pr.review_decision = ReviewDecision::Approved;
    github.put_pr(pr);
    engine.advance(Attention::Focused).await;
    let before = github.calls_len();
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.calls_len(),
        before,
        "nothing is due with the clock still"
    );
    assert_eq!(
        group_and_write(&engine, "PR_70"),
        (Some(PrGroup::ReadyToMerge), false)
    );

    // To draft: the row moves to Draft before GitHub answers, and stays there once it does.
    engine
        .execute(Action::SetPrDraft {
            pr_id: "PR_70".into(),
            is_draft: true,
        })
        .unwrap();
    assert_eq!(
        group_and_write(&engine, "PR_70"),
        (Some(PrGroup::Draft), true)
    );
    send_only(&engine, &github, "set_pr_draft").await;
    assert_eq!(
        group_and_write(&engine, "PR_70"),
        (Some(PrGroup::Draft), false)
    );
    assert!(github.pr("PR_70").unwrap().is_draft);

    // Back to ready: it returns to the group it left.
    engine
        .execute(Action::SetPrDraft {
            pr_id: "PR_70".into(),
            is_draft: false,
        })
        .unwrap();
    assert_eq!(
        group_and_write(&engine, "PR_70"),
        (Some(PrGroup::ReadyToMerge), true)
    );
    send_only(&engine, &github, "set_pr_draft").await;
    assert_eq!(
        group_and_write(&engine, "PR_70"),
        (Some(PrGroup::ReadyToMerge), false)
    );
    assert!(!github.pr("PR_70").unwrap().is_draft);

    // A refused change puts the row back where it was and says so.
    github.fail_next_writes(vec![engine::github::GithubError::NotFound("PR_70".into())]);
    engine
        .execute(Action::SetPrDraft {
            pr_id: "PR_70".into(),
            is_draft: true,
        })
        .unwrap();
    assert_eq!(group_and_write(&engine, "PR_70").0, Some(PrGroup::Draft));
    engine.advance(Attention::Focused).await;
    let snap = engine.snapshot().unwrap();
    let refused = snap
        .pull_requests
        .iter()
        .find(|p| p.node_id == "PR_70")
        .unwrap();
    assert_eq!(pr_group(refused), Some(PrGroup::ReadyToMerge));
    assert!(matches!(
        refused.write,
        Some(engine::model::ItemWrite::Rejected { .. })
    ));
    assert!(!github.pr("PR_70").unwrap().is_draft);
}

#[tokio::test]
async fn confirmed_pr_comment_review_and_merge_are_never_read_again() {
    let (engine, github, _clock, _dir) = setup().await;
    let pr = make_pr(71, "codex-bot", "2026-12-12T10:00:00Z");
    github.put_pr(pr.clone());
    engine.advance(Attention::Focused).await;
    engine.advance(Attention::Focused).await;

    engine
        .execute(Action::PostPrComment {
            pr_id: "PR_71".into(),
            local_id: "pending:pr-comment-71".into(),
            body: "One question".into(),
        })
        .unwrap();
    send_only(&engine, &github, "add_pr_comment").await;

    engine
        .execute(Action::SubmitPrReview {
            pr_id: "PR_71".into(),
            local_id: "pending:rev-71".into(),
            head_oid: pr.head_oid.clone(),
            event: ReviewEvent::Approve,
            body: String::new(),
        })
        .unwrap();
    send_only(&engine, &github, "submit_pr_review").await;

    engine
        .execute(Action::MergePr {
            pr_id: "PR_71".into(),
            expected_head_oid: pr.head_oid.clone(),
            method: None,
        })
        .unwrap();
    send_only(&engine, &github, "merge_pr").await;

    let merged = engine.pr_detail("PR_71").await.unwrap().unwrap();
    assert_eq!(merged.summary.state, PrState::Merged);
    assert_eq!(merged.summary.review_decision, ReviewDecision::Approved);
    assert_eq!(merged.comments.len(), 1);
    assert!(merged.comments[0].write.is_none());
}

/// A failed Actions check on `pr`'s head whose job is `job_id` (run 777).
fn failed_actions_check(pr: &RemotePullRequest, job_id: u64) -> CheckContext {
    CheckContext {
        repo: repo(),
        head_oid: pr.head_oid.clone(),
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
            run_id: 777,
            job_id,
            check_suite_id: Some(888),
        }),
        step_info: CheckStepInfo::Pending,
        retry_capability: CheckRetryCapability::ActionsRun { run_id: 777 },
        updated_at: "2026-12-12T11:00:00Z".into(),
        started_at: None,
        completed_at: None,
    }
}

fn failed_step() -> FailedStep {
    FailedStep {
        name: "Run cargo test".into(),
        number: 4,
        conclusion: "failure".into(),
    }
}

/// An agent PR with a failed Actions check, synced once.
#[allow(clippy::unwrap_used, reason = "test helper")]
async fn failing_pr(engine: &Engine, github: &FakeGithub) -> RemotePullRequest {
    let mut pr = make_pr(80, "codex-bot", "2026-12-12T10:00:00Z");
    pr.check_rollup = CheckRollupState::Failure;
    github.put_pr(pr.clone());
    github.put_pr_checks(repo(), &pr.head_oid, vec![failed_actions_check(&pr, 4242)]);
    github.put_actions_job_steps(4242, vec![failed_step()]);
    engine.advance(Attention::Focused).await;
    pr
}

#[allow(clippy::unwrap_used, reason = "test helper")]
async fn step_info(engine: &Engine, pr_id: &str) -> CheckStepInfo {
    let detail = engine.pr_detail(pr_id).await.unwrap().unwrap();
    detail.checks[0].step_info.clone()
}

/// Incident: the head-check Reader passed GitHub's raw `Pending` step info to the lookup, so
/// every failed Actions check cost one REST call every 50 s forever.
#[tokio::test]
async fn failed_steps_are_read_once_not_at_every_head_check_read() {
    let (engine, github, clock, _dir) = setup().await;
    failing_pr(&engine, &github).await;
    assert_eq!(
        step_info(&engine, "PR_80").await,
        CheckStepInfo::Available {
            failed_steps: vec![failed_step()]
        }
    );
    let before = github.calls_len();
    for _ in 0..12 {
        clock.advance(50_000);
        engine.advance(Attention::Focused).await;
    }
    assert!(
        github.count_calls_since(before, |c| c == "read_pr_head_checks") >= 10,
        "head checks kept being read"
    );
    assert_eq!(
        github.count_calls_since(0, |c| c == "read_actions_job_steps"),
        1,
        "the failed steps are read once"
    );
}

#[tokio::test]
async fn a_rate_limited_step_lookup_keeps_the_check_pending_and_tries_again_later() {
    let (engine, github, clock, _dir) = setup().await;
    github.fail_next_job_steps(vec![engine::github::GithubError::RateLimited {
        retry_after_secs: Some(1),
        reset_at: None,
    }]);
    failing_pr(&engine, &github).await;
    assert_eq!(
        step_info(&engine, "PR_80").await,
        CheckStepInfo::Pending,
        "a rate limit is not a lasting failure"
    );

    clock.advance(50_000);
    engine.advance(Attention::Focused).await;
    assert_eq!(
        step_info(&engine, "PR_80").await,
        CheckStepInfo::Available {
            failed_steps: vec![failed_step()]
        }
    );
}

#[tokio::test]
async fn a_failed_later_pr_page_keeps_what_the_first_page_read_and_spent() {
    let (engine, github, _clock, _dir) = setup().await;
    for n in 1..=55 {
        github.put_pr(make_pr(n, "codex-bot", "2026-12-12T10:00:00Z"));
    }
    github.fail_next_later_pr_page(
        repo(),
        engine::github::GithubError::Network("connection reset".into()),
    );
    let adv = engine.advance(Attention::Focused).await;
    assert_eq!(adv.failed.len(), 1, "{:?}", adv.failed);
    assert!(adv.spent.graphql_points >= 1, "page 1 was spent");
    assert_eq!(
        engine.snapshot().unwrap().pull_requests.len(),
        50,
        "page 1 is kept"
    );
}

#[allow(clippy::unwrap_used, reason = "test helper")]
fn queue_states(dir: &tempfile::TempDir) -> Vec<String> {
    let db = rusqlite::Connection::open(dir.path().join("state.db")).unwrap();
    let mut stmt = db
        .prepare("SELECT state FROM write_queue ORDER BY id")
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Builds the action under test for a PR.
type ActionFor = fn(&RemotePullRequest) -> Action;

/// A review, a check re-run or a merge whose answer was lost may have gone through: it becomes
/// `unknown` and is not sent again on its own (shared contract).
#[tokio::test]
async fn a_lost_answer_to_a_review_retry_or_merge_is_unknown_and_not_sent_again() {
    let cases: [(&str, ActionFor); 3] = [
        ("submit_pr_review", |pr| Action::SubmitPrReview {
            pr_id: pr.node_id.clone(),
            local_id: "pending:rev-lost".into(),
            head_oid: pr.head_oid.clone(),
            event: ReviewEvent::Approve,
            body: "Ship it".into(),
        }),
        ("rerun_workflow_run", |pr| Action::RetryFailedCheck {
            pr_id: pr.node_id.clone(),
            head_oid: pr.head_oid.clone(),
            target: RetryCheckTarget::ActionsRun { run_id: 901 },
        }),
        ("merge_pr", |pr| Action::MergePr {
            pr_id: pr.node_id.clone(),
            expected_head_oid: pr.head_oid.clone(),
            method: None,
        }),
    ];
    for (write, action) in cases {
        let (engine, github, _clock, dir) = setup().await;
        let pr = make_pr(90, "codex-bot", "2026-12-12T10:00:00Z");
        github.put_pr(pr.clone());
        engine.advance(Attention::Focused).await;

        github.fail_next_writes(vec![engine::github::GithubError::NoAnswer(
            "timed out".into(),
        )]);
        engine.execute(action(&pr)).unwrap();
        let before = github.calls_len();
        engine.advance(Attention::Focused).await;
        assert_eq!(
            github.calls().get(before..),
            Some(&[write][..]),
            "{write} is sent once, with no immediate retry"
        );
        assert_eq!(queue_states(&dir), vec!["unknown"], "{write}");
        let detail = engine.pr_detail(&pr.node_id).await.unwrap().unwrap();
        let shown = detail.summary.write.is_some()
            || detail
                .reviews
                .iter()
                .any(|r| matches!(r.write, Some(engine::model::ItemWrite::Retrying { .. })));
        assert!(shown, "{write}: the unknown outcome shows");
    }
}

#[tokio::test]
async fn a_refused_comment_shows_on_the_detail_and_leaves_the_pr_row_alone() {
    let (engine, github, _clock, _dir) = setup().await;
    github.put_pr(make_pr(91, "codex-bot", "2026-12-12T10:00:00Z"));
    engine.advance(Attention::Focused).await;

    github.fail_next_writes(vec![engine::github::GithubError::NotFound("PR_91".into())]);
    engine
        .execute(Action::PostPrComment {
            pr_id: "PR_91".into(),
            local_id: "pending:c-refused".into(),
            body: "Please rebase".into(),
        })
        .unwrap();
    // The UI keeps the draft until GitHub holds the comment.
    engine
        .set_pr_comment_draft("PR_91", "Please rebase".into())
        .unwrap();
    engine.advance(Attention::Focused).await;

    let (_, row_write) = group_and_write(&engine, "PR_91");
    assert!(!row_write, "a refused comment does not mark the PR row");
    let detail = engine.pr_detail("PR_91").await.unwrap().unwrap();
    assert!(detail.summary.write.is_none());
    assert!(matches!(
        detail.comments.as_slice(),
        [c] if c.node_id == "pending:c-refused"
            && matches!(c.write, Some(engine::model::CommentWrite::Rejected { .. }))
    ));
    assert_eq!(engine.pr_comment_draft("PR_91").unwrap(), "Please rebase");

    // A later comment GitHub holds clears the draft and the earlier refusal.
    engine
        .execute(Action::PostPrComment {
            pr_id: "PR_91".into(),
            local_id: "pending:c-ok".into(),
            body: "Please rebase".into(),
        })
        .unwrap();
    engine
        .set_pr_comment_draft("PR_91", "Please rebase".into())
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert_eq!(engine.pr_comment_draft("PR_91").unwrap(), "");
    let detail = engine.pr_detail("PR_91").await.unwrap().unwrap();
    assert_eq!(detail.comments.len(), 1);
    assert!(detail.comments[0].write.is_none());
}

#[tokio::test]
async fn a_confirmed_draft_toggle_clears_an_earlier_refusal() {
    let (engine, github, _clock, _dir) = setup().await;
    github.put_pr(make_pr(92, "codex-bot", "2026-12-12T10:00:00Z"));
    engine.advance(Attention::Focused).await;

    github.fail_next_writes(vec![engine::github::GithubError::NotFound("PR_92".into())]);
    engine
        .execute(Action::SetPrDraft {
            pr_id: "PR_92".into(),
            is_draft: true,
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert!(group_and_write(&engine, "PR_92").1, "the refusal shows");

    engine
        .execute(Action::SetPrDraft {
            pr_id: "PR_92".into(),
            is_draft: true,
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert_eq!(
        group_and_write(&engine, "PR_92"),
        (Some(PrGroup::Draft), false),
        "a confirmed toggle leaves no earlier refusal behind"
    );
}

/// The lookup of a lost post must not take an older comment with the same text for it.
#[tokio::test]
async fn a_lost_comment_is_not_mistaken_for_an_earlier_one_with_the_same_text() {
    let (engine, github, clock, _dir) = setup().await;
    github.put_pr(make_pr(93, "codex-bot", "2026-12-12T10:00:00Z"));
    engine.advance(Attention::Focused).await;

    let post = |local: &str| Action::PostPrComment {
        pr_id: "PR_93".into(),
        local_id: local.into(),
        body: "LGTM".into(),
    };
    engine.execute(post("pending:first")).unwrap();
    engine.advance(Attention::Focused).await;
    assert_eq!(github.pr_comments("PR_93").len(), 1);

    // The second post never reaches GitHub and its answer is lost.
    clock.advance(1_000);
    github.fail_next_writes(vec![engine::github::GithubError::NoAnswer(
        "timed out".into(),
    )]);
    engine.execute(post("pending:second")).unwrap();
    engine.advance(Attention::Focused).await;
    for _ in 0..8 {
        clock.advance(6_000);
        engine.advance(Attention::Focused).await;
    }
    assert_eq!(
        github.pr_comments("PR_93").len(),
        2,
        "the lost comment was not found, so it was sent again"
    );
}

#[tokio::test]
async fn a_rate_limited_detail_read_waits_loading_and_wakes_when_the_limit_lifts() {
    let (engine, github, clock, _dir) = setup().await;
    github.put_pr(make_pr(94, "codex-bot", "2026-12-12T10:00:00Z"));
    engine.advance(Attention::Focused).await;

    github.fail_reads_of(
        &repo(),
        Some(engine::github::GithubError::RateLimited {
            retry_after_secs: Some(120),
            reset_at: None,
        }),
    );
    engine
        .request_pr_detail("PR_94".into(), PrDetailCollection::Reviews, None)
        .await
        .unwrap();
    let adv = engine.serve_demands().await;
    assert!(!adv.failed.is_empty(), "the rate limit is reported");
    assert!(
        adv.next_wake
            .is_some_and(|wake| wake.0 <= clock_now(&clock) + 120_000),
        "wakes when the hold ends: {:?}",
        adv.next_wake
    );
    let state = |d: &engine::prs::PullRequestDetail| {
        d.load_states.get(&PrDetailCollection::Reviews).cloned()
    };
    let detail = engine.pr_detail("PR_94").await.unwrap().unwrap();
    assert_eq!(state(&detail), Some(CollectionLoadState::Loading));

    // Still held a minute later: nothing is read.
    let before = github.calls_len();
    clock.advance(60_000);
    engine.serve_demands().await;
    assert_eq!(
        github.count_calls_since(before, |c| c == "read_pr_detail_collection"),
        0
    );

    github.fail_reads_of(&repo(), None);
    clock.advance(61_000);
    engine.serve_demands().await;
    let detail = engine.pr_detail("PR_94").await.unwrap().unwrap();
    assert_eq!(state(&detail), Some(CollectionLoadState::Complete));
}

#[tokio::test]
async fn a_failed_detail_read_says_changed_so_the_ui_leaves_loading() {
    let (engine, github, _clock, _dir) = setup().await;
    github.put_pr(make_pr(95, "codex-bot", "2026-12-12T10:00:00Z"));
    engine.advance(Attention::Focused).await;

    github.fail_reads_of(
        &repo(),
        Some(engine::github::GithubError::Unexpected("boom".into())),
    );
    engine
        .request_pr_detail("PR_95".into(), PrDetailCollection::Files, None)
        .await
        .unwrap();
    let adv = engine.serve_demands().await;
    assert!(adv.changed.pull_requests.contains(&"PR_95".to_string()));
    let detail = engine.pr_detail("PR_95").await.unwrap().unwrap();
    assert!(matches!(
        detail.load_states.get(&PrDetailCollection::Files),
        Some(CollectionLoadState::Failed { .. })
    ));
}

fn clock_now(clock: &FakeClock) -> i64 {
    use engine::clock::Clock;
    clock.now().0
}

#[tokio::test]
async fn a_requested_reviewer_shows_at_once_lands_without_a_read_and_a_refusal_rolls_back() {
    let (engine, github, _clock, _dir) = setup().await;
    let mut pr = make_pr(90, "codex-bot", "2026-12-12T10:00:00Z");
    pr.requested_reviewers = vec![RequestedReviewer {
        login: "bob".into(),
        avatar_url: "https://avatars.example/bob".into(),
        is_team: false,
    }];
    github.put_pr(pr);
    engine.advance(Attention::Focused).await;

    // Local refusals: no call, nothing queued.
    for bad in ["codex-bot", "@codex-bot", "not a login", "-dash", ""] {
        assert!(
            engine
                .execute(Action::RequestPrReviewer {
                    pr_id: "PR_90".into(),
                    reviewer_login: bad.into(),
                })
                .is_err(),
            "{bad:?} must be refused before queueing"
        );
    }
    // Already requested: nothing to do.
    let again = engine
        .execute(Action::RequestPrReviewer {
            pr_id: "PR_90".into(),
            reviewer_login: "Bob".into(),
        })
        .unwrap();
    assert!(again.is_empty());

    // Optimistic: the reviewer shows before GitHub answers.
    let changed = engine
        .execute(Action::RequestPrReviewer {
            pr_id: "PR_90".into(),
            reviewer_login: " @alice ".into(),
        })
        .unwrap();
    assert_eq!(changed.pull_requests, vec!["PR_90".to_string()]);
    let pending = engine.pr_detail("PR_90").await.unwrap().unwrap();
    let logins: Vec<_> = pending
        .summary
        .requested_reviewers
        .iter()
        .map(|r| r.login.as_str())
        .collect();
    assert_eq!(logins, vec!["bob", "alice"]);
    assert_eq!(
        pending.summary.write,
        Some(engine::model::ItemWrite::Pending)
    );

    // Confirmed: one REST request, then the reviewer is in cache.db from the answer, never read
    // again.
    let before = github.calls_len();
    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.failed.is_empty(), "{:?}", adv.failed);
    assert_eq!(
        github.count_calls_since(before, |c| c == "request_pr_reviewer"),
        1
    );
    assert_eq!(
        github.count_calls_since(before, |c| c == "list_pull_requests"
            || c == "read_pr_detail_collection"),
        0,
        "a confirmed review request must not re-fetch the pull request"
    );
    let confirmed = engine.pr_detail("PR_90").await.unwrap().unwrap();
    assert!(confirmed.summary.write.is_none());
    let alice = confirmed
        .summary
        .requested_reviewers
        .iter()
        .find(|r| r.login == "alice")
        .expect("alice is requested");
    assert_eq!(alice.avatar_url, "https://avatars.example/alice");
    assert_eq!(confirmed.summary.requested_reviewers.len(), 2);

    // Refused by GitHub: the optimistic reviewer goes away and the reason is shown.
    github.set_pr_reviewer_refusal(
        "mallory",
        "Reviews may only be requested from collaborators.",
    );
    engine
        .execute(Action::RequestPrReviewer {
            pr_id: "PR_90".into(),
            reviewer_login: "mallory".into(),
        })
        .unwrap();
    let optimistic = engine.pr_detail("PR_90").await.unwrap().unwrap();
    assert!(
        optimistic
            .summary
            .requested_reviewers
            .iter()
            .any(|r| r.login == "mallory")
    );
    engine.advance(Attention::Focused).await;
    let refused = engine.pr_detail("PR_90").await.unwrap().unwrap();
    assert!(
        !refused
            .summary
            .requested_reviewers
            .iter()
            .any(|r| r.login == "mallory"),
        "a refused reviewer is rolled back"
    );
    match refused.summary.write {
        Some(engine::model::ItemWrite::Rejected { reason }) => {
            assert!(reason.contains("collaborators"), "{reason}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn check_start_and_end_times_survive_the_cache() {
    let (engine, github, clock, _dir) = setup().await;
    let mut pr = make_pr(91, "codex-bot", "2026-12-12T10:00:00Z");
    pr.check_rollup = CheckRollupState::Failure;
    github.put_pr(pr.clone());
    let mut check = failed_actions_check(&pr, 9_101);
    check.started_at = Some("2026-12-12T10:00:00Z".into());
    check.completed_at = Some("2026-12-12T10:08:25Z".into());
    github.put_pr_checks(repo(), &pr.head_oid, vec![check]);
    engine.advance(Attention::Focused).await;
    clock.advance(50_000);
    engine.advance(Attention::Focused).await;
    let checks = engine.pr_checks(&repo(), &pr.head_oid).unwrap();
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert_eq!(
        checks[0].started_at.as_deref(),
        Some("2026-12-12T10:00:00Z")
    );
    assert_eq!(
        checks[0].completed_at.as_deref(),
        Some("2026-12-12T10:08:25Z")
    );
}

// ---- Editing a pull request's title and description, and its own comments ----

#[allow(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: a failure here is a broken fixture"
)]
fn shown_pr(engine: &Engine, pr_id: &str) -> engine::prs::PullRequestSummary {
    engine
        .snapshot()
        .unwrap()
        .pull_requests
        .into_iter()
        .find(|p| p.node_id == pr_id)
        .unwrap()
}

/// Reads the description, which only a detail read brings.
#[allow(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: a failure here is a broken fixture"
)]
async fn read_detail(engine: &Engine, pr_id: &str) {
    engine
        .request_pr_detail(pr_id.into(), PrDetailCollection::Comments, None)
        .await
        .unwrap();
    // Demands are served apart from `advance` (architecture rule 13).
    engine.serve_demands().await;
    engine.advance(Attention::Focused).await;
}

#[allow(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: a failure here is a broken fixture"
)]
async fn setup_edit(n: u64) -> (Engine, Arc<FakeGithub>, Arc<FakeClock>, tempfile::TempDir) {
    let (engine, github, clock, dir) = setup().await;
    github.put_pr(make_pr(n, "kuxyy", "2026-12-12T10:00:00Z"));
    engine.advance(Attention::Focused).await;
    read_detail(&engine, &format!("PR_{n}")).await;
    let detail = engine.pr_detail(&format!("PR_{n}")).await.unwrap().unwrap();
    assert_eq!(detail.body, format!("Body of PR #{n}"), "the body is read");
    (engine, github, clock, dir)
}

#[tokio::test]
async fn an_edited_pr_shows_at_once_and_settles_without_reading_it_again() {
    let (engine, github, _clock, _dir) = setup_edit(80).await;
    let changed = engine
        .execute(Action::EditPr {
            pr_id: "PR_80".into(),
            title: Some("New title".into()),
            body: Some("New body".into()),
        })
        .unwrap();
    assert_eq!(changed.pull_requests, ["PR_80"]);

    // Before GitHub answers: the list and the detail already show it.
    assert_eq!(shown_pr(&engine, "PR_80").title, "New title");
    assert!(shown_pr(&engine, "PR_80").write.is_some());
    let detail = engine.pr_detail("PR_80").await.unwrap().unwrap();
    assert_eq!(detail.summary.title, "New title");
    assert_eq!(detail.body, "New body");

    // Each text is its own write; the confirmed ones are never followed by a read.
    let before = github.calls_len();
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.calls().get(before..).unwrap(),
        ["edit_pr", "edit_pr"],
        "two writes and no read"
    );
    assert_eq!(github.pr("PR_80").unwrap().title, "New title");
    assert_eq!(github.pr("PR_80").unwrap().body, "New body");
    assert_eq!(shown_pr(&engine, "PR_80").title, "New title");
    assert_eq!(shown_pr(&engine, "PR_80").write, None);
    let detail = engine.pr_detail("PR_80").await.unwrap().unwrap();
    assert_eq!(detail.body, "New body", "the cache holds GitHub's answer");

    // Nothing is due afterwards.
    let before = github.calls_len();
    engine.advance(Attention::Focused).await;
    assert_eq!(github.calls_len(), before);
}

#[tokio::test]
async fn a_title_only_or_body_only_edit_sends_only_that_text() {
    let (engine, github, _clock, _dir) = setup_edit(81).await;
    let before = github.calls_len();
    engine
        .execute(Action::EditPr {
            pr_id: "PR_81".into(),
            title: Some("Only the title".into()),
            body: None,
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert_eq!(github.calls().get(before..).unwrap(), ["edit_pr"]);
    assert_eq!(github.pr("PR_81").unwrap().title, "Only the title");
    assert_eq!(github.pr("PR_81").unwrap().body, "Body of PR #81");

    // A text equal to the one shown queues nothing.
    let changed = engine
        .execute(Action::EditPr {
            pr_id: "PR_81".into(),
            title: Some("Only the title".into()),
            body: Some("Body of PR #81".into()),
        })
        .unwrap();
    assert!(changed.is_empty());

    let before = github.calls_len();
    engine
        .execute(Action::EditPr {
            pr_id: "PR_81".into(),
            title: None,
            body: Some("Only the body".into()),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert_eq!(github.calls().get(before..).unwrap(), ["edit_pr"]);
    assert_eq!(github.pr("PR_81").unwrap().title, "Only the title");
    assert_eq!(github.pr("PR_81").unwrap().body, "Only the body");
}

#[tokio::test]
async fn a_pr_body_is_sent_exactly_as_typed_and_can_be_emptied() {
    let (engine, github, _clock, _dir) = setup_edit(82).await;
    let typed = "line one  \r\nline two\t\r\n\r\n  indented \n";
    engine
        .execute(Action::EditPr {
            pr_id: "PR_82".into(),
            title: None,
            body: Some(typed.into()),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert_eq!(github.pr("PR_82").unwrap().body, typed);
    assert_eq!(
        engine.pr_detail("PR_82").await.unwrap().unwrap().body,
        typed
    );

    // An empty description is a description too: the cache must not keep the old one.
    engine
        .execute(Action::EditPr {
            pr_id: "PR_82".into(),
            title: None,
            body: Some(String::new()),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert_eq!(github.pr("PR_82").unwrap().body, "");
    assert_eq!(engine.pr_detail("PR_82").await.unwrap().unwrap().body, "");

    // A title needs some text.
    assert!(
        engine
            .execute(Action::EditPr {
                pr_id: "PR_82".into(),
                title: Some("  ".into()),
                body: None,
            })
            .is_err()
    );
}

#[tokio::test]
async fn a_refused_pr_edit_rolls_back_and_says_why() {
    let (engine, github, _clock, _dir) = setup_edit(83).await;
    github.fail_next_writes(vec![engine::github::GithubError::Unexpected(
        "Resource not accessible by integration".into(),
    )]);
    engine
        .execute(Action::EditPr {
            pr_id: "PR_83".into(),
            title: Some("Refused title".into()),
            body: None,
        })
        .unwrap();
    assert_eq!(shown_pr(&engine, "PR_83").title, "Refused title");
    engine.advance(Attention::Focused).await;
    let pr = shown_pr(&engine, "PR_83");
    assert_eq!(pr.title, "PR #83", "GitHub's title is back");
    assert_eq!(
        pr.write,
        Some(engine::model::ItemWrite::Rejected {
            reason: "Resource not accessible by integration".into()
        })
    );
    assert_eq!(github.pr("PR_83").unwrap().title, "PR #83");

    // Never sent again; the next edit replaces the refusal.
    let before = github.calls_len();
    engine.advance(Attention::Focused).await;
    assert_eq!(github.count_calls_since(before, |c| c == "edit_pr"), 0);
    engine
        .execute(Action::EditPr {
            pr_id: "PR_83".into(),
            title: Some("Second try".into()),
            body: None,
        })
        .unwrap();
    assert_eq!(
        shown_pr(&engine, "PR_83").write,
        Some(engine::model::ItemWrite::Pending)
    );
}

#[tokio::test]
async fn a_pr_description_changed_on_github_first_wins_over_the_edit() {
    let (engine, github, clock, _dir) = setup_edit(84).await;
    // The first send fails, so the edit waits while a read brings GitHub's newer description.
    github.fail_next_writes(vec![engine::github::GithubError::Network("offline".into())]);
    engine
        .execute(Action::EditPr {
            pr_id: "PR_84".into(),
            title: None,
            body: Some("My description".into()),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    let mut theirs = make_pr(84, "kuxyy", "2026-12-12T11:00:00Z");
    theirs.body = "Their description".into();
    github.put_pr(theirs);
    // The edit's wait is not over yet, so this advance only reads.
    read_detail(&engine, "PR_84").await;

    let before = github.calls_len();
    clock.advance(60_000);
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.count_calls_since(before, |c| c == "edit_pr"),
        0,
        "not sent over GitHub's newer text"
    );
    let detail = engine.pr_detail("PR_84").await.unwrap().unwrap();
    assert_eq!(detail.body, "Their description");
    assert_eq!(
        detail.summary.write,
        Some(engine::model::ItemWrite::Rejected {
            reason: "Description was changed on GitHub first".into()
        })
    );
}

#[tokio::test]
async fn own_pr_comments_are_edited_and_deleted_without_reading_the_pr_again() {
    let (engine, github, _clock, _dir) = setup_edit(85).await;
    engine
        .execute(Action::PostPrComment {
            pr_id: "PR_85".into(),
            local_id: "pending:c1".into(),
            body: "First".into(),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    let id = github.pr_comments("PR_85")[0].node_id.clone();
    read_detail(&engine, "PR_85").await;
    assert_eq!(
        engine.pr_detail("PR_85").await.unwrap().unwrap().comments[0].node_id,
        id
    );

    // Edit: shown at once, then settled with GitHub's answer.
    let changed = engine
        .execute(Action::EditComment {
            comment_id: id.clone(),
            body: "Edited".into(),
        })
        .unwrap();
    assert_eq!(changed.pull_requests, ["PR_85"]);
    let detail = engine.pr_detail("PR_85").await.unwrap().unwrap();
    assert_eq!(detail.comments[0].body, "Edited");
    assert!(detail.comments[0].write.is_some());
    let before = github.calls_len();
    engine.advance(Attention::Focused).await;
    assert_eq!(github.calls().get(before..).unwrap(), ["update_comment"]);
    assert_eq!(github.pr_comments("PR_85")[0].body, "Edited");
    let detail = engine.pr_detail("PR_85").await.unwrap().unwrap();
    assert_eq!(detail.comments[0].body, "Edited");
    assert_eq!(detail.comments[0].write, None);

    // Delete: gone at once, then confirmed.
    engine
        .execute(Action::DeleteComment {
            comment_id: id.clone(),
        })
        .unwrap();
    assert!(
        engine
            .pr_detail("PR_85")
            .await
            .unwrap()
            .unwrap()
            .comments
            .is_empty()
    );
    let before = github.calls_len();
    engine.advance(Attention::Focused).await;
    assert_eq!(github.calls().get(before..).unwrap(), ["delete_comment"]);
    assert!(github.pr_comments("PR_85").is_empty());
    assert!(
        engine
            .pr_detail("PR_85")
            .await
            .unwrap()
            .unwrap()
            .comments
            .is_empty()
    );
}

#[tokio::test]
async fn a_refused_pr_comment_edit_shows_the_old_text_and_the_reason() {
    let (engine, github, _clock, _dir) = setup_edit(86).await;
    engine
        .execute(Action::PostPrComment {
            pr_id: "PR_86".into(),
            local_id: "pending:c1".into(),
            body: "First".into(),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    let id = github.pr_comments("PR_86")[0].node_id.clone();
    github.fail_next_writes(vec![engine::github::GithubError::Unexpected(
        "Forbidden".into(),
    )]);
    engine
        .execute(Action::EditComment {
            comment_id: id,
            body: "Edited".into(),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    let detail = engine.pr_detail("PR_86").await.unwrap().unwrap();
    assert_eq!(detail.comments[0].body, "First");
    assert_eq!(
        detail.comments[0].write,
        Some(engine::model::CommentWrite::Rejected {
            reason: "Forbidden".into()
        })
    );
}
