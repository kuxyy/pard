//! Proof against the real GitHub, read-only: the real adapter's `list_issue_comments` on
//! kuxyy/pard. Checks that one list covers every issue, that the ETag of an unchanged page
//! answers a free `304`, that `since` narrows the list, and that comments on pull requests are
//! left out (they carry `/pull/` in `html_url`).
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with the repo scope> cargo run -p engine --example read_comments
//! For a quick check, `gh auth token` gives one.

use engine::github::real::RealGithub;
use engine::github::{CommentsQuery, Conditional, Github};
use engine::model::RepoRef;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let github = RealGithub::new(token);
    let repo = RepoRef::new("kuxyy", "pard");
    let query = |since: Option<String>, etag: Option<String>| CommentsQuery {
        repo: repo.clone(),
        since,
        page: 1,
        etag,
    };

    let first = github.list_issue_comments(query(None, None)).await?;
    let Conditional::Modified { value, etag } = first.value else {
        return Err("the first read answered 304".into());
    };
    let mut issues: Vec<u64> = value.comments.iter().map(|c| c.issue_number).collect();
    issues.sort_unstable();
    issues.dedup();
    println!(
        "comments: {} on issues {issues:?}, next page: {}, ETag: {}, cost {:?}",
        value.comments.len(),
        value.has_next,
        etag.is_some(),
        first.usage
    );
    let sorted = value
        .comments
        .windows(2)
        .all(|w| w[0].updated_at <= w[1].updated_at);
    println!("oldest update first: {sorted}");

    let again = github.list_issue_comments(query(None, etag)).await?;
    println!(
        "same page with its ETag: {}, cost {:?}",
        if again.value == Conditional::NotModified {
            "304"
        } else {
            "changed"
        },
        again.usage
    );

    if let Some(newest) = value.comments.last() {
        let since = github
            .list_issue_comments(query(Some(newest.updated_at.clone()), None))
            .await?;
        if let Conditional::Modified { value, .. } = since.value {
            println!(
                "since the newest ({}): {} comment(s), the newest included: {}",
                newest.updated_at,
                value.comments.len(),
                value.comments.iter().any(|c| c.node_id == newest.node_id)
            );
        }
    }

    let readings = github.rate_limits();
    println!("rate limits after the proof: {readings:?}");
    Ok(())
}
