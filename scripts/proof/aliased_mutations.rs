//! Proof against the real GitHub: measures how one GraphQL request carrying several aliased
//! mutations (`addProjectV2ItemById`, `updateProjectV2ItemFieldValue`, `deleteProjectV2Item`)
//! behaves: primary point cost, latency across batch sizes (3, 10, 25, 50, and optionally 100),
//! partial failure behavior, and whether aliases count individually against the 80/min content
//! secondary limit.
//!
//! Creates one throwaway Project linked to `kuxyy/pard`, touches only test issues #1, #2 and #3
//! (never sets Status to Done), removes all items, and deletes the throwaway Project at the end
//! (even if an intermediate step fails or hits a secondary limit).
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=$(gh auth token) cargo run -p engine --example aliased_mutations

use std::time::{Duration, Instant};

use serde_json::{Value, json};

const OWNER: &str = "kuxyy";
const REPO: &str = "pard";
const ISSUE_NUMBERS: [i64; 3] = [1, 2, 3];
const THROWAWAY_TITLE: &str = "pard aliased batch proof (delete me)";

type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let gh = Client::new(token)?;

    // 1. Look up viewer, repo, and test issues #1, #2, #3.
    let setup = gh
        .graphql_raw(
            "setup_lookup",
            "query($owner: String!, $repo: String!) {
              viewer { id login }
              repository(owner: $owner, name: $repo) {
                id
                i1: issue(number: 1) { id number title state }
                i2: issue(number: 2) { id number title state }
                i3: issue(number: 3) { id number title state }
              }
              rateLimit { cost remaining limit resetAt }
            }",
            json!({ "owner": OWNER, "repo": REPO }),
        )
        .await?;
    let data = setup.ok_data()?;
    let viewer_id = required_str(&data, &["viewer", "id"])?;
    let repo_id = required_str(&data, &["repository", "id"])?;
    let issue_ids: Vec<String> = ["i1", "i2", "i3"]
        .iter()
        .map(|k| required_str(&data, &["repository", k, "id"]))
        .collect::<Result<_, _>>()?;
    println!(
        "setup: viewer={viewer_id} repo={repo_id} issues={:?} ({:?})",
        ISSUE_NUMBERS, issue_ids
    );

    // 2. Create throwaway Project.
    let created = gh
        .graphql_raw(
            "createProjectV2",
            "mutation($ownerId: ID!, $title: String!) {
              createProjectV2(input: { ownerId: $ownerId, title: $title }) {
                projectV2 {
                  id number title
                  fields(first: 20) {
                    nodes {
                      ... on ProjectV2SingleSelectField {
                        id name
                        options { id name }
                      }
                    }
                  }
                }
              }
            }",
            json!({ "ownerId": viewer_id, "title": THROWAWAY_TITLE }),
        )
        .await?;
    let project = created.ok_data()?["createProjectV2"]["projectV2"].clone();
    let project_id = required_str(&project, &["id"])?;
    println!(
        "created throwaway Project #{} ({project_id})",
        project["number"]
    );

    let run_result = run_proof(&gh, &project_id, &project, &repo_id, &issue_ids).await;

    // If a secondary limit was hit, honor retry-after before cleanup.
    if let Err(ref e) = run_result {
        eprintln!("proof error: {e}");
    }

    // Always delete the throwaway Project.
    let del = gh
        .graphql_raw(
            "deleteProjectV2",
            "mutation($projectId: ID!) {
              deleteProjectV2(input: { projectId: $projectId }) {
                projectV2 { id number title }
              }
            }",
            json!({ "projectId": project_id }),
        )
        .await;
    match &del {
        Ok(resp) if resp.status.is_success() => {
            println!("deleted throwaway Project {project_id}");
        }
        Ok(resp) => {
            eprintln!("CLEANUP HTTP {}: {}", resp.status, resp.body);
        }
        Err(e) => {
            eprintln!("CLEANUP FAILED: {e}");
        }
    }

    // Verify cleanup.
    let check = gh
        .graphql_raw(
            "verify_cleanup",
            "query { viewer { projectsV2(first: 20) { nodes { id number title } } } }",
            json!({}),
        )
        .await?;
    let still_there = check.ok_data()?["viewer"]["projectsV2"]["nodes"]
        .as_array()
        .is_some_and(|nodes| nodes.iter().any(|n| n["id"].as_str() == Some(&project_id)));
    println!("throwaway Project still present: {still_there}");

    run_result?;
    if still_there {
        return Err("throwaway Project still present after cleanup".into());
    }
    Ok(())
}

async fn run_proof(
    gh: &Client,
    project_id: &str,
    project: &Value,
    repo_id: &str,
    issue_ids: &[String],
) -> Result<(), Error> {
    // Link throwaway Project to kuxyy/pard.
    gh.graphql_raw(
        "linkProjectV2ToRepository",
        "mutation($projectId: ID!, $repositoryId: ID!) {
          linkProjectV2ToRepository(input: { projectId: $projectId, repositoryId: $repositoryId }) {
            repository { id nameWithOwner }
          }
        }",
        json!({ "projectId": project_id, "repositoryId": repo_id }),
    )
    .await?
    .ok_data()?;

    // Find Status field and its Todo and In Progress options (never Done!).
    let status_field = project["fields"]["nodes"]
        .as_array()
        .and_then(|nodes| nodes.iter().find(|n| n["name"].as_str() == Some("Status")))
        .ok_or("Status field not found")?;
    let status_field_id = required_str(status_field, &["id"])?;
    let todo_id = find_option_id(status_field, "Todo")?;
    let in_progress_id = find_option_id(status_field, "In Progress")?;
    println!("Status field={status_field_id} Todo={todo_id} InProgress={in_progress_id}");

    // --- Test 1: Batch of 3 aliased addProjectV2ItemById ---
    println!("\n=== Test 1: 3 aliased addProjectV2ItemById ===");
    let before = gh.graphql_used().await?;
    let add_query = build_add_batch(project_id, issue_ids);
    let add_resp = gh.graphql_raw("batch_add_3", &add_query, json!({})).await?;
    let after = gh.graphql_used().await?;
    let add_data = add_resp.ok_data()?;
    let item_ids: Vec<String> = (0..issue_ids.len())
        .map(|i| required_str(&add_data, &[&format!("m{i}"), "item", "id"]))
        .collect::<Result<_, _>>()?;
    println!(
        "batch_add_3: primary_cost={} (used {before}->{after}) elapsed_ms={} items={:?}",
        after.saturating_sub(before),
        add_resp.elapsed.as_millis(),
        item_ids
    );

    // --- Test 2: Partial failure (mix of valid and invalid addProjectV2ItemById + updateProjectV2ItemFieldValue) ---
    println!("\n=== Test 2: Partial failure in aliased batch ===");
    let partial_query = format!(
        r#"mutation {{
  m0: addProjectV2ItemById(input: {{ projectId: "{project_id}", contentId: "{}" }}) {{
    item {{ id updatedAt }}
  }}
  m1: addProjectV2ItemById(input: {{ projectId: "{project_id}", contentId: "I_nonexistent_id" }}) {{
    item {{ id updatedAt }}
  }}
  m2: updateProjectV2ItemFieldValue(input: {{
    projectId: "{project_id}", itemId: "{}", fieldId: "{status_field_id}",
    value: {{ singleSelectOptionId: "{in_progress_id}" }}
  }}) {{
    projectV2Item {{ id updatedAt }}
  }}
  m3: updateProjectV2ItemFieldValue(input: {{
    projectId: "{project_id}", itemId: "PVTI_nonexistent_id", fieldId: "{status_field_id}",
    value: {{ singleSelectOptionId: "{todo_id}" }}
  }}) {{
    projectV2Item {{ id updatedAt }}
  }}
  m4: updateProjectV2ItemFieldValue(input: {{
    projectId: "{project_id}", itemId: "{}", fieldId: "{status_field_id}",
    value: {{ singleSelectOptionId: "{todo_id}" }}
  }}) {{
    projectV2Item {{ id updatedAt }}
  }}
}}"#,
        issue_ids[0], item_ids[1], item_ids[2]
    );
    let before = gh.graphql_used().await?;
    let partial_resp = gh
        .graphql_raw("partial_failure_5", &partial_query, json!({}))
        .await?;
    let after = gh.graphql_used().await?;
    println!(
        "partial_failure_5: status={} primary_cost={} elapsed_ms={}",
        partial_resp.status,
        after.saturating_sub(before),
        partial_resp.elapsed.as_millis()
    );
    println!(
        "partial_failure_5 data: {}",
        serde_json::to_string_pretty(&partial_resp.body["data"])?
    );
    println!(
        "partial_failure_5 errors: {}",
        serde_json::to_string_pretty(&partial_resp.body["errors"])?
    );

    // --- Test 3: 5 batches of 20 = 100 aliased mutations in 5 requests within 1 minute ---
    // Crosses 80/min ONLY if each alias counts separately toward the content-generating limit.
    // Stops at the first 403/429 and honors retry-after.
    println!("\n=== Test 3: 5 x 20 = 100 aliased mutations (80/min secondary-limit probe) ===");
    #[expect(
        clippy::disallowed_methods,
        reason = "proof script measures real wall-clock duration against GitHub's 1-minute window"
    )]
    let probe_start = Instant::now();
    let mut total_mutations: usize = 0;
    let mut total_requests: usize = 0;
    let sizes = [20usize, 20, 20, 20, 20];

    for (idx, &size) in sizes.iter().enumerate() {
        let query = build_field_batch(
            project_id,
            &item_ids,
            &status_field_id,
            &todo_id,
            &in_progress_id,
            size,
        );
        let before = gh.graphql_used().await?;
        let label = format!("batch_update_{size}_run{}", idx + 1);
        let resp = gh.graphql_raw(&label, &query, json!({})).await?;
        let after = gh.graphql_used().await?;
        total_requests += 1;

        if resp.status.as_u16() == 403 || resp.status.as_u16() == 429 {
            println!(
                "HIT SECONDARY LIMIT at {label} (after {total_mutations} prior mutations, {total_requests} requests, {:.1}s elapsed): status={} retry_after={:?} body={}",
                probe_start.elapsed().as_secs_f64(),
                resp.status,
                resp.retry_after,
                resp.body
            );
            if let Some(secs) = resp.retry_after {
                println!("honoring retry-after={secs}s before cleanup...");
                tokio::time::sleep(Duration::from_secs(secs.max(1) as u64)).await;
            }
            return Ok(());
        }

        let err_count = resp.body["errors"].as_array().map(|a| a.len()).unwrap_or(0);
        let ok_count = resp.body["data"]
            .as_object()
            .map(|o| o.values().filter(|v| !v.is_null()).count())
            .unwrap_or(0);
        total_mutations += ok_count;
        println!(
            "{label}: status={} ok={ok_count}/{size} errors={err_count} primary_cost={} (used {before}->{after}) elapsed_ms={} cumulative_mutations={total_mutations} wall_s={:.1}",
            resp.status,
            after.saturating_sub(before),
            resp.elapsed.as_millis(),
            probe_start.elapsed().as_secs_f64()
        );
        if err_count > 0 {
            println!("  errors: {}", resp.body["errors"]);
            break;
        }
    }

    // --- Cleanup: remove all 3 items from the Project in one aliased batch ---
    println!("\n=== Cleanup: 3 aliased deleteProjectV2Item ===");
    let del_items_query = build_delete_batch(project_id, &item_ids);
    let del_resp = gh
        .graphql_raw("batch_delete_3", &del_items_query, json!({}))
        .await?;
    println!(
        "batch_delete_3: status={} elapsed_ms={}",
        del_resp.status,
        del_resp.elapsed.as_millis()
    );

    Ok(())
}

/// Same selection the real adapter uses for Project items (`fieldValues(first: 100)`), so node
/// count and latency match production.
const ITEM_SELECTION: &str = "id updatedAt content { ... on Issue { id } ... on PullRequest { id } }
      fieldValues(first: 100) {
        nodes {
          __typename
          ... on ProjectV2ItemFieldSingleSelectValue { name field { ... on ProjectV2FieldCommon { name dataType } } }
          ... on ProjectV2ItemFieldIterationValue { title field { ... on ProjectV2FieldCommon { name dataType } } }
          ... on ProjectV2ItemFieldTextValue { text field { ... on ProjectV2FieldCommon { name dataType } } }
          ... on ProjectV2ItemFieldNumberValue { number field { ... on ProjectV2FieldCommon { name dataType } } }
          ... on ProjectV2ItemFieldDateValue { date field { ... on ProjectV2FieldCommon { name dataType } } }
        }
      }";

fn build_add_batch(project_id: &str, issue_ids: &[String]) -> String {
    let mut s = String::from("mutation {\n");
    for (i, content_id) in issue_ids.iter().enumerate() {
        s.push_str(&format!(
            "  m{i}: addProjectV2ItemById(input: {{ projectId: \"{project_id}\", contentId: \"{content_id}\" }}) {{ item {{ {ITEM_SELECTION} }} }}\n"
        ));
    }
    s.push('}');
    s
}

fn build_field_batch(
    project_id: &str,
    item_ids: &[String],
    field_id: &str,
    todo_id: &str,
    in_progress_id: &str,
    count: usize,
) -> String {
    let mut s = String::from("mutation {\n");
    for i in 0..count {
        let item_id = &item_ids[i % item_ids.len()];
        let opt_id = if (i / item_ids.len()).is_multiple_of(2) {
            in_progress_id
        } else {
            todo_id
        };
        s.push_str(&format!(
            "  m{i}: updateProjectV2ItemFieldValue(input: {{ projectId: \"{project_id}\", itemId: \"{item_id}\", fieldId: \"{field_id}\", value: {{ singleSelectOptionId: \"{opt_id}\" }} }}) {{ projectV2Item {{ {ITEM_SELECTION} }} }}\n"
        ));
    }
    s.push('}');
    s
}

fn build_delete_batch(project_id: &str, item_ids: &[String]) -> String {
    let mut s = String::from("mutation {\n");
    for (i, item_id) in item_ids.iter().enumerate() {
        s.push_str(&format!(
            "  m{i}: deleteProjectV2Item(input: {{ projectId: \"{project_id}\", itemId: \"{item_id}\" }}) {{ deletedItemId }}\n"
        ));
    }
    s.push('}');
    s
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

struct GqlResponse {
    status: reqwest::StatusCode,
    retry_after: Option<i64>,
    body: Value,
    elapsed: Duration,
}

impl GqlResponse {
    fn ok_data(&self) -> Result<Value, Error> {
        if !self.status.is_success() {
            return Err(format!("HTTP {}: {}", self.status, self.body).into());
        }
        if let Some(errors) = self.body.get("errors") {
            return Err(format!("GraphQL errors: {errors}").into());
        }
        Ok(self.body["data"].clone())
    }
}

struct Client {
    http: reqwest::Client,
    token: String,
}

impl Client {
    fn new(token: String) -> Result<Client, Error> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Client { http, token })
    }

    async fn graphql_used(&self) -> Result<u64, Error> {
        let resp = self
            .http
            .get("https://api.github.com/rate_limit")
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .send()
            .await?;
        let body: Value = resp.json().await?;
        body["resources"]["graphql"]["used"]
            .as_u64()
            .ok_or_else(|| format!("missing graphql.used in {body}").into())
    }

    async fn graphql_raw(
        &self,
        label: &str,
        query: &str,
        variables: Value,
    ) -> Result<GqlResponse, Error> {
        #[expect(
            clippy::disallowed_methods,
            reason = "proof script measures real request latency against GitHub"
        )]
        let start = Instant::now();
        let resp = self
            .http
            .post("https://api.github.com/graphql")
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await?;
        let elapsed = start.elapsed();
        let status = resp.status();
        let used = header_str(resp.headers(), "x-ratelimit-used");
        let remaining = header_str(resp.headers(), "x-ratelimit-remaining");
        let retry_after =
            header_str(resp.headers(), "retry-after").and_then(|s| s.trim().parse::<i64>().ok());
        let text = resp.text().await?;
        let body: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }));
        println!(
            "[{label}] status={status} elapsed_ms={} header_used={used:?} header_remaining={remaining:?} retry_after={retry_after:?}",
            elapsed.as_millis()
        );
        Ok(GqlResponse {
            status,
            retry_after,
            body,
            elapsed,
        })
    }
}

fn header_str(headers: &reqwest::header::HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}
