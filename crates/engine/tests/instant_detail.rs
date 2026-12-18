//! Opening a detail never waits (architecture rule 10, ADR-0006 amendment of 2026-12-17).
//!
//! What a click asks for is served apart from `advance`, with no lock of the scheduler held
//! across a request; the whole detail of a PR is one query; and a detail already read at the PR's
//! current `updated_at` is opened with no request at all. `FakeGithub` holds a request in
//! flight (`gate_next_call`), so "an `advance` is in the middle of a long read" is deterministic.

#![allow(clippy::unwrap_used, reason = "integration test")]

use std::sync::Arc;
use std::time::Duration;

use engine::clock::{FakeClock, Timestamp};
use engine::github::FakeGithub;
use engine::model::{IssueState, RemoteIssue, RepoRef};
use engine::prs::{
    CheckRollupState, CollectionLoadState, MergeEligibility, MergeMethod, PrAuthor,
    PrDetailCollection, PrState, RemotePullRequest, ReviewDecision,
};
use engine::{Attention, Config, Deps, Engine, Sources};
use tempfile::tempdir;

const START: Timestamp = Timestamp(1_765_540_800_000);
const GUARD: Duration = Duration::from_secs(10);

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
    // The cold read: nothing is read before it is opened.
    .with_warm_up(false);
    engine.viewer().await.unwrap();
    engine
        .set_sources(Sources {
            repos: vec![repo()],
        })
        .await
        .unwrap();
    (engine, github, clock, dir)
}

/// A workspace with one open PR read by the list.
async fn with_pr() -> (Engine, Arc<FakeGithub>, Arc<FakeClock>, tempfile::TempDir) {
    let (engine, github, clock, dir) = setup().await;
    github.put_pr(make_pr(7, "ana", "2026-12-12T10:00:00Z"));
    engine.advance(Attention::Focused).await;
    (engine, github, clock, dir)
}

#[tokio::test]
async fn the_list_brings_the_body_so_the_description_is_there_before_any_detail_read() {
    let (engine, github, _clock, _dir) = with_pr().await;
    let before = github.calls_len();
    let detail = engine.pr_detail("PR_7").await.unwrap().unwrap();
    assert_eq!(detail.body, "Body of PR #7");
    assert!(!detail.fresh, "the rest of the detail was not read yet");
    assert_eq!(github.calls_len(), before, "reading it asks GitHub nothing");
}

#[tokio::test]
async fn the_whole_detail_of_a_pr_is_one_query_and_one_point() {
    let (engine, github, _clock, _dir) = with_pr().await;
    let before = github.calls_len();
    engine
        .request_pr_detail_all("PR_7".into(), false)
        .await
        .unwrap();
    let served = engine.serve_demands().await;
    let calls = github.call_log_since(before);
    assert_eq!(
        calls
            .iter()
            .filter(|(c, _)| *c == "read_pr_detail_all")
            .count(),
        1,
        "{calls:?}"
    );
    assert_eq!(
        calls
            .iter()
            .filter(|(c, _)| *c == "read_pr_detail_collection")
            .count(),
        0,
        "five collections are not five queries: {calls:?}"
    );
    assert_eq!(served.spent.graphql_points, 1);
    let detail = engine.pr_detail("PR_7").await.unwrap().unwrap();
    for collection in PrDetailCollection::ALL {
        assert_eq!(
            detail.load_states.get(&collection),
            Some(&CollectionLoadState::Complete),
            "{collection:?}"
        );
    }
    assert!(detail.fresh);
}

#[tokio::test]
async fn opening_a_detail_already_read_asks_for_nothing() {
    let (engine, github, _clock, _dir) = with_pr().await;
    engine
        .request_pr_detail_all("PR_7".into(), false)
        .await
        .unwrap();
    engine.serve_demands().await;
    let before = github.calls_len();
    // The UI's second open: read it, ask for it when it is not fresh.
    let detail = engine.pr_detail("PR_7").await.unwrap().unwrap();
    assert!(detail.fresh);
    engine
        .request_pr_detail_all("PR_7".into(), false)
        .await
        .unwrap();
    let served = engine.serve_demands().await;
    assert_eq!(github.calls_len(), before, "no request before the render");
    assert_eq!(served.spent, engine::github::Usage::NONE);
}

#[tokio::test]
async fn a_pr_that_moved_on_github_is_stale_and_read_again() {
    let (engine, github, clock, _dir) = with_pr().await;
    engine
        .request_pr_detail_all("PR_7".into(), false)
        .await
        .unwrap();
    engine.serve_demands().await;
    // Someone commented: the list reads the PR again with a newer `updated_at`.
    clock.advance(10 * 60 * 1000);
    github.put_pr(make_pr(7, "ana", "2026-12-12T11:00:00Z"));
    engine.advance(Attention::Focused).await;
    let detail = engine.pr_detail("PR_7").await.unwrap().unwrap();
    assert!(!detail.fresh, "the cached detail is shown and revalidated");
    let before = github.calls_len();
    engine
        .request_pr_detail_all("PR_7".into(), false)
        .await
        .unwrap();
    engine.serve_demands().await;
    assert_eq!(
        github.count_calls_since(before, |c| c == "read_pr_detail_all"),
        1
    );
    assert!(engine.pr_detail("PR_7").await.unwrap().unwrap().fresh);
}

/// The rule: a click never waits for the cycle of reads that is running. An `advance` is held in
/// the middle of paging a repository's 2,000 issues; the click is read, asked for and served
/// meanwhile, with one request.
#[tokio::test]
async fn a_click_is_served_while_a_long_advance_is_in_flight() {
    let (engine, github, clock, _dir) = with_pr().await;
    for number in 1..=2_000u64 {
        github.put_issue(RemoteIssue {
            node_id: format!("I_{number}"),
            repo: repo(),
            number,
            title: format!("Issue {number}"),
            body: String::new(),
            state: IssueState::Open,
            labels: Vec::new(),
            assignees: Vec::new(),
            updated_at: "2026-12-12T09:00:00Z".into(),
            planning: Default::default(),
        });
    }
    clock.advance(60 * 60 * 1000);
    // The first page of the issues goes through; the second stays in flight.
    let (first_in, first_release) = github.gate_next_call("list_issues");
    let (second_in, second_release) = github.gate_next_call("list_issues");
    first_release.send(()).unwrap();
    let advancing = engine.advance(Attention::Focused);
    let clicking = async {
        tokio::time::timeout(GUARD, async {
            first_in.await.unwrap();
            second_in.await.unwrap();
            let before = github.calls_len();
            // The click: the same three steps the app takes.
            engine
                .request_pr_detail_all("PR_7".into(), false)
                .await
                .unwrap();
            let served = engine.serve_demands().await;
            let detail = engine.pr_detail("PR_7").await.unwrap().unwrap();
            engine.set_visible_prs(vec!["PR_7".into()]).await;
            engine.refresh_now().await;
            let asked = github.call_log_since(before);
            assert_eq!(
                asked.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
                ["read_pr_detail_all"],
                "the click costs one request, whatever the advance is doing"
            );
            assert!(detail.fresh);
            assert_eq!(served.spent.graphql_points, 1);
        })
        .await
        .expect("the click waited for the advance");
        second_release.send(()).unwrap();
    };
    let (advanced, ()) = tokio::join!(advancing, clicking);
    assert!(advanced.failed.is_empty(), "{:?}", advanced.failed);
}
