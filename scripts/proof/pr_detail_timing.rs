//! Proof against the real GitHub, read-only: what opening a pull request costs, one collection at
//! a time against one query for all of them, and what a batched read of several pull requests
//! costs in points and in time (ADR-0004 amendment of 2026-12-17: the warm-up sizes its batches
//! from this). Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with the repo scope> cargo run -p engine --example pr_detail_timing
//! For a quick check, `gh auth token` gives one.

use engine::clock::{Clock, SystemClock};
use engine::github::real::RealGithub;
use engine::github::{Github, PrDetailAllQuery, PrDetailQuery, PullRequestsQuery};
use engine::model::RepoRef;
use engine::prs::PrDetailCollection;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let github = RealGithub::new(token);
    let repo = RepoRef::new("kuxyy", "pard");
    let clock = SystemClock;

    let list = github
        .list_pull_requests(PullRequestsQuery {
            repo: repo.clone(),
            per_page: 30,
            after: None,
        })
        .await?;
    let prs = list.value.prs;
    println!("list of {} pull requests, cost {:?}", prs.len(), list.usage);
    let Some(first) = prs.first() else {
        return Err("no pull request to read".into());
    };
    println!(
        "the list carries the description: {} bytes for #{}",
        first.body.len(),
        first.number
    );

    // Five collections, one after the other: what a click cost.
    let started = clock.now().0;
    let mut points = 0;
    for collection in PrDetailCollection::ALL {
        let page = github
            .read_pr_detail_collection(PrDetailQuery {
                pr_id: first.node_id.clone(),
                repo: repo.clone(),
                pr_number: first.number,
                collection,
                after: None,
            })
            .await?;
        points += page.usage.graphql_points;
    }
    println!(
        "five collections one by one: {points} points, {} ms",
        clock.now().0 - started
    );

    // The same, in one query.
    let started = clock.now().0;
    let all = github
        .read_pr_detail_all(PrDetailAllQuery {
            pr_id: first.node_id.clone(),
            repo: repo.clone(),
            pr_number: first.number,
        })
        .await?;
    println!(
        "all collections in one query: {:?}, {} ms",
        all.usage,
        clock.now().0 - started
    );

    // Batches of growing size.
    for size in [1, 5, 10, 20, 30] {
        let queries: Vec<PrDetailAllQuery> = prs
            .iter()
            .take(size)
            .map(|p| PrDetailAllQuery {
                pr_id: p.node_id.clone(),
                repo: repo.clone(),
                pr_number: p.number,
            })
            .collect();
        let asked = queries.len();
        let started = clock.now().0;
        let batch = github.read_pr_details_batch(queries).await?;
        println!(
            "batch of {asked}: {} details back, {:?}, {} ms",
            batch.value.len(),
            batch.usage,
            clock.now().0 - started
        );
    }
    println!("rate limits after the proof: {:?}", github.rate_limits());
    Ok(())
}
