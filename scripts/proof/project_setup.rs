//! Proof against the real GitHub: creates a throwaway Project (v2), configures pard's default
//! fields, links and unlinks `kuxyy/pard`, adds a field and an option, adds a test issue and sets
//! all four fields, inspects built-in Project workflows, records `rateLimit { cost }` and response
//! headers, and deletes the throwaway Project at the end (even if an intermediate step fails).
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with repo, project and read:org> cargo run -p engine --example project_setup
//! For a quick check, `gh auth token` gives one.

use serde_json::{Value, json};

const OWNER: &str = "kuxyy";
const REPO: &str = "pard";
const ISSUE_NUMBER: i64 = 1;
const THROWAWAY_TITLE: &str = "pard api proof (delete me)";

type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let gh = Client::new(token);

    // 0. Check token scopes via REST /user (never prints the token).
    gh.print_token_scopes().await?;

    // 1. Fetch viewer ID, repository ID, and test issue #1 ID.
    let setup = gh
        .graphql(
            "setup_lookup",
            "query($owner: String!, $repo: String!, $number: Int!) {
              viewer { id login }
              repository(owner: $owner, name: $repo) {
                id nameWithOwner
                issue(number: $number) { id number title state }
              }
              rateLimit { cost remaining limit resetAt }
            }",
            json!({ "owner": OWNER, "repo": REPO, "number": ISSUE_NUMBER }),
        )
        .await?;
    let viewer_id = required_str(&setup, &["viewer", "id"])?;
    let viewer_login = required_str(&setup, &["viewer", "login"])?;
    let repo_id = required_str(&setup, &["repository", "id"])?;
    let issue_id = required_str(&setup, &["repository", "issue", "id"])?;
    println!(
        "viewer: {viewer_login} ({viewer_id}), repo: {OWNER}/{REPO} ({repo_id}), issue #{ISSUE_NUMBER}: {issue_id}"
    );

    // 2. Create the single throwaway Project. Everything after this runs inside `run_on_project`
    //    so `deleteProjectV2` always executes as cleanup.
    let created = gh
        .graphql(
            "createProjectV2",
            "mutation($ownerId: ID!, $title: String!) {
              createProjectV2(input: { ownerId: $ownerId, title: $title }) {
                projectV2 {
                  id number title url
                  fields(first: 20) {
                    nodes {
                      __typename
                      ... on ProjectV2FieldCommon { id name dataType }
                      ... on ProjectV2SingleSelectField {
                        id name
                        options { id name color description }
                      }
                    }
                  }
                  workflows(first: 20) {
                    nodes { id name number enabled createdAt updatedAt }
                  }
                }
              }
            }",
            json!({ "ownerId": viewer_id, "title": THROWAWAY_TITLE }),
        )
        .await?;
    let project = &created["createProjectV2"]["projectV2"];
    let project_id = required_str(project, &["id"])?;
    let project_number = project["number"].as_i64().unwrap_or_default();
    println!(
        "created Project #{project_number} ({project_id}): {}",
        project["url"].as_str().unwrap_or_default()
    );
    println!("default fields: {}", project["fields"]["nodes"]);
    println!("default workflows: {}", project["workflows"]["nodes"]);

    let run_result = run_on_project(&gh, &project_id, project, &repo_id, &issue_id).await;

    // Always delete the throwaway Project.
    let delete_result = gh
        .graphql(
            "deleteProjectV2",
            "mutation($projectId: ID!) {
              deleteProjectV2(input: { projectId: $projectId }) {
                projectV2 { id number title }
              }
            }",
            json!({ "projectId": project_id }),
        )
        .await;
    match &delete_result {
        Ok(data) => println!("deleted Project: {}", data["deleteProjectV2"]["projectV2"]),
        Err(e) => eprintln!("CLEANUP FAILED deleting Project {project_id}: {e}"),
    }

    // Verify the throwaway Project is gone.
    let remaining = gh
        .graphql(
            "verify_cleanup",
            "query {
              viewer { projectsV2(first: 20) { nodes { id number title } } }
              rateLimit { cost remaining limit resetAt }
            }",
            json!({}),
        )
        .await?;
    let still_present = remaining["viewer"]["projectsV2"]["nodes"]
        .as_array()
        .is_some_and(|nodes| nodes.iter().any(|n| n["id"].as_str() == Some(&project_id)));
    println!(
        "throwaway Project still present after delete: {still_present}; remaining projects: {}",
        remaining["viewer"]["projectsV2"]["nodes"]
    );

    run_result?;
    delete_result?;
    if still_present {
        return Err("throwaway Project still present after deleteProjectV2".into());
    }
    Ok(())
}

async fn run_on_project(
    gh: &Client,
    project_id: &str,
    created_project: &Value,
    repo_id: &str,
    issue_id: &str,
) -> Result<(), Error> {
    // Q1a: Replace options on the built-in Status field.
    let status_field_id = created_project["fields"]["nodes"]
        .as_array()
        .and_then(|nodes| {
            nodes
                .iter()
                .find(|n| n["name"].as_str() == Some("Status"))
                .and_then(|n| n["id"].as_str())
        })
        .ok_or("built-in Status field not found on newly created Project")?
        .to_string();

    let status_updated = gh
        .graphql(
            "updateProjectV2Field(Status)",
            "mutation($fieldId: ID!, $options: [ProjectV2SingleSelectFieldOptionInput!]!) {
              updateProjectV2Field(input: { fieldId: $fieldId, singleSelectOptions: $options }) {
                projectV2Field {
                  __typename
                  ... on ProjectV2SingleSelectField {
                    id name
                    options { id name color description }
                  }
                }
              }
            }",
            json!({
                "fieldId": status_field_id,
                "options": [
                    { "name": "Backlog",     "color": "GRAY",   "description": "" },
                    { "name": "Todo",        "color": "GRAY",   "description": "" },
                    { "name": "In progress", "color": "YELLOW", "description": "" },
                    { "name": "In review",   "color": "BLUE",   "description": "" },
                    { "name": "Done",        "color": "GREEN",  "description": "" },
                    { "name": "Canceled",    "color": "RED",    "description": "" },
                ]
            }),
        )
        .await?;
    let status_field = &status_updated["updateProjectV2Field"]["projectV2Field"];
    println!("Status field after update: {status_field}");
    let in_progress_option_id = find_option_id(status_field, "In progress")?;

    // Q1b: Create single-select Priority field.
    let priority_created = gh
        .graphql(
            "createProjectV2Field(Priority)",
            "mutation($projectId: ID!, $options: [ProjectV2SingleSelectFieldOptionInput!]!) {
              createProjectV2Field(input: {
                projectId: $projectId,
                dataType: SINGLE_SELECT,
                name: \"Priority\",
                singleSelectOptions: $options
              }) {
                projectV2Field {
                  __typename
                  ... on ProjectV2SingleSelectField {
                    id name
                    options { id name color description }
                  }
                }
              }
            }",
            json!({
                "projectId": project_id,
                "options": [
                    { "name": "Urgent", "color": "RED",    "description": "" },
                    { "name": "High",   "color": "ORANGE", "description": "" },
                    { "name": "Medium", "color": "YELLOW", "description": "" },
                    { "name": "Low",    "color": "GRAY",   "description": "" },
                ]
            }),
        )
        .await?;
    let priority_field = &priority_created["createProjectV2Field"]["projectV2Field"];
    println!("Priority field created: {priority_field}");
    let priority_field_id = required_str(priority_field, &["id"])?;
    let high_option_id = find_option_id(priority_field, "High")?;

    // Q1c: Create iteration field "Cycle" with 2-week (14-day) iterations.
    let cycle_created = gh
        .graphql(
            "createProjectV2Field(Cycle)",
            "mutation($projectId: ID!, $config: ProjectV2IterationFieldConfigurationInput!) {
              createProjectV2Field(input: {
                projectId: $projectId,
                dataType: ITERATION,
                name: \"Cycle\",
                iterationConfiguration: $config
              }) {
                projectV2Field {
                  __typename
                  ... on ProjectV2IterationField {
                    id name
                    configuration {
                      duration startDay
                      iterations { id title startDate duration }
                    }
                  }
                }
              }
            }",
            json!({
                "projectId": project_id,
                "config": {
                    "startDate": "2026-12-14",
                    "duration": 14,
                    "iterations": [
                        { "title": "Cycle 1", "startDate": "2026-12-14", "duration": 14 },
                        { "title": "Cycle 2", "startDate": "2026-12-28", "duration": 14 },
                    ]
                }
            }),
        )
        .await?;
    let cycle_field = &cycle_created["createProjectV2Field"]["projectV2Field"];
    println!("Cycle field created: {cycle_field}");
    let cycle_field_id = required_str(cycle_field, &["id"])?;
    let cycle_1_id = cycle_field["configuration"]["iterations"][0]["id"]
        .as_str()
        .ok_or("Cycle 1 iteration id not found")?
        .to_string();

    // Q1d: Create number field "Estimate".
    let estimate_created = gh
        .graphql(
            "createProjectV2Field(Estimate)",
            "mutation($projectId: ID!) {
              createProjectV2Field(input: {
                projectId: $projectId,
                dataType: NUMBER,
                name: \"Estimate\"
              }) {
                projectV2Field {
                  __typename
                  ... on ProjectV2Field { id name dataType }
                }
              }
            }",
            json!({ "projectId": project_id }),
        )
        .await?;
    let estimate_field = &estimate_created["createProjectV2Field"]["projectV2Field"];
    println!("Estimate field created: {estimate_field}");
    let estimate_field_id = required_str(estimate_field, &["id"])?;

    // Q2a: Link Project to kuxyy/pard.
    let linked = gh
        .graphql(
            "linkProjectV2ToRepository",
            "mutation($projectId: ID!, $repositoryId: ID!) {
              linkProjectV2ToRepository(input: { projectId: $projectId, repositoryId: $repositoryId }) {
                repository { id nameWithOwner }
              }
            }",
            json!({ "projectId": project_id, "repositoryId": repo_id }),
        )
        .await?;
    println!("linked repository: {}", linked["linkProjectV2ToRepository"]);

    let repos_after_link = gh
        .graphql(
            "query_linked_repos(after_link)",
            "query($projectId: ID!) {
              node(id: $projectId) {
                ... on ProjectV2 { repositories(first: 10) { nodes { id nameWithOwner } } }
              }
              rateLimit { cost remaining limit resetAt }
            }",
            json!({ "projectId": project_id }),
        )
        .await?;
    println!(
        "Project repositories after link: {}",
        repos_after_link["node"]["repositories"]["nodes"]
    );

    // Q4: Add issue #1 to the Project and set Status, Priority, Cycle and Estimate.
    let added_item = gh
        .graphql(
            "addProjectV2ItemById",
            "mutation($projectId: ID!, $contentId: ID!) {
              addProjectV2ItemById(input: { projectId: $projectId, contentId: $contentId }) {
                item { id type updatedAt }
              }
            }",
            json!({ "projectId": project_id, "contentId": issue_id }),
        )
        .await?;
    let item_id = required_str(&added_item, &["addProjectV2ItemById", "item", "id"])?;
    println!(
        "added issue #{ISSUE_NUMBER} as item: {}",
        added_item["addProjectV2ItemById"]["item"]
    );

    let set_field =
        "mutation($projectId: ID!, $itemId: ID!, $fieldId: ID!, $value: ProjectV2FieldValue!) {
      updateProjectV2ItemFieldValue(input: {
        projectId: $projectId,
        itemId: $itemId,
        fieldId: $fieldId,
        value: $value
      }) {
        projectV2Item { id updatedAt }
      }
    }";

    let r_status = gh
        .graphql(
            "updateProjectV2ItemFieldValue(Status)",
            set_field,
            json!({
                "projectId": project_id,
                "itemId": item_id,
                "fieldId": status_field_id,
                "value": { "singleSelectOptionId": in_progress_option_id }
            }),
        )
        .await?;
    println!("set Status: {}", r_status["updateProjectV2ItemFieldValue"]);

    let r_priority = gh
        .graphql(
            "updateProjectV2ItemFieldValue(Priority)",
            set_field,
            json!({
                "projectId": project_id,
                "itemId": item_id,
                "fieldId": priority_field_id,
                "value": { "singleSelectOptionId": high_option_id }
            }),
        )
        .await?;
    println!(
        "set Priority: {}",
        r_priority["updateProjectV2ItemFieldValue"]
    );

    let r_cycle = gh
        .graphql(
            "updateProjectV2ItemFieldValue(Cycle)",
            set_field,
            json!({
                "projectId": project_id,
                "itemId": item_id,
                "fieldId": cycle_field_id,
                "value": { "iterationId": cycle_1_id }
            }),
        )
        .await?;
    println!("set Cycle: {}", r_cycle["updateProjectV2ItemFieldValue"]);

    let r_estimate = gh
        .graphql(
            "updateProjectV2ItemFieldValue(Estimate)",
            set_field,
            json!({
                "projectId": project_id,
                "itemId": item_id,
                "fieldId": estimate_field_id,
                "value": { "number": 3.0 }
            }),
        )
        .await?;
    println!(
        "set Estimate: {}",
        r_estimate["updateProjectV2ItemFieldValue"]
    );

    let item_values = read_item_values(gh, &item_id, "read_item_values(after_set)").await?;
    println!("item field values after set: {item_values}");

    // Q3: Add a field and an option to an existing Project, and check whether passing existing
    //     option IDs preserves the item's existing Priority value.
    let extra_field = gh
        .graphql(
            "createProjectV2Field(Area)",
            "mutation($projectId: ID!) {
              createProjectV2Field(input: {
                projectId: $projectId,
                dataType: TEXT,
                name: \"Area\"
              }) {
                projectV2Field {
                  __typename
                  ... on ProjectV2Field { id name dataType }
                }
              }
            }",
            json!({ "projectId": project_id }),
        )
        .await?;
    println!(
        "added field to existing Project: {}",
        extra_field["createProjectV2Field"]["projectV2Field"]
    );

    let mut priority_options: Vec<Value> = priority_field["options"]
        .as_array()
        .ok_or("Priority options array missing")?
        .iter()
        .map(|o| {
            json!({
                "id": o["id"],
                "name": o["name"],
                "color": o["color"],
                "description": o["description"],
            })
        })
        .collect();
    priority_options.push(json!({
        "name": "None",
        "color": "GRAY",
        "description": ""
    }));
    let priority_updated = gh
        .graphql(
            "updateProjectV2Field(Priority+None)",
            "mutation($fieldId: ID!, $options: [ProjectV2SingleSelectFieldOptionInput!]!) {
              updateProjectV2Field(input: { fieldId: $fieldId, singleSelectOptions: $options }) {
                projectV2Field {
                  __typename
                  ... on ProjectV2SingleSelectField {
                    id name
                    options { id name color description }
                  }
                }
              }
            }",
            json!({ "fieldId": priority_field_id, "options": priority_options }),
        )
        .await?;
    println!(
        "Priority after adding option (with existing ids): {}",
        priority_updated["updateProjectV2Field"]["projectV2Field"]
    );

    let item_values_after =
        read_item_values(gh, &item_id, "read_item_values(after_add_option)").await?;
    println!("item field values after adding Priority option: {item_values_after}");

    // Q2b: Unlink Project from kuxyy/pard.
    let unlinked = gh
        .graphql(
            "unlinkProjectV2FromRepository",
            "mutation($projectId: ID!, $repositoryId: ID!) {
              unlinkProjectV2FromRepository(input: { projectId: $projectId, repositoryId: $repositoryId }) {
                repository { id nameWithOwner }
              }
            }",
            json!({ "projectId": project_id, "repositoryId": repo_id }),
        )
        .await?;
    println!(
        "unlinked repository: {}",
        unlinked["unlinkProjectV2FromRepository"]
    );

    let repos_after_unlink = gh
        .graphql(
            "query_linked_repos(after_unlink)",
            "query($projectId: ID!) {
              node(id: $projectId) {
                ... on ProjectV2 { repositories(first: 10) { nodes { id nameWithOwner } } }
              }
              rateLimit { cost remaining limit resetAt }
            }",
            json!({ "projectId": project_id }),
        )
        .await?;
    println!(
        "Project repositories after unlink: {}",
        repos_after_unlink["node"]["repositories"]["nodes"]
    );

    // Q5: Check schema for any ProjectV2 workflow mutations.
    let schema = gh
        .graphql(
            "introspect_workflow_mutations",
            "query {
              __schema { mutationType { fields { name } } }
              rateLimit { cost remaining limit resetAt }
            }",
            json!({}),
        )
        .await?;
    let workflow_mutations: Vec<&str> = schema["__schema"]["mutationType"]["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f["name"].as_str())
        .filter(|name| name.to_ascii_lowercase().contains("workflow"))
        .collect();
    println!("GraphQL mutations containing 'workflow': {workflow_mutations:?}");

    Ok(())
}

async fn read_item_values(gh: &Client, item_id: &str, label: &str) -> Result<Value, Error> {
    let data = gh
        .graphql(
            label,
            "query($itemId: ID!) {
              node(id: $itemId) {
                ... on ProjectV2Item {
                  id updatedAt
                  fieldValues(first: 20) {
                    nodes {
                      __typename
                      ... on ProjectV2ItemFieldSingleSelectValue { name optionId field { ... on ProjectV2FieldCommon { name } } }
                      ... on ProjectV2ItemFieldIterationValue { title iterationId startDate duration field { ... on ProjectV2FieldCommon { name } } }
                      ... on ProjectV2ItemFieldNumberValue { number field { ... on ProjectV2FieldCommon { name } } }
                    }
                  }
                }
              }
              rateLimit { cost remaining limit resetAt }
            }",
            json!({ "itemId": item_id }),
        )
        .await?;
    Ok(data["node"]["fieldValues"]["nodes"].clone())
}

fn find_option_id(field: &Value, name: &str) -> Result<String, Error> {
    field["options"]
        .as_array()
        .and_then(|opts| {
            opts.iter()
                .find(|o| o["name"].as_str() == Some(name))
                .and_then(|o| o["id"].as_str())
        })
        .map(str::to_string)
        .ok_or_else(|| format!("option {name:?} not found in {field}").into())
}

fn required_str(value: &Value, path: &[&str]) -> Result<String, Error> {
    let mut cur = value;
    for key in path {
        cur = &cur[*key];
    }
    cur.as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("missing string at {path:?} in {value}").into())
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

    async fn print_token_scopes(&self) -> Result<(), Error> {
        let resp = self
            .http
            .get("https://api.github.com/user")
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .send()
            .await?;
        let status = resp.status();
        let scopes = header_str(resp.headers(), "x-oauth-scopes");
        let accepted = header_str(resp.headers(), "x-accepted-oauth-scopes");
        let used = header_str(resp.headers(), "x-ratelimit-used");
        let remaining = header_str(resp.headers(), "x-ratelimit-remaining");
        println!(
            "[REST GET /user] status={status} x-oauth-scopes={scopes:?} x-accepted-oauth-scopes={accepted:?} core_used={used:?} core_remaining={remaining:?}"
        );
        if !status.is_success() {
            return Err(format!("GET /user failed with {status}").into());
        }
        Ok(())
    }

    async fn graphql(&self, label: &str, query: &str, variables: Value) -> Result<Value, Error> {
        let resp = self
            .http
            .post("https://api.github.com/graphql")
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await?;
        let status = resp.status();
        let resource = header_str(resp.headers(), "x-ratelimit-resource");
        let used = header_str(resp.headers(), "x-ratelimit-used");
        let remaining = header_str(resp.headers(), "x-ratelimit-remaining");
        let retry_after = header_str(resp.headers(), "retry-after");
        let body: Value = resp.json().await?;
        let cost = body["data"]["rateLimit"]["cost"]
            .as_i64()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "-".into());
        let gql_remaining = body["data"]["rateLimit"]["remaining"]
            .as_i64()
            .map(|r| r.to_string())
            .unwrap_or_else(|| "-".into());
        println!(
            "[{label}] status={status} resource={resource:?} rateLimit.cost={cost} gql_remaining={gql_remaining} header_used={used:?} header_remaining={remaining:?} retry_after={retry_after:?}"
        );
        if !status.is_success() {
            return Err(format!("{label}: HTTP {status}: {body}").into());
        }
        if let Some(errors) = body.get("errors") {
            return Err(format!("{label}: GraphQL errors: {errors}").into());
        }
        Ok(body["data"].clone())
    }
}

fn header_str(headers: &reqwest::header::HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}
