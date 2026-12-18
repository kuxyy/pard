//! The head-check Reader batches the open PRs of every chosen repository into `nodes(ids:)`
//! calls of 50 ids (issue #28), offline against `FakeGithub`.

use std::sync::Arc;

use engine::clock::{FakeClock, Timestamp};
use engine::github::{FakeGithub, GithubError};
use engine::model::RepoRef;
use engine::prs::{
    ActionsJobRef, CheckContext, CheckKind, CheckRetryCapability, CheckRollupState, CheckStepInfo,
    FailedStep, MergeEligibility, MergeMethod, PrAuthor, PrState, RemotePullRequest,
    ReviewDecision, check_run_context_key, status_context_key,
};
use engine::{Attention, Config, Deps, Engine, Sources};
use tempfile::{TempDir, tempdir};

const START: Timestamp = Timestamp(1_765_540_800_000); // 2026-12-12T12:00:00Z

/// The head-check Reader's focused interval: past it, only head checks are due again.
const CHECKS_INTERVAL_MS: i64 = 50_000;

fn repos(count: usize) -> Vec<RepoRef> {
    (0..count)
        .map(|i| RepoRef::new("kuxyy", &format!("repo-{i}")))
        .collect()
}

/// An open PR by `author` in `repo`, its id `PR_<repo>_<n>` (zero-padded, so ids sort by `n`).
fn make_pr(repo: &RepoRef, n: u64, author: &str) -> RemotePullRequest {
    let name = repo.full_name().replace('/', "_");
    RemotePullRequest {
        node_id: format!("PR_{name}_{n:03}"),
        repo: repo.clone(),
        repo_id: format!("R_{name}"),
        number: n,
        title: format!("PR #{n}"),
        body: String::new(),
        author: PrAuthor {
            login: author.into(),
            avatar_url: String::new(),
            is_bot: author.contains("bot"),
        },
        labels: Vec::new(),
        state: PrState::Open,
        is_draft: false,
        head_oid: format!("sha_{name}_{n}"),
        head_ref_name: format!("feat/pr-{n}"),
        head_ref_id: Some(format!("REF_{name}_{n}")),
        head_repo: Some(repo.clone()),
        head_repo_id: Some(format!("R_{name}")),
        base_ref_name: "main".into(),
        is_head_default_branch: false,
        head_branch_deleted: false,
        default_merge_method: MergeMethod::Squash,
        review_decision: ReviewDecision::None,
        requested_reviewers: Vec::new(),
        check_rollup: CheckRollupState::Pending,
        merge_eligibility: MergeEligibility::Mergeable,
        closing_issue_ids: Vec::new(),
        url: String::new(),
        created_at: "2026-12-12T10:00:00Z".into(),
        updated_at: "2026-12-12T10:00:00Z".into(),
        merged_at: None,
        closed_at: None,
    }
}

/// Puts one external status check, with `conclusion`, on `pr`'s head in `FakeGithub`.
fn put_status(github: &FakeGithub, pr: &RemotePullRequest, conclusion: &str) {
    github.put_pr_checks(
        pr.repo.clone(),
        &pr.head_oid,
        vec![CheckContext {
            repo: pr.repo.clone(),
            head_oid: pr.head_oid.clone(),
            context_key: status_context_key("ci/status", "ci"),
            kind: CheckKind::StatusContext,
            name: "ci/status".into(),
            status: conclusion.into(),
            conclusion: conclusion.into(),
            details_url: None,
            provider: "ci".into(),
            check_run_id: None,
            check_suite_id: None,
            actions_job: None,
            step_info: CheckStepInfo::NotApplicableExternal,
            retry_capability: CheckRetryCapability::Unsupported,
            updated_at: "2026-12-12T12:00:00Z".into(),
            started_at: None,
            completed_at: None,
        }],
    );
}

/// An engine reading `chosen`, with `prs` (and a `pending` status on each head) on GitHub, after
/// its first full read.
#[allow(
    clippy::unwrap_used,
    reason = "test setup outside #[test]: a failure here is a broken fixture"
)]
async fn engine_with(
    chosen: &[RepoRef],
    prs: &[RemotePullRequest],
) -> (Engine, Arc<FakeGithub>, Arc<FakeClock>, TempDir) {
    let dir = tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.set_clock(clock.clone());
    for repo in chosen {
        github.put_repo(repo.clone());
    }
    for pr in prs {
        github.put_pr(pr.clone());
        put_status(&github, pr, "pending");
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
    .unwrap()
    // These tests count the head checks' reads alone.
    .with_warm_up(false);
    engine.viewer().await.unwrap();
    engine
        .set_sources(Sources {
            repos: chosen.to_vec(),
        })
        .await
        .unwrap();
    engine.set_known_agents(vec!["codex-bot".into()]).await;
    let first = engine.advance(Attention::Focused).await;
    assert!(first.failed.is_empty(), "{:?}", first.failed);
    (engine, github, clock, dir)
}

/// The conclusion of the first check on `pr_id`'s head, as `cache.db` holds it.
#[allow(clippy::unwrap_used, reason = "test helper")]
async fn conclusion(engine: &Engine, pr_id: &str) -> Option<String> {
    let detail = engine.pr_detail(pr_id).await.unwrap().unwrap();
    detail.checks.first().map(|c| c.conclusion.clone())
}

fn head_check_calls(github: &FakeGithub, since: usize) -> usize {
    github.count_calls_since(since, |c| c == "read_pr_head_checks")
}

/// Incident (#28): one head-check read per repository spent 720 GraphQL points an hour over
/// 10 repositories, although `nodes(ids:)` takes PR ids from any repository.
#[tokio::test]
async fn ten_repositories_share_one_head_check_call_per_focused_cycle() {
    let chosen = repos(10);
    let prs: Vec<_> = chosen.iter().map(|r| make_pr(r, 1, "codex-bot")).collect();
    let (engine, github, clock, _dir) = engine_with(&chosen, &prs).await;
    assert_eq!(
        head_check_calls(&github, 0),
        1,
        "the first read is one call"
    );

    for pr in &prs {
        put_status(&github, pr, "failure");
    }
    let before = github.calls_len();
    clock.advance(CHECKS_INTERVAL_MS);
    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.failed.is_empty(), "{:?}", adv.failed);
    assert_eq!(
        head_check_calls(&github, before),
        1,
        "one call for 10 repositories"
    );
    assert_eq!(adv.spent.graphql_points, 1);
    for pr in &prs {
        assert_eq!(
            conclusion(&engine, &pr.node_id).await.as_deref(),
            Some("failure"),
            "{} was refreshed",
            pr.node_id
        );
    }
}

/// 55 watched PRs over 5 repositories are 2 calls (50 + 5); PRs by others that are not on
/// screen are not read.
#[tokio::test]
async fn more_than_fifty_watched_prs_split_into_batches_of_fifty() {
    let chosen = repos(5);
    let mut prs = Vec::new();
    for repo in &chosen {
        prs.extend((1..=11).map(|n| make_pr(repo, n, "codex-bot")));
        prs.push(make_pr(repo, 99, "someone"));
    }
    let (engine, github, clock, _dir) = engine_with(&chosen, &prs).await;
    assert_eq!(head_check_calls(&github, 0), 2);

    for pr in &prs {
        put_status(&github, pr, "success");
    }
    let before = github.calls_len();
    clock.advance(CHECKS_INTERVAL_MS);
    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.failed.is_empty(), "{:?}", adv.failed);
    assert_eq!(head_check_calls(&github, before), 2, "ceil(55 / 50) calls");
    assert_eq!(adv.spent.graphql_points, 2);
    for pr in &prs {
        let expected = if pr.author.login == "someone" {
            None
        } else {
            Some("success")
        };
        assert_eq!(
            conclusion(&engine, &pr.node_id).await.as_deref(),
            expected,
            "{}",
            pr.node_id
        );
    }
}

/// A repository removed from the sources keeps its PRs in `cache.db`, but their head checks
/// are no longer read.
#[tokio::test]
async fn prs_of_a_removed_repository_are_not_read_again() {
    let chosen = repos(2);
    let kept = make_pr(&chosen[0], 1, "codex-bot");
    let removed = make_pr(&chosen[1], 1, "codex-bot");
    let (engine, github, clock, _dir) =
        engine_with(&chosen, &[kept.clone(), removed.clone()]).await;
    assert_eq!(
        conclusion(&engine, &removed.node_id).await.as_deref(),
        Some("pending")
    );

    engine
        .set_sources(Sources {
            repos: vec![chosen[0].clone()],
        })
        .await
        .unwrap();
    put_status(&github, &kept, "failure");
    put_status(&github, &removed, "failure");
    let before = github.calls_len();
    clock.advance(CHECKS_INTERVAL_MS);
    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.failed.is_empty(), "{:?}", adv.failed);
    assert_eq!(head_check_calls(&github, before), 1);
    assert_eq!(
        conclusion(&engine, &kept.node_id).await.as_deref(),
        Some("failure")
    );
    assert_eq!(
        conclusion(&engine, &removed.node_id).await.as_deref(),
        Some("pending"),
        "the removed repository's PR is still cached but not read"
    );
}

/// 60 watched PRs over 3 repositories, sorted by id: the first 50 go in the first call.
fn sixty_prs(chosen: &[RepoRef]) -> Vec<RemotePullRequest> {
    let mut prs: Vec<_> = chosen
        .iter()
        .flat_map(|r| (1..=20).map(move |n| make_pr(r, n, "codex-bot")))
        .collect();
    prs.sort_by(|a, b| a.node_id.cmp(&b.node_id));
    prs
}

/// The second batch fails: the first one's checks are kept, and its point is counted.
#[tokio::test]
async fn a_failed_later_batch_keeps_the_earlier_batch_and_its_spend() {
    let chosen = repos(3);
    let prs = sixty_prs(&chosen);
    let (engine, github, clock, _dir) = engine_with(&chosen, &prs).await;

    for pr in &prs {
        put_status(&github, pr, "failure");
    }
    github.script_head_checks(vec![None, Some(GithubError::Network("reset".into()))]);
    let before = github.calls_len();
    clock.advance(CHECKS_INTERVAL_MS);
    let adv = engine.advance(Attention::Focused).await;
    assert_eq!(adv.failed.len(), 1, "{:?}", adv.failed);
    assert_eq!(head_check_calls(&github, before), 2);
    assert_eq!(
        adv.spent.graphql_points, 1,
        "the first batch's point counts"
    );
    for (i, pr) in prs.iter().enumerate() {
        let expected = if i < 50 { "failure" } else { "pending" };
        assert_eq!(
            conclusion(&engine, &pr.node_id).await.as_deref(),
            Some(expected),
            "{}",
            pr.node_id
        );
    }
}

/// A failed Actions check on the last PR of the second batch, whose step lookup hits a rate
/// limit: both batches' points and the checks applied before it are kept.
#[tokio::test]
async fn a_failed_step_lookup_in_a_later_batch_keeps_the_earlier_work() {
    let chosen = repos(3);
    let prs = sixty_prs(&chosen);
    let (engine, github, clock, _dir) = engine_with(&chosen, &prs).await;

    for pr in &prs {
        put_status(&github, pr, "failure");
    }
    let last = &prs[59];
    let job = ActionsJobRef {
        repo: last.repo.clone(),
        run_id: 777,
        job_id: 4242,
        check_suite_id: None,
    };
    github.put_pr_checks(
        last.repo.clone(),
        &last.head_oid,
        vec![CheckContext {
            repo: last.repo.clone(),
            head_oid: last.head_oid.clone(),
            context_key: check_run_context_key("4242"),
            kind: CheckKind::CheckRun,
            name: "CI / test".into(),
            status: "completed".into(),
            conclusion: "failure".into(),
            details_url: None,
            provider: "GitHub Actions".into(),
            check_run_id: Some(4242),
            check_suite_id: None,
            actions_job: Some(job),
            step_info: CheckStepInfo::Pending,
            retry_capability: CheckRetryCapability::ActionsRun { run_id: 777 },
            updated_at: "2026-12-12T12:00:40Z".into(),
            started_at: None,
            completed_at: None,
        }],
    );
    github.put_actions_job_steps(
        4242,
        vec![FailedStep {
            name: "Run cargo test".into(),
            number: 4,
            conclusion: "failure".into(),
        }],
    );
    github.fail_next_job_steps(vec![GithubError::RateLimited {
        retry_after_secs: Some(1),
        reset_at: None,
    }]);
    let before = github.calls_len();
    clock.advance(CHECKS_INTERVAL_MS);
    let adv = engine.advance(Attention::Focused).await;
    assert_eq!(adv.failed.len(), 1, "{:?}", adv.failed);
    assert_eq!(head_check_calls(&github, before), 2);
    assert_eq!(adv.spent.graphql_points, 2, "both batches' points count");
    for pr in &prs {
        assert_eq!(
            conclusion(&engine, &pr.node_id).await.as_deref(),
            Some("failure"),
            "{}",
            pr.node_id
        );
    }
    let detail = engine.pr_detail(&last.node_id).await;
    let step_info = detail.ok().flatten().map(|d| d.checks[0].step_info.clone());
    assert_eq!(
        step_info,
        Some(CheckStepInfo::Pending),
        "looked up again later"
    );
}
