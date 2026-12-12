//! Proof against the real GitHub, read-only: the real adapter's `viewer`, `list_issues`,
//! `list_issue_links` and `list_project_items` (on the test Project).
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with the repo scope> cargo run -p engine --example read_issues
//! For a quick check, `gh auth token` gives one.

use engine::github::real::RealGithub;
use engine::github::{
    Conditional, Github, GithubError, IssuesQuery, LinksQuery, ProjectItemsQuery,
};
use engine::model::RepoRef;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let github = RealGithub::new(token);

    let viewer = github.viewer().await?;
    println!("viewer: {} (cost {:?})", viewer.value.login, viewer.usage);

    let available = github.list_available(None).await?;
    println!(
        "available: {} repositories on the first page (next page: {}), projects {:?}, cost {:?}",
        available.value.repos.len(),
        available.value.end_cursor.is_some(),
        available
            .value
            .projects
            .iter()
            .map(|p| format!("{}/{}", p.owner, p.title))
            .collect::<Vec<_>>(),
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

    let links = github
        .list_issue_links(LinksQuery {
            repo: repo.clone(),
            after: None,
        })
        .await?;
    for issue in &links.value.issues {
        println!(
            "links of {}: sub-issues {:?}, blocked by {:?}",
            issue.node_id, issue.sub_issues, issue.blocked_by
        );
    }
    println!(
        "links page: next {}, cost {:?}",
        links.value.end_cursor.is_some(),
        links.usage
    );
    let missing_links = github
        .list_issue_links(LinksQuery {
            repo: RepoRef {
                owner: "kuxyy".into(),
                name: "no-such-repository-here".into(),
            },
            after: None,
        })
        .await;
    println!("missing repository, links: {:?}", missing_links.err());

    let project_id =
        std::env::var("PARD_TEST_PROJECT_ID").map_err(|_| "set PARD_TEST_PROJECT_ID")?;
    let project = |day: Option<&str>, etag: Option<String>| ProjectItemsQuery {
        project_id: project_id.clone(),
        updated_since_day: day.map(str::to_string),
        after: None,
        etag,
    };
    let items = github.list_project_items(project(None, None)).await?;
    let Conditional::Modified { value, etag } = items.value else {
        return Err("the first Project read answered 304".into());
    };
    for item in &value.items {
        println!(
            "item {} of {:?}, updated {}: {:?}",
            item.node_id, item.content_id, item.updated_at, item.fields
        );
    }
    println!(
        "items page: next {}, ETag {}, cost {:?} (includes finding the Project)",
        value.end_cursor.is_some(),
        etag.is_some(),
        items.usage
    );
    let again = github.list_project_items(project(None, etag)).await?;
    println!(
        "same Project read with the ETag: {}, cost {:?}",
        if again.value == Conditional::NotModified {
            "304"
        } else {
            "200"
        },
        again.usage
    );
    let future = github
        .list_project_items(project(Some("2099-01-01"), None))
        .await?;
    if let Conditional::Modified { value, .. } = future.value {
        println!("items updated since 2099-01-01: {}", value.items.len());
    }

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
