//! Proof against the real GitHub (ADR-0011 decision 9): what does a new Project's default view
//! look like through `ProjectV2.views`, and does `updateProjectV2(input: { projectId, readme })`
//! set a `readme` that reads back?
//!
//! Creates a throwaway Project linked to `kuxyy/pard`, reads its views, readme and short
//! description with the fields pard's layout query asks (and the query's cost), sets a readme,
//! reads it back, then clears it and reads again. Deletes the throwaway Project at the end, even
//! when a step fails.
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with repo and project> cargo run -p engine --example project_views

use serde_json::{Value, json};

const OWNER: &str = "kuxyy";
const REPO: &str = "pard";
const THROWAWAY_TITLE: &str = "pard api proof (delete me)";
const README: &str = "# Overview\n\nWritten by `scripts/proof/project_views.rs`.";

/// The same fields as `PROJECT_QUERY` in `crates/engine/src/github/real.rs`.
const READ: &str = "query($id: ID!) {
  node(id: $id) {
    ... on ProjectV2 {
      readme
      shortDescription
      views(first: 20) {
        nodes {
          id number name layout filter
          groupByFields(first: 5) { nodes { ... on ProjectV2FieldCommon { name } } }
          verticalGroupByFields(first: 5) { nodes { ... on ProjectV2FieldCommon { name } } }
          sortByFields(first: 5) {
            nodes { direction field { ... on ProjectV2FieldCommon { name } } }
          }
        }
      }
    }
  }
  rateLimit { cost }
}";

type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let gh = Client::new(token);
    let setup = gh
        .graphql(
            "query($owner: String!, $repo: String!) {
              viewer { id }
              repository(owner: $owner, name: $repo) { id }
            }",
            json!({ "owner": OWNER, "repo": REPO }),
        )
        .await?;
    let created = gh
        .graphql(
            "mutation($ownerId: ID!, $title: String!, $repositoryId: ID!) {
              createProjectV2(input: { ownerId: $ownerId, title: $title, repositoryId: $repositoryId }) {
                projectV2 { id }
              }
            }",
            json!({
                "ownerId": text(&setup, &["viewer", "id"])?,
                "title": THROWAWAY_TITLE,
                "repositoryId": text(&setup, &["repository", "id"])?,
            }),
        )
        .await?;
    let project_id = text(&created, &["createProjectV2", "projectV2", "id"])?;
    println!("created {project_id}");
    let result = run(&gh, &project_id).await;
    let deleted = gh
        .graphql(
            "mutation($id: ID!) { deleteProjectV2(input: { projectId: $id }) { projectV2 { id } } }",
            json!({ "id": project_id }),
        )
        .await;
    println!("deleted the throwaway Project: {}", deleted.is_ok());
    result
}

async fn run(gh: &Client, project_id: &str) -> Result<(), Error> {
    read(gh, project_id, "at creation").await?;
    for (readme, what) in [
        (README, "after setting the readme"),
        ("", "after clearing it"),
    ] {
        let written = gh
            .graphql(
                "mutation($project: ID!, $readme: String!) {
                  updateProjectV2(input: { projectId: $project, readme: $readme }) {
                    projectV2 { readme }
                  }
                }",
                json!({ "project": project_id, "readme": readme }),
            )
            .await?;
        println!(
            "updateProjectV2 answered readme: {}",
            written["updateProjectV2"]["projectV2"]["readme"]
        );
        read(gh, project_id, what).await?;
    }
    Ok(())
}

async fn read(gh: &Client, project_id: &str, when: &str) -> Result<(), Error> {
    let data = gh.graphql(READ, json!({ "id": project_id })).await?;
    let project = &data["node"];
    println!();
    println!("== {when} (cost {}) ==", data["rateLimit"]["cost"]);
    println!("readme: {}", project["readme"]);
    println!("shortDescription: {}", project["shortDescription"]);
    println!("views: {:#}", project["views"]["nodes"]);
    Ok(())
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
}
