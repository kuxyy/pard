//! Proof against the real GitHub, read-only: the real adapter's `viewer`, `list_issues`,
//! and `list_issue_links_batch`.
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with the repo scope> cargo run -p engine --example read_issues
//! For a quick check, `gh auth token` gives one.

use engine::github::real::RealGithub;
use engine::github::{Conditional, Github, GithubError, IssuesQuery, LinksBatchItem};
use engine::model::RepoRef;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let github = RealGithub::new(token);

    let viewer = github.viewer().await?;
    println!("viewer: {} (cost {:?})", viewer.value.login, viewer.usage);

    let available = github.list_available(None).await?;
    println!(
        "available: {} repositories on the first page (next page: {}), cost {:?}",
        available.value.repos.len(),
        available.value.end_cursor.is_some(),
        available.usage
    );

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

    // One aliased query for a real repository and one that does not exist: the missing one
    // fails alone, and the other still answers.
    let batch = |repo: RepoRef| LinksBatchItem {
        repo,
        first: 100,
        after: None,
    };
    let links = github
        .list_issue_links_batch(vec![
            batch(repo.clone()),
            batch(RepoRef {
                owner: "kuxyy".into(),
                name: "no-such-repository-here".into(),
            }),
        ])
        .await?;
    for (asked, answer) in &links.value {
        match answer {
            Ok(page) => {
                for issue in &page.issues {
                    println!(
                        "links of {}: sub-issues {:?}, blocked by {:?}",
                        issue.node_id, issue.sub_issues, issue.blocked_by
                    );
                }
                println!(
                    "links page of {}: next {}",
                    asked.full_name(),
                    page.end_cursor.is_some()
                );
            }
            Err(error) => println!("missing repository, links: {error:?}"),
        }
    }
    println!("links batch cost {:?}", links.usage);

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
