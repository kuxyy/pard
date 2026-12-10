//! Proof against the real GitHub, read-only: the real adapter's `viewer` and `list_issues`.
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with the repo scope> cargo run -p engine --example read_issues
//! For a quick check, `gh auth token` gives one.

use engine::github::real::RealGithub;
use engine::github::{Conditional, Github, GithubError, IssuesQuery};
use engine::model::RepoRef;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let github = RealGithub::new(token);

    let viewer = github.viewer().await?;
    println!("viewer: {} (cost {:?})", viewer.value.login, viewer.usage);

    let repo = RepoRef {
        owner: "kuxyy".into(),
        name: "pard".into(),
    };
    let query = |etag: Option<String>| IssuesQuery {
        repo: repo.clone(),
        since: None,
        page: 1,
        etag,
    };
    let first = github.list_issues(query(None)).await?;
    let Conditional::Modified { value, etag } = first.value else {
        return Err("the first read answered 304".into());
    };
    println!(
        "issues: {} (numbers {:?}), next page: {}, ETag: {}, cost {:?}",
        value.issues.len(),
        value.issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        value.has_next,
        etag.is_some(),
        first.usage
    );

    let again = github.list_issues(query(etag)).await?;
    println!(
        "same read with the ETag: {}, cost {:?}",
        if again.value == Conditional::NotModified {
            "304"
        } else {
            "200"
        },
        again.usage
    );

    let missing = github
        .list_issues(IssuesQuery {
            repo: RepoRef {
                owner: "kuxyy".into(),
                name: "no-such-repository-here".into(),
            },
            since: None,
            page: 1,
            etag: None,
        })
        .await;
    println!(
        "missing repository: {}",
        match missing {
            Err(GithubError::NotFound(what)) => format!("NotFound({what})"),
            other => format!("{other:?}"),
        }
    );
    Ok(())
}
