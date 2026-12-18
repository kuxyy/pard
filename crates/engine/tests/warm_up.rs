//! The warm-up (architecture rule 14, ADR-0004 amendment of 2026-12-17): the details a person
//! can open from a list are read in the background, in batches, so they are in `cache.db`
//! before the click. Everything runs over `FakeGithub`, which counts each call and its cost.

#![allow(clippy::unwrap_used, reason = "integration test")]

use std::sync::Arc;

use engine::clock::{Clock, FakeClock, Timestamp};
use engine::github::FakeGithub;
use engine::model::RepoRef;
use engine::prs::{
    CheckRollupState, MergeEligibility, MergeMethod, PrAuthor, PrState, RemotePullRequest,
    ReviewDecision,
};
use engine::{Action, Attention, Config, Deps, Engine, Sources};
use tempfile::tempdir;

const START: Timestamp = Timestamp(1_765_540_800_000);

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
    .unwrap();
    engine.viewer().await.unwrap();
    engine
        .set_sources(Sources {
            repos: vec![repo()],
        })
        .await
        .unwrap();
    (engine, github, clock, dir)
}

/// `n` open PRs, number 1 the oldest, each updated a minute after the one before.
fn put_prs(github: &FakeGithub, n: u64) {
    for number in 1..=n {
        github.put_pr(make_pr(
            number,
            "ana",
            &format!("2026-12-12T10:{:02}:00Z", number % 60),
        ));
    }
}

async fn warm_everything(engine: &Engine, clock: &FakeClock) {
    for _ in 0..8 {
        engine.advance(Attention::Focused).await;
        clock.advance(3_000);
    }
}

fn batch_calls(github: &FakeGithub, since: usize) -> usize {
    github.count_calls_since(since, |c| c == "read_pr_details_batch")
}

#[tokio::test]
async fn an_open_pr_in_the_list_has_its_detail_cached_before_it_is_opened() {
    let (engine, github, _clock, _dir) = setup().await;
    put_prs(&github, 3);
    engine.advance(Attention::Focused).await;
    let before = github.calls_len();
    for number in 1..=3 {
        let detail = engine
            .pr_detail(&format!("PR_{number}"))
            .await
            .unwrap()
            .unwrap();
        assert!(detail.fresh, "PR {number} was read before it was opened");
        assert_eq!(detail.body, format!("Body of PR #{number}"));
    }
    assert_eq!(
        github.calls_len(),
        before,
        "opening them asks GitHub nothing"
    );
    assert_eq!(
        github.count_calls_since(0, |c| c == "read_pr_details_batch"),
        1,
        "three PRs are one query"
    );
    assert_eq!(
        github.count_calls_since(0, |c| c == "read_pr_detail_collection"),
        0
    );
}

#[tokio::test]
async fn the_warm_up_goes_in_batches_of_ten_over_the_thirty_most_recent_and_what_is_on_screen() {
    let (engine, github, clock, _dir) = setup().await;
    put_prs(&github, 45);
    // PR 2 is old, so outside the window; the person has it on screen.
    engine.set_visible_prs(vec!["PR_2".into()]).await;
    warm_everything(&engine, &clock).await;
    let mut fresh = Vec::new();
    for number in 1..=45 {
        if engine
            .pr_detail(&format!("PR_{number}"))
            .await
            .unwrap()
            .unwrap()
            .fresh
        {
            fresh.push(number);
        }
    }
    let mut expected: Vec<u64> = (16..=45).collect();
    expected.insert(0, 2);
    assert_eq!(fresh, expected, "the window and what is on screen, no more");
    // 31 PRs in batches of ten: four queries.
    assert_eq!(batch_calls(&github, 0), 4);
}

#[tokio::test]
async fn an_unchanged_detail_costs_nothing_the_next_hour() {
    let (engine, github, clock, _dir) = setup().await;
    put_prs(&github, 5);
    warm_everything(&engine, &clock).await;
    let before = github.calls_len();
    clock.advance(60 * 60 * 1000);
    engine.advance(Attention::Focused).await;
    assert_eq!(batch_calls(&github, before), 0);
    assert_eq!(
        github.count_calls_since(before, |c| c == "read_pr_detail_all"),
        0
    );
}

#[tokio::test]
async fn a_pr_that_moves_is_warmed_again_alone() {
    let (engine, github, clock, _dir) = setup().await;
    put_prs(&github, 5);
    warm_everything(&engine, &clock).await;
    clock.advance(10 * 60 * 1000);
    github.put_pr(make_pr(3, "ana", "2026-12-12T12:00:00Z"));
    let before = github.calls_len();
    warm_everything(&engine, &clock).await;
    assert_eq!(batch_calls(&github, before), 1, "one query for the one PR");
    assert!(engine.pr_detail("PR_3").await.unwrap().unwrap().fresh);
}

/// ADR-0005: nothing read earlier overwrites what a write is settling.
#[tokio::test]
async fn a_pr_with_a_write_in_flight_is_left_alone_by_the_warm_up() {
    let (engine, github, clock, _dir) = setup().await;
    put_prs(&github, 2);
    engine.advance(Attention::Focused).await;
    // A comment whose answer is lost stays `unknown`: a write in flight on PR 2.
    clock.advance(10 * 60 * 1000);
    github.put_pr(make_pr(2, "ana", "2026-12-12T12:00:00Z"));
    github.fail_next_writes(vec![engine::github::GithubError::NoAnswer("lost".into())]);
    engine
        .execute(Action::PostPrComment {
            pr_id: "PR_2".into(),
            local_id: "pending:one".into(),
            body: "LGTM".into(),
        })
        .unwrap();
    warm_everything(&engine, &clock).await;
    assert!(
        !engine.pr_detail("PR_2").await.unwrap().unwrap().fresh,
        "PR 2 waits for its write"
    );
    assert!(
        engine.pr_detail("PR_1").await.unwrap().unwrap().fresh,
        "the other PR is not held back"
    );
}

/// ADR-0005 for the in-place edit: a title or description typed in pard is on screen at once and
/// the warm-up, reading what GitHub still has, must not put the old text back while the edit goes.
#[tokio::test]
async fn an_edit_in_flight_is_never_overwritten_by_the_warm_up() {
    let (engine, github, clock, _dir) = setup().await;
    put_prs(&github, 2);
    engine.advance(Attention::Focused).await;
    clock.advance(10 * 60 * 1000);
    // PR 2 moves on GitHub so it is due, and GitHub is unreachable: the edit stays queued.
    github.put_pr(make_pr(2, "ana", "2026-12-12T12:00:00Z"));
    github.fail_next_writes(vec![
        engine::github::GithubError::Network("offline".into());
        20
    ]);
    engine
        .execute(Action::EditPr {
            pr_id: "PR_2".into(),
            title: None,
            body: Some("My new description".into()),
        })
        .unwrap();
    warm_everything(&engine, &clock).await;
    let detail = engine.pr_detail("PR_2").await.unwrap().unwrap();
    assert!(!detail.fresh, "PR 2 waits for its edit");
    assert_eq!(detail.body, "My new description");
    assert!(
        engine.pr_detail("PR_1").await.unwrap().unwrap().fresh,
        "the other PR is not held back"
    );
}

#[tokio::test]
async fn a_rate_limited_warm_up_waits_for_the_limit_and_asks_nothing_meanwhile() {
    let (engine, github, clock, _dir) = setup().await;
    put_prs(&github, 3);
    github.fail_calls_of(
        "read_pr_details_batch",
        Some(engine::github::GithubError::RateLimited {
            retry_after_secs: Some(600),
            reset_at: None,
        }),
    );
    engine.advance(Attention::Focused).await;
    assert_eq!(batch_calls(&github, 0), 1, "it tried once and was refused");
    // The limit is lifted at GitHub, but the hold it asked for has not ended.
    github.fail_calls_of("read_pr_details_batch", None);
    for _ in 0..4 {
        clock.advance(60_000);
        engine.advance(Attention::Focused).await;
    }
    assert_eq!(
        batch_calls(&github, 0),
        1,
        "nothing is asked while it waits"
    );
    clock.advance(10 * 60_000);
    engine.advance(Attention::Focused).await;
    assert_eq!(
        batch_calls(&github, 0),
        2,
        "and it goes on when the hold ends"
    );
    assert!(engine.pr_detail("PR_1").await.unwrap().unwrap().fresh);
}

/// A busy day over ten repositories of forty open PRs each, one in ten moving every twenty
/// minutes: the warm-up adds under 10% of the GraphQL limit to the busiest hour, and the whole
/// stays under 30% (ADR-0004).
#[tokio::test]
async fn warming_a_busy_day_adds_under_ten_percent_of_the_graphql_limit_an_hour() {
    use std::collections::VecDeque;
    // GitHub's GraphQL limit is 5,000 points an hour.
    const LIMIT: u32 = 5_000;

    async fn peak_hour(warm: bool) -> u32 {
        let dir = tempdir().unwrap();
        let clock = Arc::new(FakeClock::at(START));
        let github = Arc::new(FakeGithub::signed_in("kuxyy"));
        github.set_clock(clock.clone());
        let repos: Vec<RepoRef> = (0..10)
            .map(|i| RepoRef::new("kuxyy", &format!("repo-{i}")))
            .collect();
        let put = |i: usize, n: u64, at: &str| {
            let mut pr = make_pr(n, "ana", at);
            pr.node_id = format!("PR_{i}_{n}");
            pr.repo = repos[i].clone();
            pr.head_repo = Some(repos[i].clone());
            github.put_pr(pr);
        };
        for (i, r) in repos.iter().enumerate() {
            github.put_repo(r.clone());
            for n in 1..=40 {
                put(i, n, "2026-12-12T10:00:00Z");
            }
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
        .with_warm_up(warm);
        engine.viewer().await.unwrap();
        engine
            .set_sources(Sources {
                repos: repos.clone(),
            })
            .await
            .unwrap();

        let day_end = START.0 + 24 * 60 * 60_000;
        let mut window: VecDeque<(i64, u32)> = VecDeque::new();
        let mut peak = 0;
        let mut next_churn = START.0 + 20 * 60_000;
        let mut round = 0usize;
        while clock.now().0 < day_end {
            let now = clock.now();
            if now.0 >= next_churn {
                next_churn += 20 * 60_000;
                round += 1;
                for k in 0..40 {
                    let i = (round * 7 + k * 3) % 10;
                    let n = u64::try_from((round * 11 + k * 5) % 40 + 1).unwrap();
                    put(i, n, &now.to_iso());
                }
            }
            let attention = if now.0 - START.0 < 8 * 60 * 60_000 {
                Attention::Focused
            } else {
                Attention::Background
            };
            let advanced = engine.advance(attention).await;
            assert!(advanced.failed.is_empty(), "{:?}", advanced.failed);
            window.push_back((now.0, advanced.spent.graphql_points));
            while window
                .front()
                .is_some_and(|(t, _)| now.0 - *t >= 60 * 60_000)
            {
                window.pop_front();
            }
            peak = peak.max(window.iter().map(|(_, p)| p).sum());
            let next = advanced.next_wake.0.max(now.0 + 1_000).min(day_end);
            clock.advance(next - now.0);
        }
        peak
    }

    let without = peak_hour(false).await;
    let with = peak_hour(true).await;
    println!("busiest hour: {without} points without the warm-up, {with} with it");
    assert!(
        with <= LIMIT * 30 / 100,
        "{with} points in the busiest hour is over 30% of {LIMIT}"
    );
    assert!(
        with - without.min(with) <= LIMIT / 10,
        "the warm-up added {} points to the busiest hour: over 10% of {LIMIT}",
        with - without.min(with)
    );
}
