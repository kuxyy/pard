//! Proof against the real GitHub (milestone 3; owner's question of 2026-12-11): when GitHub's
//! "Item added to project" workflow sets an item's Status, does the field value show
//! `github-project-automation` as its creator, and can it be told apart from a value a person
//! set and from other workflows' values?
//!
//! On the test Project "teste marco 0": reads the workflows, creates one test issue in
//! `kuxyy/pard`, waits up to 60 s for GitHub's "Auto-add to project" to add it (and adds it with
//! `addProjectV2ItemById` if it does not), waits up to 30 s for its Status, then reads the item's
//! field values with their `creator`, `createdAt` and `updatedAt` through GraphQL, and the REST
//! item with its fields. It then sets Status itself to another option (never `Done`: the
//! Project's workflow would close the issue) and reads the value again. At the end it removes
//! the item and deletes the issue, even when a step fails.
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with repo and project> cargo run -p engine --example item_added_status
//! For a quick check, `gh auth token` gives one.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

const OWNER: &str = "kuxyy";
const REPO: &str = "pard";
const PROJECT_NUMBER: u64 = 1;
const POLL_EVERY: Duration = Duration::from_secs(2);
const ADD_WAIT: Duration = Duration::from_secs(60);
const STATUS_WAIT: Duration = Duration::from_secs(30);

type Error = Box<dyn std::error::Error>;

const ITEM_QUERY: &str = "query($id: ID!) { node(id: $id) { ... on ProjectV2Item {
    id createdAt updatedAt creator { login __typename }
    fieldValues(first: 20) { nodes {
      __typename
      ... on ProjectV2ItemFieldSingleSelectValue {
        name optionId createdAt updatedAt creator { login __typename }
        field { ... on ProjectV2FieldCommon { name } }
      }
    } }
} } }";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let gh = Client::new(token);
    let setup = gh
        .graphql(
            "query($owner: String!, $repo: String!, $number: Int!) {
              user(login: $owner) { projectV2(number: $number) { id title
                field(name: \"Status\") { ... on ProjectV2SingleSelectField { id databaseId options { id name } } }
              } }
              repository(owner: $owner, name: $repo) { id }
            }",
            json!({ "owner": OWNER, "repo": REPO, "number": PROJECT_NUMBER }),
        )
        .await?;
    let project = &setup["user"]["projectV2"];
    let project_id = text(project, &["id"])?;
    let repo_id = text(&setup, &["repository", "id"])?;
    println!("Project {} ({project_id})", text(project, &["title"])?);
    println!("workflows:");
    print_workflows(&workflows(&gh, &project_id).await?);

    let created = gh
        .graphql(
            "mutation($repo: ID!) {
              createIssue(input: { repositoryId: $repo, title: \"pard item-added status proof (delete me)\",
                                   body: \"Created by scripts/proof/item_added_status.rs; deleted at the end.\" }) {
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

    let result = observe(&gh, &project_id, project, &issue_id).await;
    if let Err(error) = &result {
        println!("observing failed: {error}");
    }

    // Undo: the item, then the issue.
    let item = gh
        .graphql(
            "query($id: ID!) { node(id: $id) { ... on Issue { projectItems(first: 20) { nodes { id project { id } } } } } }",
            json!({ "id": issue_id }),
        )
        .await?;
    for node in item["node"]["projectItems"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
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
    result
}

async fn observe(
    gh: &Client,
    project_id: &str,
    project: &Value,
    issue_id: &str,
) -> Result<(), Error> {
    #[expect(
        clippy::disallowed_methods,
        reason = "proof script waits for GitHub's automation, in real time"
    )]
    let sent = Instant::now();
    let mut found = None;
    while sent.elapsed() < ADD_WAIT {
        tokio::time::sleep(POLL_EVERY).await;
        let items = gh
            .rest(&format!(
                "users/{OWNER}/projectsV2/{PROJECT_NUMBER}/items?per_page=100"
            ))
            .await?;
        if let Some(item) = items.as_array().and_then(|all| {
            all.iter()
                .find(|i| i["content"]["node_id"].as_str() == Some(issue_id))
        }) {
            println!(
                "{:>4.1} s: added by GitHub's auto-add (REST creator {})",
                sent.elapsed().as_secs_f32(),
                item["creator"]["login"]
            );
            found = Some(text(item, &["node_id"])?);
            break;
        }
    }
    let item_id = match found {
        Some(id) => id,
        None => {
            println!(
                "not added in {} s: adding it through the API",
                ADD_WAIT.as_secs()
            );
            let added = gh
                .graphql(
                    "mutation($project: ID!, $content: ID!) { addProjectV2ItemById(input: { projectId: $project, contentId: $content }) { item { id } } }",
                    json!({ "project": project_id, "content": issue_id }),
                )
                .await?;
            text(&added, &["addProjectV2ItemById", "item", "id"])?
        }
    };

    // Wait for "Item added to project" to set Status.
    #[expect(
        clippy::disallowed_methods,
        reason = "proof script waits for GitHub's automation, in real time"
    )]
    let added_at = Instant::now();
    let mut value = Value::Null;
    while added_at.elapsed() < STATUS_WAIT {
        value = gh.graphql(ITEM_QUERY, json!({ "id": item_id })).await?;
        if status_of(&value).is_some() {
            break;
        }
        tokio::time::sleep(POLL_EVERY).await;
    }
    println!();
    println!(
        "item {item_id}: created {} by {}",
        value["node"]["createdAt"], value["node"]["creator"]
    );
    print_values(&value);
    let database_id = rest_item(gh, &item_id).await?;
    if let Some(id) = database_id {
        let rest = gh
            .rest(&format!(
                "users/{OWNER}/projectsV2/{PROJECT_NUMBER}/items/{id}?fields={}",
                project["field"]["databaseId"]
            ))
            .await?;
        println!("REST item fields: {}", rest["fields"]);
        println!(
            "REST item creator: {}, created_at {}, updated_at {}",
            rest["creator"]["login"], rest["created_at"], rest["updated_at"]
        );
    }

    // A person (this token) sets Status: never Done.
    let current = status_of(&value).map(|(name, _)| name);
    let other = project["field"]["options"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .find(|o| {
            let name = o["name"].as_str().unwrap_or_default();
            name != "Done" && Some(name.to_string()) != current
        })
        .ok_or("no other status option than Done")?;
    gh.graphql(
        "mutation($project: ID!, $item: ID!, $field: ID!, $option: String!) {
          updateProjectV2ItemFieldValue(input: { projectId: $project, itemId: $item, fieldId: $field,
                                                 value: { singleSelectOptionId: $option } }) { projectV2Item { id } }
        }",
        json!({ "project": project_id, "item": item_id, "field": status_field_id(project)?, "option": text(&other, &["id"])? }),
    )
    .await?;
    tokio::time::sleep(POLL_EVERY).await;
    let after = gh.graphql(ITEM_QUERY, json!({ "id": item_id })).await?;
    println!();
    println!("after this token set Status to {}:", other["name"]);
    print_values(&after);
    Ok(())
}

/// The item's database id, from the REST items list, for the single-item read.
async fn rest_item(gh: &Client, item_id: &str) -> Result<Option<u64>, Error> {
    let items = gh
        .rest(&format!(
            "users/{OWNER}/projectsV2/{PROJECT_NUMBER}/items?per_page=100"
        ))
        .await?;
    Ok(items.as_array().and_then(|all| {
        all.iter()
            .find(|i| i["node_id"].as_str() == Some(item_id))
            .and_then(|i| i["id"].as_u64())
    }))
}

fn status_field_id(project: &Value) -> Result<String, Error> {
    text(project, &["field", "id"])
}

/// The item's Status value (name, creator login), once set.
fn status_of(value: &Value) -> Option<(String, String)> {
    value["node"]["fieldValues"]["nodes"]
        .as_array()?
        .iter()
        .find(|v| v["field"]["name"].as_str() == Some("Status"))
        .map(|v| {
            (
                v["name"].as_str().unwrap_or_default().to_string(),
                v["creator"]["login"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            )
        })
}

fn print_values(value: &Value) {
    for v in value["node"]["fieldValues"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        if v["__typename"] == "ProjectV2ItemFieldSingleSelectValue" {
            println!(
                "  {} = {} (option {}): creator {}, createdAt {}, updatedAt {}",
                v["field"]["name"],
                v["name"],
                v["optionId"],
                v["creator"],
                v["createdAt"],
                v["updatedAt"]
            );
        }
    }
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
