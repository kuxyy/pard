//! Proof against the real GitHub (milestone 3, slice 6; ADR-0011 decision 7): with the Project's
//! "Auto-add to project" workflow turned on by hand for `kuxyy/pard` (filter `is:issue`), who
//! shows as the creator of the item GitHub's automation adds, how soon it shows, and what the
//! REST items read (the one pard's Project items Reader makes) says about it.
//!
//! On the test Project "teste marco 0": reads the workflows, creates one test issue in
//! `kuxyy/pard`, polls the Project's items (REST, as the Reader reads them) every 2 s for up to
//! 60 s until the issue's item shows, prints its `creator`, `created_at` and whether the issue
//! content carries `parent_issue_url`, reads the same item's `creator` through GraphQL, then
//! removes the item (`deleteProjectV2Item`) and deletes the issue (`deleteIssue`), even when a
//! step fails. The workflows are read again at the end: nothing here edits them, so their
//! `updatedAt` must not move.
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with repo and project> cargo run -p engine --example auto_add
//! For a quick check, `gh auth token` gives one.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

const OWNER: &str = "kuxyy";
const REPO: &str = "pard";
const PROJECT_NUMBER: u64 = 1;
const POLL_EVERY: Duration = Duration::from_secs(2);
const POLL_FOR: Duration = Duration::from_secs(60);

type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let gh = Client::new(token);
    let setup = gh
        .graphql(
            "query($owner: String!, $repo: String!, $number: Int!) {
              user(login: $owner) { projectV2(number: $number) { id title } }
              repository(owner: $owner, name: $repo) { id }
            }",
            json!({ "owner": OWNER, "repo": REPO, "number": PROJECT_NUMBER }),
        )
        .await?;
    let project_id = text(&setup, &["user", "projectV2", "id"])?;
    let repo_id = text(&setup, &["repository", "id"])?;
    let before = workflows(&gh, &project_id).await?;
    println!("workflows before:");
    print_workflows(&before);

    let created = gh
        .graphql(
            "mutation($repo: ID!) {
              createIssue(input: { repositoryId: $repo, title: \"pard auto-add proof (delete me)\",
                                   body: \"Created by scripts/proof/auto_add.rs; deleted at the end.\" }) {
                issue { id number createdAt }
              }
            }",
            json!({ "repo": repo_id }),
        )
        .await?;
    let issue = &created["createIssue"]["issue"];
    let issue_id = text(issue, &["id"])?;
    let number = issue["number"].as_u64().unwrap_or_default();
    println!();
    println!(
        "created #{number} ({issue_id}) at {}",
        text(issue, &["createdAt"])?
    );
    #[expect(
        clippy::disallowed_methods,
        reason = "proof script measures how long GitHub's automation takes, in real time"
    )]
    let sent = Instant::now();

    let result = watch(&gh, &issue_id, sent).await;
    if let Err(error) = &result {
        println!("watching failed: {error}");
    }

    // Undo: the item (if GitHub added it), then the issue.
    let item = gh
        .graphql(
            "query($id: ID!) { node(id: $id) { ... on Issue { projectItems(first: 20) { nodes { id project { id } } } } } }",
            json!({ "id": issue_id }),
        )
        .await?;
    let items = item["node"]["projectItems"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for node in items {
        if node["project"]["id"].as_str() == Some(project_id.as_str()) {
            let item_id = text(&node, &["id"])?;
            gh.graphql(
                "mutation($project: ID!, $item: ID!) { deleteProjectV2Item(input: { projectId: $project, itemId: $item }) { deletedItemId } }",
                json!({ "project": project_id, "item": item_id }),
            )
            .await?;
            println!("removed item {item_id}");
        }
    }
    gh.graphql(
        "mutation($id: ID!) { deleteIssue(input: { issueId: $id }) { clientMutationId } }",
        json!({ "id": issue_id }),
    )
    .await?;
    println!("deleted #{number}");

    let after = workflows(&gh, &project_id).await?;
    println!();
    println!("workflows after:");
    print_workflows(&after);
    println!("workflows unchanged by the proof: {}", before == after);
    result
}

/// Polls the Project's REST items until the issue's item shows, and prints what pard would see.
async fn watch(gh: &Client, issue_id: &str, sent: Instant) -> Result<(), Error> {
    while sent.elapsed() < POLL_FOR {
        tokio::time::sleep(POLL_EVERY).await;
        let items = gh
            .rest(&format!(
                "users/{OWNER}/projectsV2/{PROJECT_NUMBER}/items?per_page=100"
            ))
            .await?;
        let Some(item) = items.as_array().and_then(|all| {
            all.iter()
                .find(|i| i["content"]["node_id"].as_str() == Some(issue_id))
        }) else {
            println!(
                "{:>4.1} s: not in the Project yet",
                sent.elapsed().as_secs_f32()
            );
            continue;
        };
        println!("{:>4.1} s: in the Project", sent.elapsed().as_secs_f32());
        println!("  REST item keys: {:?}", keys(item));
        println!("  REST creator: {}", item["creator"]);
        println!("  REST created_at: {}", item["created_at"]);
        println!("  REST updated_at: {}", item["updated_at"]);
        println!(
            "  REST content has parent_issue_url: {} ({})",
            item["content"].get("parent_issue_url").is_some(),
            item["content"]["parent_issue_url"]
        );
        let item_id = text(item, &["node_id"])?;
        let gql = gh
            .graphql(
                "query($id: ID!) { node(id: $id) { ... on ProjectV2Item {
                    createdAt creator { login __typename }
                    fieldValueByName(name: \"Status\") { ... on ProjectV2ItemFieldSingleSelectValue { name } }
                } } }",
                json!({ "id": item_id }),
            )
            .await?;
        println!("  GraphQL item: {}", gql["node"]);
        return Ok(());
    }
    Err(format!("the item never showed in {} s", POLL_FOR.as_secs()).into())
}

async fn workflows(gh: &Client, project_id: &str) -> Result<Vec<Value>, Error> {
    let data = gh
        .graphql(
            "query($id: ID!) { node(id: $id) { ... on ProjectV2 {
                workflows(first: 20) { nodes { name number enabled createdAt updatedAt } }
            } } }",
            json!({ "id": project_id }),
        )
        .await?;
    Ok(data["node"]["workflows"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default())
}

fn print_workflows(workflows: &[Value]) {
    for w in workflows {
        println!(
            "  {:<32} enabled {:<5} created {} updated {}",
            w["name"].as_str().unwrap_or_default(),
            w["enabled"],
            w["createdAt"].as_str().unwrap_or_default(),
            w["updatedAt"].as_str().unwrap_or_default()
        );
    }
}

fn keys(value: &Value) -> Vec<String> {
    value
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

fn text(value: &Value, path: &[&str]) -> Result<String, Error> {
    let mut at = value;
    for key in path {
        at = &at[*key];
    }
    at.as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("missing {}", path.join(".")).into())
}

struct Client {
    http: reqwest::Client,
    token: String,
}

impl Client {
    fn new(token: String) -> Client {
        Client {
            http: reqwest::Client::new(),
            token,
        }
    }

    async fn graphql(&self, query: &str, variables: Value) -> Result<Value, Error> {
        let body: Value = self
            .http
            .post("https://api.github.com/graphql")
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await?
            .json()
            .await?;
        if let Some(errors) = body.get("errors") {
            return Err(format!("GraphQL errors: {errors}").into());
        }
        Ok(body["data"].clone())
    }

    async fn rest(&self, path: &str) -> Result<Value, Error> {
        Ok(self
            .http
            .get(format!("https://api.github.com/{path}"))
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
}
