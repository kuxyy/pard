//! Proof against the real GitHub: can one cheap call tell whether anything in a Project changed,
//! so a Project whose items span several pages does not cost every page on every read?
//!
//! For each change, after it: does GraphQL `ProjectV2.updatedAt` move? Does REST
//! `GET users/{u}/projectsV2/{n}` (the Project, not its items) answer another `updated_at` and
//! another `ETag`, so the old `ETag` gets a `200`? And while nothing changes, is its `304` free?
//!
//! Changes tried: adding an item, setting a field on it, editing its issue's title, then body,
//! closing and reopening its issue, and removing an item.
//!
//! Creates one throwaway Project linked to `kuxyy/pard`, deletes its built-in workflows first (so
//! no workflow writes a field on its own: an add or a close then changes only what the step
//! changes), touches only test issues #1 and #2 (title and body put back, #2 reopened), never
//! sets Status to Done, and deletes the throwaway Project at the end, even when a step fails.
//!
//! The adapter's own probe (`RealGithub::probe_project`, the call pard's Project items Reader
//! makes) is asked too, before the changes and after them.
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=$(gh auth token) cargo run -p engine --example project_probe

use std::time::Duration;

use engine::github::real::RealGithub;
use engine::github::{Conditional, Github};
use serde_json::{Value, json};

const OWNER: &str = "kuxyy";
const REPO: &str = "pard";
const THROWAWAY_TITLE: &str = "pard probe proof (delete me)";
/// How long to wait for `updatedAt` to move after a change (an issue edit moves its item about a
/// second later, api-proof.md › Issue writes).
const WATCH_FOR: Duration = Duration::from_secs(16);
const POLL_EVERY: Duration = Duration::from_secs(2);

type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let gh = Client::new(token);
    let setup = gh
        .graphql(
            "query($owner: String!, $repo: String!) {
              viewer { id }
              repository(owner: $owner, name: $repo) {
                id
                i1: issue(number: 1) { id title body state }
                i2: issue(number: 2) { id title body state }
              }
            }",
            json!({ "owner": OWNER, "repo": REPO }),
        )
        .await?;
    let viewer_id = text(&setup, &["viewer", "id"])?;
    let repo_id = text(&setup, &["repository", "id"])?;
    let one = Issue::from(&setup["repository"]["i1"])?;
    let two = Issue::from(&setup["repository"]["i2"])?;
    if two.state != "OPEN" {
        return Err("test issue #2 must be open: the proof closes and reopens it".into());
    }

    let created = gh
        .graphql(
            "mutation($owner: ID!, $repo: ID!, $title: String!) {
              createProjectV2(input: { ownerId: $owner, repositoryId: $repo, title: $title }) {
                projectV2 { id number
                  fields(first: 30) { nodes { ... on ProjectV2SingleSelectField { id name options { id name } } } }
                  workflows(first: 20) { nodes { id name } }
                }
              }
            }",
            json!({ "owner": viewer_id, "repo": repo_id, "title": THROWAWAY_TITLE }),
        )
        .await?;
    let project = created["createProjectV2"]["projectV2"].clone();
    let project_id = text(&project, &["id"])?;
    let number = project["number"].as_u64().ok_or("no Project number")?;
    println!("created throwaway Project #{number} ({project_id})");

    let result = run(&gh, &project, &project_id, number, &one, &two).await;
    if let Err(error) = &result {
        println!("proof failed: {error}");
    }

    // Undo, whatever happened: #1's texts, #2 open, then the Project (its items go with it).
    let restored = gh
        .graphql(
            "mutation($one: ID!, $title: String!, $body: String!, $two: ID!) {
              updateIssue(input: { id: $one, title: $title, body: $body }) { issue { title } }
              reopenIssue(input: { issueId: $two }) { issue { state } }
            }",
            json!({ "one": one.id, "title": one.title, "body": one.body, "two": two.id }),
        )
        .await;
    println!("restored #1 and reopened #2: {}", restored.is_ok());
    let deleted = gh
        .graphql(
            "mutation($id: ID!) { deleteProjectV2(input: { projectId: $id }) { projectV2 { id } } }",
            json!({ "id": project_id }),
        )
        .await;
    println!("deleted throwaway Project: {}", deleted.is_ok());
    let check = gh
        .graphql(
            "query($owner: String!, $repo: String!) {
              viewer { projectsV2(first: 50) { nodes { id } } }
              repository(owner: $owner, name: $repo) {
                i1: issue(number: 1) { id title body state }
                i2: issue(number: 2) { id title body state }
              }
            }",
            json!({ "owner": OWNER, "repo": REPO }),
        )
        .await?;
    let still_there = check["viewer"]["projectsV2"]["nodes"]
        .as_array()
        .is_some_and(|n| n.iter().any(|p| p["id"].as_str() == Some(&project_id)));
    let one_after = Issue::from(&check["repository"]["i1"])?;
    let two_after = Issue::from(&check["repository"]["i2"])?;
    println!("throwaway Project still present: {still_there}");
    println!(
        "#1 as before: {}; #2 as before: {}",
        one_after == one,
        two_after == two
    );
    result?;
    restored?;
    deleted?;
    if still_there || one_after != one || two_after != two {
        return Err("cleanup did not put everything back".into());
    }
    Ok(())
}

async fn run(
    gh: &Client,
    project: &Value,
    project_id: &str,
    number: u64,
    one: &Issue,
    two: &Issue,
) -> Result<(), Error> {
    // No workflow may write on its own: "Item added to project" would set Status after an add,
    // "Item closed" would set Done after a close (and "Auto-close issue" would close on Done).
    for workflow in project["workflows"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        gh.graphql(
            "mutation($id: ID!) { deleteProjectV2Workflow(input: { workflowId: $id }) { deletedWorkflowId } }",
            json!({ "id": text(&workflow, &["id"])? }),
        )
        .await?;
        println!("deleted workflow {}", workflow["name"]);
    }
    let status = project["fields"]["nodes"]
        .as_array()
        .and_then(|f| f.iter().find(|f| f["name"].as_str() == Some("Status")))
        .ok_or("no Status field")?;
    let in_progress = status["options"]
        .as_array()
        .and_then(|o| o.iter().find(|o| o["name"].as_str() == Some("In Progress")))
        .ok_or("no In Progress option")?;
    let path = format!("users/{OWNER}/projectsV2/{number}");

    // Let the deletions settle, then take the starting point.
    tokio::time::sleep(Duration::from_secs(4)).await;
    let mut probe = Probe::read(gh, project_id, &path).await?;
    let adapter = RealGithub::new(gh.token.clone());
    let first = adapter.probe_project(project_id.to_string(), None).await?;
    let Conditional::Modified {
        etag: Some(adapter_etag),
        ..
    } = first.value
    else {
        return Err("the adapter's probe gave no ETag".into());
    };
    let again = adapter
        .probe_project(project_id.to_string(), Some(adapter_etag.clone()))
        .await?;
    println!(
        "adapter probe: first {:?} (ETag {adapter_etag}), again with it {:?} ({:?})",
        first.usage, again.value, again.usage
    );
    println!("\nstart: {probe}");

    // While nothing changes: is the ETag steady, and is its 304 free?
    let before = gh.core_used().await?;
    let mut idle = Vec::new();
    for _ in 0..3 {
        idle.push(gh.rest_status(&path, Some(&probe.etag)).await?);
    }
    let after_304s = gh.core_used().await?;
    gh.rest_status(&path, None).await?;
    let after_200 = gh.core_used().await?;
    println!(
        "unchanged: 3 conditional GETs answered {idle:?}, core used {before} -> {after_304s}; one GET without If-None-Match: {after_304s} -> {after_200}"
    );

    let mut table = Vec::new();
    let mut step = async |name: &str, query: &str, variables: Value| -> Result<Value, Error> {
        let answer = gh.graphql(query, variables).await?;
        let (next, line) = watch(gh, project_id, &path, &probe).await?;
        println!("{name}: {line}");
        table.push(format!("| {name} | {line} |"));
        probe = next;
        Ok(answer)
    };

    let add = "mutation($p: ID!, $c: ID!) { addProjectV2ItemById(input: { projectId: $p, contentId: $c }) { item { id } } }";
    // The item ids come from the adds' answers: the Project's item list may lag behind them.
    let added = step("add #1", add, json!({ "p": project_id, "c": one.id })).await?;
    let item_one = text(&added, &["addProjectV2ItemById", "item", "id"])?;
    let added = step("add #2", add, json!({ "p": project_id, "c": two.id })).await?;
    let item_two = text(&added, &["addProjectV2ItemById", "item", "id"])?;
    step(
        "set Status on #1's item (In Progress)",
        "mutation($p: ID!, $i: ID!, $f: ID!, $o: String!) {
          updateProjectV2ItemFieldValue(input: { projectId: $p, itemId: $i, fieldId: $f, value: { singleSelectOptionId: $o } }) { projectV2Item { id } }
        }",
        json!({ "p": project_id, "i": item_one, "f": text(status, &["id"])?, "o": text(in_progress, &["id"])? }),
    )
    .await?;
    let edit = "mutation($id: ID!, $title: String, $body: String) { updateIssue(input: { id: $id, title: $title, body: $body }) { issue { id } } }";
    step(
        "edit #1's title",
        edit,
        json!({ "id": one.id, "title": format!("{} (probe)", one.title) }),
    )
    .await?;
    step(
        "put #1's title back",
        edit,
        json!({ "id": one.id, "title": one.title }),
    )
    .await?;
    step(
        "edit #1's body",
        edit,
        json!({ "id": one.id, "body": format!("{}\n\n(probe)", one.body) }),
    )
    .await?;
    step(
        "put #1's body back",
        edit,
        json!({ "id": one.id, "body": one.body }),
    )
    .await?;
    step(
        "close #2",
        "mutation($id: ID!) { closeIssue(input: { issueId: $id }) { issue { state } } }",
        json!({ "id": two.id }),
    )
    .await?;
    step(
        "reopen #2",
        "mutation($id: ID!) { reopenIssue(input: { issueId: $id }) { issue { state } } }",
        json!({ "id": two.id }),
    )
    .await?;
    step(
        "remove #2's item",
        "mutation($p: ID!, $i: ID!) { deleteProjectV2Item(input: { projectId: $p, itemId: $i }) { deletedItemId } }",
        json!({ "p": project_id, "i": item_two }),
    )
    .await?;
    let after = adapter
        .probe_project(project_id.to_string(), Some(adapter_etag))
        .await?;
    println!(
        "adapter probe after the changes, with its first ETag: {} ({:?})",
        match after.value {
            Conditional::NotModified => "304".to_string(),
            Conditional::Modified { etag, .. } => format!("200, ETag {etag:?}"),
        },
        after.usage
    );
    println!("\n| Change | After it |\n|---|---|");
    for line in &table {
        println!("{line}");
    }
    Ok(())
}

/// Polls until `updatedAt` moves or [`WATCH_FOR`] passes, then asks REST with the old `ETag`.
async fn watch(
    gh: &Client,
    project_id: &str,
    path: &str,
    before: &Probe,
) -> Result<(Probe, String), Error> {
    let mut waited = Duration::ZERO;
    let mut graphql = graphql_updated_at(gh, project_id).await?;
    while graphql == before.graphql && waited < WATCH_FOR {
        tokio::time::sleep(POLL_EVERY).await;
        waited += POLL_EVERY;
        graphql = graphql_updated_at(gh, project_id).await?;
    }
    let conditional = gh.rest_status(path, Some(&before.etag)).await?;
    let after = Probe::read(gh, project_id, path).await?;
    let line = format!(
        "GraphQL updatedAt {} ({} -> {}, seen after {} s); REST updated_at {} -> {}; old ETag answered {conditional}; ETag changed: {}",
        if after.graphql == before.graphql {
            "did not move"
        } else {
            "moved"
        },
        before.graphql,
        after.graphql,
        waited.as_secs(),
        before.rest,
        after.rest,
        after.etag != before.etag
    );
    Ok((after, line))
}

async fn graphql_updated_at(gh: &Client, project_id: &str) -> Result<String, Error> {
    let data = gh
        .graphql(
            "query($id: ID!) { node(id: $id) { ... on ProjectV2 { updatedAt } } }",
            json!({ "id": project_id }),
        )
        .await?;
    text(&data, &["node", "updatedAt"])
}

/// What both probes say now.
struct Probe {
    graphql: String,
    rest: String,
    etag: String,
}

impl Probe {
    async fn read(gh: &Client, project_id: &str, path: &str) -> Result<Probe, Error> {
        let (body, etag) = gh.rest(path).await?;
        Ok(Probe {
            graphql: graphql_updated_at(gh, project_id).await?,
            rest: text(&body, &["updated_at"])?,
            etag: etag.ok_or("no ETag on the Project")?,
        })
    }
}

impl std::fmt::Display for Probe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "GraphQL updatedAt {}, REST updated_at {}, ETag {}",
            self.graphql, self.rest, self.etag
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Issue {
    id: String,
    title: String,
    body: String,
    state: String,
}

impl Issue {
    fn from(value: &Value) -> Result<Issue, Error> {
        Ok(Issue {
            id: value["id"].as_str().unwrap_or_default().to_string(),
            title: text(value, &["title"])?,
            body: value["body"].as_str().unwrap_or_default().to_string(),
            state: text(value, &["state"])?,
        })
    }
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

    fn get(&self, path: &str, etag: Option<&str>) -> reqwest::RequestBuilder {
        let request = self
            .http
            .get(format!("https://api.github.com/{path}"))
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28");
        match etag {
            Some(etag) => request.header("if-none-match", etag),
            None => request,
        }
    }

    async fn rest(&self, path: &str) -> Result<(Value, Option<String>), Error> {
        let answer = self.get(path, None).send().await?.error_for_status()?;
        let etag = answer
            .headers()
            .get("etag")
            .and_then(|e| e.to_str().ok())
            .map(str::to_string);
        Ok((answer.json().await?, etag))
    }

    async fn rest_status(&self, path: &str, etag: Option<&str>) -> Result<u16, Error> {
        Ok(self.get(path, etag).send().await?.status().as_u16())
    }

    /// `core` used so far; `GET /rate_limit` itself is free.
    async fn core_used(&self) -> Result<u64, Error> {
        let (body, _) = self.rest("rate_limit").await?;
        body["resources"]["core"]["used"]
            .as_u64()
            .ok_or_else(|| "no core.used".into())
    }
}
