//! Live GitHub API proof for Issue #31: remaining idle Reader optimizations.
//!
//! Proves four open questions against the real GitHub API using `pard`'s OAuth
//! device-flow token (never printed, never written to disk):
//!
//!   A. `list_run_jobs`: does `GET /repos/{o}/{r}/actions/runs/{id}/attempts/{n}/jobs`
//!      return an `ETag` and answer `304 Not Modified` at `+0` REST cost?
//!   B. `Project layout refresh`: do `GET /users/{login}/projectsV2/{n}` and
//!      `GET /users/{login}/projectsV2/{n}/fields` return `304` (+0) when idle, and do
//!      field creation, single-select option edits, and workflow deletion move their `ETag`?
//!   C. `links`:
//!      1. What `rateLimit { cost }` does GitHub charge for 10 repositories aliased in one
//!         GraphQL query with right-sized `issues(first: N)` (N = 5, 10, 20, 50)?
//!      2. Does `GET /repos/{o}/{r}/issues/events` return `304` (+0) and include sub-issue
//!         or dependency link events?
//!   D. `releases` / `tags` / `milestones` >100 items: does an empty page past the last
//!      return an `ETag` and answer `304` (+0)?
//!
//! Not part of the test suite (`AGENTS.md › Tests`).
//!
//! Run: cargo run -p engine --example idle_probes_proof

use std::io::Write;
use std::time::Duration;

use engine::clock::{Clock, SystemClock};
use engine::github::real::auth::{CLIENT_ID, Grant, parse_device_code, parse_grant};
use reqwest::header::{self, HeaderMap};
use serde_json::{Value, json};

const API: &str = "https://api.github.com";
const GRAPHQL: &str = "https://api.github.com/graphql";
const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const SCOPES: &str = "repo project read:org notifications";
const USER_AGENT: &str = "pard-idle-probes-proof";

type Error = Box<dyn std::error::Error>;

struct Client {
    http: reqwest::Client,
    token: String,
}

struct RestResp {
    status: u16,
    headers: HeaderMap,
    body: String,
}

impl Client {
    fn new(token: String) -> Result<Self, Error> {
        let http = reqwest::Client::builder().user_agent(USER_AGENT).build()?;
        Ok(Self { http, token })
    }

    async fn rest_get(&self, path: &str, etag: Option<&str>) -> Result<RestResp, Error> {
        let url = format!("{API}/{path}");
        let mut req = self
            .http
            .get(&url)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .bearer_auth(&self.token);
        if let Some(tag) = etag {
            req = req.header(header::IF_NONE_MATCH, tag);
        }
        let resp = req.send().await?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let body = resp.text().await?;
        Ok(RestResp {
            status,
            headers,
            body,
        })
    }

    async fn graphql(&self, query: &str, variables: Value) -> Result<(Value, u64), Error> {
        let resp = self
            .http
            .post(GRAPHQL)
            .header(header::ACCEPT, "application/vnd.github+json")
            .bearer_auth(&self.token)
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await?;
        let status = resp.status().as_u16();
        let used = resp
            .headers()
            .get("x-ratelimit-used")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let body = resp.text().await?;
        if status >= 400 {
            return Err(format!("GraphQL HTTP {status}: {body}").into());
        }
        let parsed: Value = serde_json::from_str(&body)?;
        if let Some(errors) = parsed.get("errors") {
            return Err(format!("GraphQL errors: {errors}").into());
        }
        Ok((parsed, used))
    }

    async fn core_used(&self) -> Result<u64, Error> {
        let resp = self.rest_get("rate_limit", None).await?;
        let v: Value = serde_json::from_str(&resp.body)?;
        Ok(v["resources"]["core"]["used"].as_u64().unwrap_or(0))
    }

    async fn graphql_used(&self) -> Result<u64, Error> {
        let resp = self.rest_get("rate_limit", None).await?;
        let v: Value = serde_json::from_str(&resp.body)?;
        Ok(v["resources"]["graphql"]["used"].as_u64().unwrap_or(0))
    }
}

fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

async fn sign_in_device_flow() -> Result<String, Error> {
    if let Ok(tok) = std::env::var("PARD_OAUTH_TOKEN")
        && !tok.trim().is_empty()
    {
        println!("Using PARD_OAUTH_TOKEN from environment (token hidden).");
        return Ok(tok.trim().to_string());
    }
    let http = reqwest::Client::builder().user_agent(USER_AGENT).build()?;
    let clock = SystemClock;
    let body = http
        .post(DEVICE_CODE_URL)
        .header(header::ACCEPT, "application/json")
        .form(&[("client_id", CLIENT_ID), ("scope", SCOPES)])
        .send()
        .await?
        .text()
        .await?;
    let code = parse_device_code(&body, clock.now())?;
    println!("DEVICE_FLOW_URI={}", code.verification_uri);
    println!("DEVICE_FLOW_CODE={}", code.user_code);
    println!(
        "Open {} and enter code {} to link pard (scopes: {}).",
        code.verification_uri, code.user_code, SCOPES
    );
    let _ = std::io::stdout().flush();

    let mut interval = code.interval_ms.max(5_000) as u64;
    loop {
        tokio::time::sleep(Duration::from_millis(interval)).await;
        let text = http
            .post(TOKEN_URL)
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", CLIENT_ID),
                ("device_code", code.device_code.as_str()),
                ("grant_type", DEVICE_GRANT),
            ])
            .send()
            .await?
            .text()
            .await?;
        match parse_grant(&text, clock.now())? {
            Grant::Pending => {}
            Grant::SlowDown { interval_ms } => interval = interval_ms.max(5_000) as u64,
            Grant::Expired => return Err("device code expired".into()),
            Grant::Denied => return Err("authorization denied".into()),
            Grant::Granted(token) => {
                println!("Authorized pard OAuth app (token hidden).");
                let _ = std::io::stdout().flush();
                return Ok(token.access_token);
            }
        }
    }
}

async fn proof_a_run_jobs_etag(client: &Client) -> Result<(), Error> {
    println!("\n=== Proof A: list_run_jobs ETag / 304 ===");
    let runs_resp = client
        .rest_get("repos/kuxyy/pard/actions/runs?per_page=1", None)
        .await?;
    let runs_json: Value = serde_json::from_str(&runs_resp.body)?;
    let (owner, repo, run_id, attempt) = if let Some(first) = runs_json["workflow_runs"]
        .as_array()
        .and_then(|a| a.first())
    {
        (
            "kuxyy",
            "pard",
            first["id"].as_u64().unwrap_or(0),
            first["run_attempt"].as_u64().unwrap_or(1),
        )
    } else {
        let cli = client
            .rest_get("repos/cli/cli/actions/runs?per_page=1", None)
            .await?;
        let cj: Value = serde_json::from_str(&cli.body)?;
        let first = &cj["workflow_runs"][0];
        (
            "cli",
            "cli",
            first["id"].as_u64().unwrap_or(0),
            first["run_attempt"].as_u64().unwrap_or(1),
        )
    };
    let path =
        format!("repos/{owner}/{repo}/actions/runs/{run_id}/attempts/{attempt}/jobs?per_page=100");
    let u0 = client.core_used().await?;
    let r1 = client.rest_get(&path, None).await?;
    let u1 = client.core_used().await?;
    let etag = header_str(&r1.headers, "etag");
    println!(
        "  GET {path}: status={}, etag={:?}, core.used delta=+{}",
        r1.status,
        etag,
        u1.saturating_sub(u0)
    );
    if let Some(tag) = etag.as_deref() {
        let u2 = client.core_used().await?;
        let r2 = client.rest_get(&path, Some(tag)).await?;
        let u3 = client.core_used().await?;
        println!(
            "  Conditional If-None-Match: status={}, core.used delta=+{}",
            r2.status,
            u3.saturating_sub(u2)
        );
    }
    Ok(())
}

async fn proof_b_project_layout_etag(client: &Client) -> Result<(), Error> {
    println!("\n=== Proof B: Project layout refresh ETag sensitivity ===");
    let (viewer_val, _) = client
        .graphql("query { viewer { id login } }", json!({}))
        .await?;
    let owner_id = viewer_val["data"]["viewer"]["id"]
        .as_str()
        .ok_or("missing viewer.id")?
        .to_string();
    let login = viewer_val["data"]["viewer"]["login"]
        .as_str()
        .ok_or("missing viewer.login")?
        .to_string();

    let (created, _) = client
        .graphql(
            "mutation($ownerId: ID!, $title: String!) {
               createProjectV2(input: { ownerId: $ownerId, title: $title }) {
                 projectV2 {
                   id
                   number
                   fields(first: 20) {
                     nodes {
                       ... on ProjectV2SingleSelectField {
                         id
                         name
                         options { id name color description }
                       }
                     }
                   }
                   workflows(first: 20) { nodes { id name enabled } }
                 }
               }
             }",
            json!({
                "ownerId": owner_id,
                "title": "pard idle probe proof (delete me)"
            }),
        )
        .await?;
    let proj = &created["data"]["createProjectV2"]["projectV2"];
    let project_id = proj["id"].as_str().ok_or("missing project id")?.to_string();
    let project_number = proj["number"].as_u64().ok_or("missing project number")?;
    println!("  Created throwaway Project #{project_number} ({project_id})");

    let run_checks = async {
        let proj_path = format!("users/{login}/projectsV2/{project_number}");
        let fields_path = format!("users/{login}/projectsV2/{project_number}/fields");

        // Warm probes
        let p1 = client.rest_get(&proj_path, None).await?;
        let mut proj_etag = header_str(&p1.headers, "etag");
        let f1 = client.rest_get(&fields_path, None).await?;
        let mut fields_etag = header_str(&f1.headers, "etag");
        println!(
            "  Initial: project status={} etag={:?} | fields status={} etag={:?}",
            p1.status, proj_etag, f1.status, fields_etag
        );

        // Idle conditional check
        let u0 = client.core_used().await?;
        let p_idle = client.rest_get(&proj_path, proj_etag.as_deref()).await?;
        let f_idle = client.rest_get(&fields_path, fields_etag.as_deref()).await?;
        let u1 = client.core_used().await?;
        println!(
            "  Idle conditional: project={}, fields={}, core.used delta=+{}",
            p_idle.status,
            f_idle.status,
            u1.saturating_sub(u0)
        );

        // 1. Create a new field
        let (new_field, _) = client
            .graphql(
                "mutation($pid: ID!) {
                   createProjectV2Field(input: {
                     projectId: $pid,
                     dataType: SINGLE_SELECT,
                     name: \"ProofField\",
                     singleSelectOptions: [
                       { name: \"OptA\", color: BLUE, description: \"\" }
                     ]
                   }) {
                     projectV2Field {
                       ... on ProjectV2SingleSelectField {
                         id
                         options { id name color description }
                       }
                     }
                   }
                 }",
                json!({ "pid": project_id }),
            )
            .await?;
        let field_id = new_field["data"]["createProjectV2Field"]["projectV2Field"]["id"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let opt_a_id = new_field["data"]["createProjectV2Field"]["projectV2Field"]["options"][0]["id"]
            .as_str()
            .unwrap_or("")
            .to_string();
        tokio::time::sleep(Duration::from_secs(2)).await;
        let p_after_create = client.rest_get(&proj_path, proj_etag.as_deref()).await?;
        let f_after_create = client.rest_get(&fields_path, fields_etag.as_deref()).await?;
        println!(
            "  After createProjectV2Field: project={} (moved={}), fields={} (moved={})",
            p_after_create.status,
            p_after_create.status == 200,
            f_after_create.status,
            f_after_create.status == 200,
        );
        if p_after_create.status == 200 {
            proj_etag = header_str(&p_after_create.headers, "etag");
        }
        if f_after_create.status == 200 {
            fields_etag = header_str(&f_after_create.headers, "etag");
        }

        // 2. Edit a field option
        let _ = client
            .graphql(
                "mutation($fid: ID!, $oid: String!) {
                   updateProjectV2Field(input: {
                     fieldId: $fid,
                     name: \"ProofField\",
                     singleSelectOptions: [
                       { id: $oid, name: \"OptA\", color: BLUE, description: \"\" },
                       { name: \"OptB\", color: GREEN, description: \"\" }
                     ]
                   }) {
                     projectV2Field { ... on ProjectV2SingleSelectField { id } }
                   }
                 }",
                json!({ "fid": field_id, "oid": opt_a_id }),
            )
            .await?;
        tokio::time::sleep(Duration::from_secs(2)).await;
        let p_after_opt = client.rest_get(&proj_path, proj_etag.as_deref()).await?;
        let f_after_opt = client.rest_get(&fields_path, fields_etag.as_deref()).await?;
        println!(
            "  After updateProjectV2Field (add option): project={} (moved={}), fields={} (moved={})",
            p_after_opt.status,
            p_after_opt.status == 200,
            f_after_opt.status,
            f_after_opt.status == 200,
        );
        if p_after_opt.status == 200 {
            proj_etag = header_str(&p_after_opt.headers, "etag");
        }
        if f_after_opt.status == 200 {
            fields_etag = header_str(&f_after_opt.headers, "etag");
        }

        // 3. Rename the Project title
        let _ = client
            .graphql(
                "mutation($pid: ID!) {
                   updateProjectV2(input: {
                     projectId: $pid,
                     title: \"pard idle probe proof renamed (delete me)\"
                   }) {
                     projectV2 { id title }
                   }
                 }",
                json!({ "pid": project_id }),
            )
            .await?;
        tokio::time::sleep(Duration::from_secs(2)).await;
        let p_after_title = client.rest_get(&proj_path, proj_etag.as_deref()).await?;
        let f_after_title = client.rest_get(&fields_path, fields_etag.as_deref()).await?;
        println!(
            "  After updateProjectV2 (rename title): project={} (moved={}), fields={} (moved={})",
            p_after_title.status,
            p_after_title.status == 200,
            f_after_title.status,
            f_after_title.status == 200,
        );
        if p_after_title.status == 200 {
            proj_etag = header_str(&p_after_title.headers, "etag");
        }
        if f_after_title.status == 200 {
            fields_etag = header_str(&f_after_title.headers, "etag");
        }

        // 4. Delete a workflow on the throwaway Project
        if let Some(wf_id) = proj["workflows"]["nodes"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|w| w["id"].as_str())
        {
            let _ = client
                .graphql(
                    "mutation($wid: ID!) { deleteProjectV2Workflow(input: { workflowId: $wid }) { clientMutationId } }",
                    json!({ "wid": wf_id }),
                )
                .await?;
            tokio::time::sleep(Duration::from_secs(2)).await;
            let p_after_wf = client.rest_get(&proj_path, proj_etag.as_deref()).await?;
            let f_after_wf = client.rest_get(&fields_path, fields_etag.as_deref()).await?;
            println!(
                "  After deleteProjectV2Workflow: project={} (moved={}), fields={} (moved={})",
                p_after_wf.status,
                p_after_wf.status == 200,
                f_after_wf.status,
                f_after_wf.status == 200,
            );
        }

        Ok::<(), Error>(())
    }
    .await;

    // Always clean up throwaway Project.
    let del = client
        .graphql(
            "mutation($pid: ID!) { deleteProjectV2(input: { projectId: $pid }) { projectV2 { id } } }",
            json!({ "pid": project_id }),
        )
        .await;
    match del {
        Ok(_) => println!("  Deleted throwaway Project #{project_number}."),
        Err(e) => println!("  WARNING: failed to delete throwaway Project #{project_number}: {e}"),
    }
    run_checks
}

async fn proof_c_links_cost_and_events(client: &Client) -> Result<(), Error> {
    println!("\n=== Proof C: links aliased GraphQL cost & /issues/events ETag ===");
    // C1: Aliased small-`first` GraphQL cost across 10 repos in one query
    let repos = [
        ("cli", "cli"),
        ("tauri-apps", "tauri"),
        ("astral-sh", "ruff"),
        ("denoland", "deno"),
        ("vercel", "next.js"),
        ("facebook", "react"),
        ("golang", "go"),
        ("rust-lang", "rust"),
        ("microsoft", "vscode"),
        ("kubernetes", "kubernetes"),
    ];
    for first in [5u32, 10, 20, 50] {
        let mut aliases = String::new();
        for (i, (owner, name)) in repos.iter().enumerate() {
            aliases.push_str(&format!(
                "r{i}: repository(owner: \"{owner}\", name: \"{name}\") {{ \
                   issues(first: {first}, states: OPEN) {{ \
                     nodes {{ id subIssues(first: 50) {{ nodes {{ id }} }} blockedBy(first: 50) {{ nodes {{ id }} }} }} \
                   }} \
                 }} "
            ));
        }
        let query = format!("query {{ rateLimit {{ cost }} {aliases} }}");
        let g0 = client.graphql_used().await?;
        match client.graphql(&query, json!({})).await {
            Ok((val, _)) => {
                let g1 = client.graphql_used().await?;
                let cost = val["data"]["rateLimit"]["cost"].as_u64().unwrap_or(0);
                println!(
                    "  10 aliased repos with issues(first: {first}, subIssues: 50, blockedBy: 50): rateLimit.cost={cost}, graphql.used delta=+{}",
                    g1.saturating_sub(g0)
                );
            }
            Err(e) => println!("  10 aliased repos with first={first}: error={e}"),
        }
    }

    // Also test smaller nested limits: subIssues(first: 10), blockedBy(first: 10)
    for first in [10u32, 20, 50] {
        let mut aliases = String::new();
        for (i, (owner, name)) in repos.iter().enumerate() {
            aliases.push_str(&format!(
                "r{i}: repository(owner: \"{owner}\", name: \"{name}\") {{ \
                   issues(first: {first}, states: OPEN) {{ \
                     nodes {{ id subIssues(first: 10) {{ nodes {{ id }} }} blockedBy(first: 10) {{ nodes {{ id }} }} }} \
                   }} \
                 }} "
            ));
        }
        let query = format!("query {{ rateLimit {{ cost }} {aliases} }}");
        match client.graphql(&query, json!({})).await {
            Ok((val, _)) => {
                let cost = val["data"]["rateLimit"]["cost"].as_u64().unwrap_or(0);
                println!(
                    "  10 aliased repos with issues(first: {first}, subIssues: 10, blockedBy: 10): rateLimit.cost={cost}"
                );
            }
            Err(e) => println!("  10 aliased repos (nested 10) first={first}: error={e}"),
        }
    }

    // C2: /repos/kuxyy/pard/issues/events ETag and event types present
    let path = "repos/kuxyy/pard/issues/events?per_page=30";
    let u0 = client.core_used().await?;
    let e1 = client.rest_get(path, None).await?;
    let u1 = client.core_used().await?;
    let etag = header_str(&e1.headers, "etag");
    let events: Vec<String> = serde_json::from_str::<Value>(&e1.body)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| e["event"].as_str().map(str::to_string))
        .collect();
    println!(
        "  GET {path}: status={}, etag={:?}, core.used delta=+{}, events={:?}",
        e1.status,
        etag,
        u1.saturating_sub(u0),
        events
    );
    if let Some(tag) = etag.as_deref() {
        let u2 = client.core_used().await?;
        let e2 = client.rest_get(path, Some(tag)).await?;
        let u3 = client.core_used().await?;
        println!(
            "  Conditional If-None-Match on /issues/events: status={}, core.used delta=+{}",
            e2.status,
            u3.saturating_sub(u2)
        );
    }
    Ok(())
}

async fn proof_d_large_list_empty_page_etag(client: &Client) -> Result<(), Error> {
    println!(
        "\n=== Proof D: >100-item releases/tags/milestones per-page & empty trailing page ETag ==="
    );
    let cases = [
        (
            "releases page 1",
            "repos/cli/cli/releases?per_page=100&page=1",
        ),
        (
            "releases empty page 999",
            "repos/cli/cli/releases?per_page=100&page=999",
        ),
        ("tags page 1", "repos/cli/cli/tags?per_page=100&page=1"),
        (
            "tags empty page 999",
            "repos/cli/cli/tags?per_page=100&page=999",
        ),
        (
            "milestones page 1",
            "repos/microsoft/vscode/milestones?state=all&per_page=100&page=1",
        ),
        (
            "milestones empty page 999",
            "repos/microsoft/vscode/milestones?state=all&per_page=100&page=999",
        ),
    ];
    for (label, path) in cases {
        let u0 = client.core_used().await?;
        let r1 = client.rest_get(path, None).await?;
        let u1 = client.core_used().await?;
        let etag = header_str(&r1.headers, "etag");
        let count = serde_json::from_str::<Value>(&r1.body)
            .ok()
            .and_then(|v| v.as_array().map(Vec::len))
            .unwrap_or(0);
        if let Some(tag) = etag.as_deref() {
            let u2 = client.core_used().await?;
            let r2 = client.rest_get(path, Some(tag)).await?;
            let u3 = client.core_used().await?;
            println!(
                "  {label}: items={count}, initial={} (+{}), etag={tag}, cond={} (+{})",
                r1.status,
                u1.saturating_sub(u0),
                r2.status,
                u3.saturating_sub(u2)
            );
        } else {
            println!(
                "  {label}: items={count}, initial={} (+{}), NO ETag header",
                r1.status,
                u1.saturating_sub(u0)
            );
        }
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let title_only = std::env::args().any(|a| a == "--title-only");
    let token = sign_in_device_flow().await?;
    let client = Client::new(token)?;
    if title_only {
        proof_b_project_layout_etag(&client).await?;
        println!("\nTitle/Project ETag proof finished.");
        return Ok(());
    }
    proof_a_run_jobs_etag(&client).await?;
    proof_b_project_layout_etag(&client).await?;
    proof_c_links_cost_and_events(&client).await?;
    proof_d_large_list_empty_page_etag(&client).await?;
    println!("\nAll Issue #31 live API proofs finished.");
    Ok(())
}
