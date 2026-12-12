//! Milestone 6: GitHub API proof, part 2.
//!
//! Proves against the real GitHub API everything needed by milestones 7-11
//! (PRs & checks, Inbox/Notifications, Actions, Releases, Documents) and measures
//! rate-limit usage across 10 active repositories and large public repositories.
//!
//! Not part of the test suite (`AGENTS.md › Tests`).
//!
//! Usage:
//!   $env:PARD_GH_TOKEN = gh auth token
//!   cargo run -p engine --example api_proof_part2
//!
//! Optional env vars:
//!   PARD_OAUTH_TOKEN   Pre-authorized `pard` OAuth device-flow token. If unset,
//!                      starts the `pard` device flow interactively requesting
//!                      `repo project read:org workflow notifications`.
//!   PARD_PROOF_SCOPES  Override scopes for device flow.
//!   PARD_PROOF_SKIP_WRITES=1  Run only read-only & benchmark sections.
//!   PARD_PROOF_REPO    Override throwaway repo name (default: `pard-api-proof-m6`).

use std::collections::BTreeMap;
use std::time::Duration;

use engine::clock::{Clock, SystemClock, Timestamp};
use engine::github::real::auth::{CLIENT_ID, Grant, parse_device_code, parse_grant};
use reqwest::header::{self, HeaderMap};
use reqwest::redirect::Policy;
use serde_json::{Value, json};

const API: &str = "https://api.github.com";
const GRAPHQL: &str = "https://api.github.com/graphql";
const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const DEFAULT_SCOPES: &str = "repo project read:org notifications";
const USER_AGENT: &str = "pard-api-proof-part2";

const LARGE_PUBLIC_REPOS: &[(&str, &str)] = &[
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

type Error = Box<dyn std::error::Error>;

#[derive(Debug, Clone, Copy)]
struct RateSnapshot {
    core_used: u64,
    core_limit: u64,
    graphql_used: u64,
    graphql_limit: u64,
}

struct Client {
    http: reqwest::Client,
    no_redirect: reqwest::Client,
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
        let no_redirect = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .redirect(Policy::none())
            .build()?;
        Ok(Self {
            http,
            no_redirect,
            token,
        })
    }

    async fn rest(
        &self,
        method: reqwest::Method,
        path_or_url: &str,
        extra_headers: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<RestResp, Error> {
        let url = if path_or_url.starts_with("http://") || path_or_url.starts_with("https://") {
            path_or_url.to_string()
        } else {
            format!("{API}{path_or_url}")
        };
        let mut req = self
            .http
            .request(method, &url)
            .bearer_auth(&self.token)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        for (k, v) in extra_headers {
            req = req.header(*k, *v);
        }
        if let Some(json_body) = body {
            req = req.json(json_body);
        }
        let resp = req.send().await?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let text = resp.text().await?;
        Ok(RestResp {
            status,
            headers,
            body: text,
        })
    }

    async fn rest_no_redirect(&self, path: &str) -> Result<RestResp, Error> {
        let url = format!("{API}{path}");
        let resp = self
            .no_redirect
            .get(&url)
            .bearer_auth(&self.token)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .await?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let text = resp.text().await?;
        Ok(RestResp {
            status,
            headers,
            body: text,
        })
    }

    async fn graphql(
        &self,
        query: &str,
        variables: Value,
    ) -> Result<(u16, HeaderMap, Value), Error> {
        let resp = self
            .http
            .post(GRAPHQL)
            .bearer_auth(&self.token)
            .header(header::ACCEPT, "application/json")
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let text = resp.text().await?;
        let v: Value = serde_json::from_str(&text).unwrap_or_else(|_| {
            json!({
                "errors": [{
                    "type": "NON_JSON_RESPONSE",
                    "http_status": status,
                    "body_excerpt": text.chars().take(160).collect::<String>()
                }]
            })
        });
        Ok((status, headers, v))
    }

    async fn rate_limit(&self) -> Result<RateSnapshot, Error> {
        let resp = self
            .rest(reqwest::Method::GET, "/rate_limit", &[], None)
            .await?;
        let v: Value = serde_json::from_str(&resp.body)?;
        Ok(RateSnapshot {
            core_used: v["resources"]["core"]["used"].as_u64().unwrap_or(0),
            core_limit: v["resources"]["core"]["limit"].as_u64().unwrap_or(5000),
            graphql_used: v["resources"]["graphql"]["used"].as_u64().unwrap_or(0),
            graphql_limit: v["resources"]["graphql"]["limit"].as_u64().unwrap_or(5000),
        })
    }
}

fn hdr<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn elapsed_ms(clock: &SystemClock, start: Timestamp) -> i64 {
    clock.now().0 - start.0
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map(u32::from).unwrap_or(0);
        let b2 = chunk.get(2).copied().map(u32::from).unwrap_or(0);
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(char::from(TABLE[((n >> 18) & 63) as usize]));
        out.push(char::from(TABLE[((n >> 12) & 63) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(TABLE[((n >> 6) & 63) as usize]));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(TABLE[(n & 63) as usize]));
        } else {
            out.push('=');
        }
    }
    out
}

async fn device_flow_sign_in(scopes: &str, clock: &SystemClock) -> Result<String, Error> {
    let http = reqwest::Client::builder().user_agent(USER_AGENT).build()?;
    let body = http
        .post(DEVICE_CODE_URL)
        .header(header::ACCEPT, "application/json")
        .form(&[("client_id", CLIENT_ID), ("scope", scopes)])
        .send()
        .await?
        .text()
        .await?;
    let code = parse_device_code(&body, clock.now())?;
    let copied = copy_to_clipboard(&code.user_code);
    println!();
    println!("============================================================");
    println!("DEVICE FLOW SIGN-IN (pard OAuth App)");
    println!("Scopes: {scopes}");
    println!(
        "Code:   {}{}",
        code.user_code,
        if copied { " (copied to clipboard)" } else { "" }
    );
    println!("URL:    {}", code.verification_uri);
    println!("============================================================");
    open_in_browser(&code.verification_uri);

    let mut interval_ms = code.interval_ms.max(5_000);
    loop {
        tokio::time::sleep(Duration::from_millis(interval_ms.unsigned_abs())).await;
        let poll_body = http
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
        match parse_grant(&poll_body, clock.now())? {
            Grant::Pending => {}
            Grant::SlowDown { interval_ms: next } => interval_ms = next,
            Grant::Expired => return Err("device flow code expired".into()),
            Grant::Denied => return Err("device flow access denied".into()),
            Grant::Granted(token) => {
                println!("Device flow granted! (token hidden)");
                return Ok(token.access_token);
            }
        }
    }
}

fn copy_to_clipboard(text: &str) -> bool {
    use std::io::Write;
    let candidates: &[(&str, &[&str])] = if cfg!(windows) {
        &[("clip", &[])]
    } else if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else {
        &[("wl-copy", &[]), ("xclip", &["-selection", "clipboard"])]
    };
    candidates.iter().any(|(program, args)| {
        std::process::Command::new(program)
            .args(*args)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                if let Some(stdin) = child.stdin.as_mut() {
                    stdin.write_all(text.as_bytes())?;
                }
                child.wait()
            })
            .is_ok_and(|status| status.success())
    })
}

fn open_in_browser(url: &str) {
    let _ = if cfg!(windows) {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .status()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).status()
    } else {
        std::process::Command::new("xdg-open").arg(url).status()
    };
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let clock = SystemClock;
    let gh_token = std::env::var("PARD_GH_TOKEN")
        .map_err(|_| "set PARD_GH_TOKEN (e.g. `$env:PARD_GH_TOKEN = gh auth token`)")?;
    let scopes = std::env::var("PARD_PROOF_SCOPES").unwrap_or_else(|_| DEFAULT_SCOPES.to_string());
    let skip_writes = std::env::var("PARD_PROOF_SKIP_WRITES").as_deref() == Ok("1");
    let throwaway_repo =
        std::env::var("PARD_PROOF_REPO").unwrap_or_else(|_| "pard-api-proof-m6".to_string());

    let token_file = std::env::var("PARD_PROOF_TOKEN_FILE").ok();
    let oauth_token = match std::env::var("PARD_OAUTH_TOKEN") {
        Ok(t) if !t.trim().is_empty() => t,
        _ => match token_file
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            Some(cached) => cached,
            None => {
                let t = device_flow_sign_in(&scopes, &clock).await?;
                if let Some(p) = token_file.as_deref() {
                    let _ = std::fs::write(p, &t);
                }
                t
            }
        },
    };

    let gh = Client::new(gh_token)?;
    let pard = Client::new(oauth_token)?;

    // Check granted scopes on both tokens.
    let gh_user = gh.rest(reqwest::Method::GET, "/user", &[], None).await?;
    let pard_user = pard.rest(reqwest::Method::GET, "/user", &[], None).await?;
    let login = serde_json::from_str::<Value>(&pard_user.body)?["login"]
        .as_str()
        .ok_or("missing viewer login")?
        .to_string();

    println!("\n=== 0. TOKENS & SCOPES ===");
    println!("viewer login: {login}");
    println!(
        "gh   x-oauth-scopes: {:?}",
        hdr(&gh_user.headers, "x-oauth-scopes")
    );
    println!(
        "pard x-oauth-scopes: {:?}",
        hdr(&pard_user.headers, "x-oauth-scopes")
    );

    // 1. Shared rate-limit bucket between pard OAuth token and gh token.
    prove_shared_rate_limit(&pard, &gh).await?;

    // 2. Notifications scopes + X-Poll-Interval + 304 free.
    prove_notifications(&pard, &gh).await?;

    // 3. 304 Not Modified free check across all Part 2 REST endpoints.
    prove_304_free(&pard, &login, "pard").await?;

    // 4. statusCheckRollup cost for 50 open PRs & large repos + docs tree cost.
    prove_pr_rollup_and_docs_cost(&pard, &login, "pard").await?;

    // 5. Live writes on throwaway repo using pard OAuth device-flow token.
    if !skip_writes {
        prove_live_writes(&pard, &gh, &login, &throwaway_repo, &clock).await?;
    } else {
        println!("\n=== 5. LIVE WRITES SKIPPED (PARD_PROOF_SKIP_WRITES=1) ===");
    }

    // 6. Rate-limit measurement across 10 active account repos + 10 large public repos.
    prove_ten_repo_budget(&pard, &gh, &clock).await?;

    println!("\n=== PART 2 API PROOF COMPLETE ===");
    Ok(())
}

async fn prove_shared_rate_limit(pard: &Client, gh: &Client) -> Result<(), Error> {
    println!("\n=== 1. SHARED RATE LIMIT (pard OAuth vs gh OAuth) ===");
    let before = pard.rate_limit().await?;
    println!(
        "before (via pard): core={}/{} graphql={}/{}",
        before.core_used, before.core_limit, before.graphql_used, before.graphql_limit
    );

    // Make 2 REST calls with gh (simulating an agent).
    let _ = gh
        .rest(reqwest::Method::GET, "/repos/kuxyy/pard", &[], None)
        .await?;
    let _ = gh
        .rest(reqwest::Method::GET, "/repos/kuxyy/pard/labels", &[], None)
        .await?;
    let after_rest = pard.rate_limit().await?;
    println!(
        "after 2 gh REST calls (via pard): core_delta=+{} graphql_delta=+{}",
        after_rest.core_used.saturating_sub(before.core_used),
        after_rest.graphql_used.saturating_sub(before.graphql_used),
    );

    // Make 3 GraphQL queries with gh (GitHub GraphQL alternates between two internal counters,
    // so multiple queries guarantee the counter observed by `pard` moves too).
    let mut gh_gql_used = Vec::new();
    for _ in 0..3 {
        let (_, _, gql) = gh
            .graphql(
                "query { viewer { login } rateLimit { cost used remaining } }",
                json!({}),
            )
            .await?;
        gh_gql_used.push(gql["data"]["rateLimit"]["used"].as_u64().unwrap_or(0));
    }
    let (_, _, pard_gql) = pard
        .graphql(
            "query { viewer { login } rateLimit { cost used remaining } }",
            json!({}),
        )
        .await?;
    let after_gql = pard.rate_limit().await?;
    println!(
        "after 3 gh GraphQL queries (gh rateLimit.used={gh_gql_used:?}, pard next used={}): core_delta=+{} graphql_delta=+{}",
        pard_gql["data"]["rateLimit"]["used"],
        after_gql.core_used.saturating_sub(after_rest.core_used),
        after_gql
            .graphql_used
            .saturating_sub(after_rest.graphql_used),
    );
    Ok(())
}

async fn prove_notifications(pard: &Client, gh: &Client) -> Result<(), Error> {
    println!("\n=== 2. NOTIFICATIONS (scopes, X-Poll-Interval, 304) ===");
    // gh token has repo, workflow, read:org, gist — NO notifications scope.
    let gh_resp = gh
        .rest(reqwest::Method::GET, "/notifications?per_page=5", &[], None)
        .await?;
    println!(
        "gh token (no notifications scope) GET /notifications -> status={} x-accepted-oauth-scopes={:?} body={}",
        gh_resp.status,
        hdr(&gh_resp.headers, "x-accepted-oauth-scopes"),
        gh_resp.body.chars().take(160).collect::<String>()
    );

    let before = pard.rate_limit().await?;
    let first = pard
        .rest(
            reqwest::Method::GET,
            "/notifications?all=true&per_page=10",
            &[],
            None,
        )
        .await?;
    let after_first = pard.rate_limit().await?;
    let last_mod = hdr(&first.headers, "last-modified").map(str::to_string);
    let etag = hdr(&first.headers, "etag").map(str::to_string);
    let poll_interval = hdr(&first.headers, "x-poll-interval").map(str::to_string);
    let threads: Value = serde_json::from_str(&first.body).unwrap_or(Value::Null);
    let count = threads.as_array().map_or(0, Vec::len);
    println!(
        "pard token GET /notifications -> status={} count={} X-Poll-Interval={:?} Last-Modified={:?} ETag={:?} core_delta=+{}",
        first.status,
        count,
        poll_interval,
        last_mod,
        etag,
        after_first.core_used.saturating_sub(before.core_used)
    );

    if let Some(lm) = &last_mod {
        let before_304 = pard.rate_limit().await?;
        let second = pard
            .rest(
                reqwest::Method::GET,
                "/notifications?all=true&per_page=10",
                &[("If-Modified-Since", lm.as_str())],
                None,
            )
            .await?;
        let after_304 = pard.rate_limit().await?;
        println!(
            "pard token GET /notifications?all=true (If-Modified-Since) -> status={} X-Poll-Interval={:?} core_delta=+{}",
            second.status,
            hdr(&second.headers, "x-poll-interval"),
            after_304.core_used.saturating_sub(before_304.core_used)
        );
    }
    if let Some(tag) = &etag {
        let before_304 = pard.rate_limit().await?;
        let second = pard
            .rest(
                reqwest::Method::GET,
                "/notifications?all=true&per_page=10",
                &[("If-None-Match", tag.as_str())],
                None,
            )
            .await?;
        let after_304 = pard.rate_limit().await?;
        println!(
            "pard token GET /notifications?all=true (If-None-Match) -> status={} X-Poll-Interval={:?} core_delta=+{}",
            second.status,
            hdr(&second.headers, "x-poll-interval"),
            after_304.core_used.saturating_sub(before_304.core_used)
        );
    }
    // Also test default GET /notifications (all=false) with If-Modified-Since and If-None-Match.
    let unread_first = pard
        .rest(
            reqwest::Method::GET,
            "/notifications?per_page=10",
            &[],
            None,
        )
        .await?;
    if let Some(lm) = hdr(&unread_first.headers, "last-modified") {
        let b = pard.rate_limit().await?;
        let r = pard
            .rest(
                reqwest::Method::GET,
                "/notifications?per_page=10",
                &[("If-Modified-Since", lm)],
                None,
            )
            .await?;
        let a = pard.rate_limit().await?;
        println!(
            "pard token GET /notifications (all=false, If-Modified-Since) -> status={} X-Poll-Interval={:?} core_delta=+{}",
            r.status,
            hdr(&r.headers, "x-poll-interval"),
            a.core_used.saturating_sub(b.core_used)
        );
    }
    if let Some(tag) = hdr(&unread_first.headers, "etag") {
        let b = pard.rate_limit().await?;
        let r = pard
            .rest(
                reqwest::Method::GET,
                "/notifications?per_page=10",
                &[("If-None-Match", tag)],
                None,
            )
            .await?;
        let a = pard.rate_limit().await?;
        println!(
            "pard token GET /notifications (all=false, If-None-Match) -> status={} X-Poll-Interval={:?} core_delta=+{}",
            r.status,
            hdr(&r.headers, "x-poll-interval"),
            a.core_used.saturating_sub(b.core_used)
        );
    }

    // Safely test PATCH /notifications/threads/{id} on an already-read thread with BOTH pard and gh!
    if let Some(read_thread) = threads
        .as_array()
        .and_then(|arr| arr.iter().find(|t| t["unread"].as_bool() == Some(false)))
        && let Some(id) = read_thread["id"].as_str()
    {
        let gh_patch = gh
            .rest(
                reqwest::Method::PATCH,
                &format!("/notifications/threads/{id}"),
                &[],
                None,
            )
            .await?;
        println!(
            "gh   token (no notifications scope) PATCH /notifications/threads/{id} -> status={}",
            gh_patch.status
        );
        let before_patch = pard.rate_limit().await?;
        let patch = pard
            .rest(
                reqwest::Method::PATCH,
                &format!("/notifications/threads/{id}"),
                &[],
                None,
            )
            .await?;
        let after_patch = pard.rate_limit().await?;
        println!(
            "pard token PATCH /notifications/threads/{id} (already read) -> status={} body_len={} core_delta=+{}",
            patch.status,
            patch.body.len(),
            after_patch.core_used.saturating_sub(before_patch.core_used)
        );
    }
    Ok(())
}

async fn prove_304_free(pard: &Client, owner: &str, repo: &str) -> Result<(), Error> {
    println!("\n=== 3. 304 NOT MODIFIED COST ACROSS ENDPOINTS ({owner}/{repo}) ===");
    // Discover default branch HEAD SHA for check-runs & git tree checks.
    let repo_info = pard
        .rest(
            reqwest::Method::GET,
            &format!("/repos/{owner}/{repo}"),
            &[],
            None,
        )
        .await?;
    let repo_json: Value = serde_json::from_str(&repo_info.body)?;
    let default_branch = repo_json["default_branch"].as_str().unwrap_or("main");
    let commit_info = pard
        .rest(
            reqwest::Method::GET,
            &format!("/repos/{owner}/{repo}/commits/{default_branch}"),
            &[],
            None,
        )
        .await?;
    let head_sha = serde_json::from_str::<Value>(&commit_info.body)?["sha"]
        .as_str()
        .unwrap_or("HEAD")
        .to_string();

    let endpoints = [
        (
            "pulls",
            format!("/repos/{owner}/{repo}/pulls?state=all&per_page=30"),
        ),
        (
            "actions/runs",
            format!("/repos/{owner}/{repo}/actions/runs?per_page=30"),
        ),
        (
            "releases",
            format!("/repos/{owner}/{repo}/releases?per_page=30"),
        ),
        (
            "events",
            format!("/repos/{owner}/{repo}/events?per_page=30"),
        ),
        (
            "git/trees?recursive=1",
            format!("/repos/{owner}/{repo}/git/trees/{default_branch}?recursive=1"),
        ),
        (
            "commits/check-runs",
            format!("/repos/{owner}/{repo}/commits/{head_sha}/check-runs?per_page=30"),
        ),
    ];

    for (label, path) in endpoints {
        let r1 = pard.rest(reqwest::Method::GET, &path, &[], None).await?;
        let etag = hdr(&r1.headers, "etag").map(str::to_string);
        let poll = hdr(&r1.headers, "x-poll-interval").map(str::to_string);
        if let Some(tag) = etag {
            let before = pard.rate_limit().await?;
            let r2 = pard
                .rest(
                    reqwest::Method::GET,
                    &path,
                    &[("If-None-Match", tag.as_str())],
                    None,
                )
                .await?;
            let after = pard.rate_limit().await?;
            println!(
                "  {label:<22} 1st={} 2nd={} core_delta=+{} X-Poll-Interval={:?} ETag={tag}",
                r1.status,
                r2.status,
                after.core_used.saturating_sub(before.core_used),
                poll
            );
        } else {
            println!("  {label:<22} 1st={} NO ETAG", r1.status);
        }
    }
    Ok(())
}

async fn prove_pr_rollup_and_docs_cost(
    pard: &Client,
    owner: &str,
    repo: &str,
) -> Result<(), Error> {
    println!("\n=== 4. statusCheckRollup (50 OPEN PRs) & docs/ TREE COST ===");

    // Test 50 open PRs on large public repos (cli/cli and microsoft/vscode).
    let targets = [("cli", "cli"), ("microsoft", "vscode")];
    for (o, r) in targets {
        let q_light = r#"
        query($owner: String!, $repo: String!) {
          rateLimit { cost remaining used }
          repository(owner: $owner, name: $repo) {
            pullRequests(first: 50, states: OPEN, orderBy: { field: UPDATED_AT, direction: DESC }) {
              totalCount
              nodes {
                id number title isDraft updatedAt reviewDecision headRefName baseRefName
                author { login }
                labels(first: 10) { nodes { name color } }
                commits(last: 1) {
                  nodes { commit { oid statusCheckRollup { state } } }
                }
              }
            }
          }
        }"#;
        let (s1, _, v1) = pard
            .graphql(q_light, json!({ "owner": o, "repo": r }))
            .await?;
        let pr_count = v1["data"]["repository"]["pullRequests"]["nodes"]
            .as_array()
            .map_or(0, Vec::len);
        let total_open = v1["data"]["repository"]["pullRequests"]["totalCount"]
            .as_u64()
            .unwrap_or(0);
        println!(
            "  {o}/{r} 50 PRs (state only, open={total_open}, got={pr_count}): status={s1} cost={}",
            v1["data"]["rateLimit"]["cost"]
        );

        let q_contexts_20 = r#"
        query($owner: String!, $repo: String!) {
          rateLimit { cost remaining used }
          repository(owner: $owner, name: $repo) {
            pullRequests(first: 50, states: OPEN, orderBy: { field: UPDATED_AT, direction: DESC }) {
              nodes {
                id number updatedAt reviewDecision
                commits(last: 1) {
                  nodes {
                    commit {
                      statusCheckRollup {
                        state
                        contexts(first: 20) {
                          totalCount
                          nodes {
                            __typename
                            ... on CheckRun { name status conclusion }
                            ... on StatusContext { context state }
                          }
                        }
                      }
                    }
                  }
                }
              }
            }
          }
        }"#;
        let (s2, _, v2) = pard
            .graphql(q_contexts_20, json!({ "owner": o, "repo": r }))
            .await?;
        println!(
            "  {o}/{r} 50 PRs (rollup + contexts(20)): status={s2} cost={} errors={}",
            v2["data"]["rateLimit"]["cost"],
            v2.get("errors").is_some()
        );

        let q_heavy = r#"
        query($owner: String!, $repo: String!) {
          rateLimit { cost remaining used }
          repository(owner: $owner, name: $repo) {
            pullRequests(first: 50, states: OPEN, orderBy: { field: UPDATED_AT, direction: DESC }) {
              nodes {
                id number updatedAt reviewDecision
                reviews(first: 20) { nodes { state author { login } } }
                reviewRequests(first: 10) { nodes { requestedReviewer { __typename ... on User { login } } } }
                closingIssuesReferences(first: 10) { nodes { number } }
                commits(last: 1) {
                  nodes {
                    commit {
                      statusCheckRollup {
                        state
                        contexts(first: 100) {
                          totalCount
                          nodes {
                            __typename
                            ... on CheckRun { name status conclusion }
                            ... on StatusContext { context state }
                          }
                        }
                      }
                    }
                  }
                }
              }
            }
          }
        }"#;
        let (s3, _, v3) = pard
            .graphql(q_heavy, json!({ "owner": o, "repo": r }))
            .await?;
        println!(
            "  {o}/{r} 50 PRs (heavy: contexts(100)+reviews+requests+closing): status={s3} cost={} errors={}",
            v3["data"]["rateLimit"]["cost"],
            v3.get("errors").is_some()
        );
    }

    // docs/ tree cost: GraphQL vs REST git/trees recursive on kuxyy/pard and vercel/next.js.
    for (o, r, expr) in [
        (owner, repo, "HEAD:docs"),
        ("cli", "cli", "HEAD:docs"),
        ("vercel", "next.js", "HEAD:docs"),
    ] {
        let q_tree = r#"
        query($owner: String!, $repo: String!, $expr: String!) {
          rateLimit { cost remaining used }
          repository(owner: $owner, name: $repo) {
            object(expression: $expr) {
              ... on Tree {
                oid
                entries {
                  name type oid
                  object {
                    ... on Blob { byteSize }
                    ... on Tree {
                      entries { name type oid }
                    }
                  }
                }
              }
            }
          }
        }"#;
        let (sg, _, vg) = pard
            .graphql(q_tree, json!({ "owner": o, "repo": r, "expr": expr }))
            .await?;
        let top_entries = vg["data"]["repository"]["object"]["entries"]
            .as_array()
            .map_or(0, Vec::len);

        let before = pard.rate_limit().await?;
        let rest_tree = pard
            .rest(
                reqwest::Method::GET,
                &format!("/repos/{o}/{r}/git/trees/HEAD?recursive=1"),
                &[],
                None,
            )
            .await?;
        let after = pard.rate_limit().await?;
        let tree_json: Value = serde_json::from_str(&rest_tree.body).unwrap_or(Value::Null);
        let total_entries = tree_json["tree"].as_array().map_or(0, Vec::len);
        let md_docs = tree_json["tree"].as_array().map_or(0, |arr| {
            arr.iter()
                .filter(|e| {
                    e["path"]
                        .as_str()
                        .is_some_and(|p| p.starts_with("docs/") && p.ends_with(".md"))
                })
                .count()
        });
        let truncated = tree_json["truncated"].as_bool().unwrap_or(false);
        println!(
            "  docs tree {o}/{r}: GraphQL(2 levels) status={sg} cost={} top_entries={top_entries} | REST recursive status={} core_delta=+{} total_entries={total_entries} docs_md={md_docs} truncated={truncated} body_bytes={} ETag={:?}",
            vg["data"]["rateLimit"]["cost"],
            rest_tree.status,
            after.core_used.saturating_sub(before.core_used),
            rest_tree.body.len(),
            hdr(&rest_tree.headers, "etag")
        );
    }

    Ok(())
}

async fn prove_live_writes(
    pard: &Client,
    gh: &Client,
    owner: &str,
    repo_name: &str,
    clock: &SystemClock,
) -> Result<(), Error> {
    println!("\n=== 5. LIVE WRITES ON THROWAWAY REPO ({owner}/{repo_name}) ===");

    // Create private throwaway repo with auto_init=true.
    let create = pard
        .rest(
            reqwest::Method::POST,
            "/user/repos",
            &[],
            Some(&json!({
                "name": repo_name,
                "private": true,
                "auto_init": true,
                "description": "Temporary repo for pard milestone 6 API proof (safe to delete)"
            })),
        )
        .await?;
    if create.status != 201 && create.status != 422 {
        return Err(format!("create repo failed: {} {}", create.status, create.body).into());
    }
    println!("  throwaway repo create status={}", create.status);

    // Wait briefly for GitHub to finish initializing default branch.
    tokio::time::sleep(Duration::from_secs(3)).await;

    let result = run_throwaway_proofs(pard, gh, owner, repo_name, clock).await;

    // Attempt cleanup with pard or gh (if delete_repo scope is present).
    let del_pard = pard
        .rest(
            reqwest::Method::DELETE,
            &format!("/repos/{owner}/{repo_name}"),
            &[],
            None,
        )
        .await?;
    if del_pard.status == 204 {
        println!("  cleanup: deleted {owner}/{repo_name} via pard token (204)");
    } else {
        let del_gh = gh
            .rest(
                reqwest::Method::DELETE,
                &format!("/repos/{owner}/{repo_name}"),
                &[],
                None,
            )
            .await?;
        if del_gh.status == 204 {
            println!("  cleanup: deleted {owner}/{repo_name} via gh token (204)");
        } else {
            println!(
                "  cleanup: neither token has delete_repo scope (pard={}, gh={}). Delete {owner}/{repo_name} via `gh auth refresh -s delete_repo` or https://github.com/{owner}/{repo_name}/settings",
                del_pard.status, del_gh.status
            );
        }
    }

    result
}

async fn run_throwaway_proofs(
    pard: &Client,
    gh: &Client,
    owner: &str,
    repo_name: &str,
    clock: &SystemClock,
) -> Result<(), Error> {
    let full = format!("{owner}/{repo_name}");

    // Read repo node ID and HEAD OID.
    let (_, _, info) = pard
        .graphql(
            r#"query($owner: String!, $name: String!) {
              repository(owner: $owner, name: $name) {
                id
                defaultBranchRef { name target { oid } }
              }
            }"#,
            json!({ "owner": owner, "name": repo_name }),
        )
        .await?;
    let repo_id = info["data"]["repository"]["id"]
        .as_str()
        .ok_or("missing repo id")?
        .to_string();
    let default_branch = info["data"]["repository"]["defaultBranchRef"]["name"]
        .as_str()
        .unwrap_or("main")
        .to_string();
    let initial_oid = info["data"]["repository"]["defaultBranchRef"]["target"]["oid"]
        .as_str()
        .ok_or("missing head oid")?
        .to_string();
    println!("  repo_id={repo_id} default_branch={default_branch} head={initial_oid}");

    // 5a. createCommitOnBranch: add workflow + 2 docs files in 1 commit.
    let workflow_yml = r#"name: proof-ci
on:
  pull_request:
  workflow_dispatch:
    inputs:
      should_fail:
        description: 'Fail the second job'
        required: false
        default: 'false'
        type: choice
        options: ['false', 'true']
      sleep_seconds:
        description: 'Sleep duration for cancel test'
        required: false
        default: '0'
        type: string
jobs:
  quick:
    runs-on: ubuntu-latest
    steps:
      - name: Quick step
        run: echo "proof quick job ok"
  conditional:
    runs-on: ubuntu-latest
    if: github.event_name == 'workflow_dispatch'
    steps:
      - name: Optional sleep
        run: |
          if [ "${{ inputs.sleep_seconds }}" != "0" ] && [ -n "${{ inputs.sleep_seconds }}" ]; then
            sleep "${{ inputs.sleep_seconds }}"
          fi
      - name: Emit log and maybe fail
        run: |
          for i in $(seq 1 400); do
            echo "PROOF_LOG_LINE_$(printf '%04d' $i) padding_text_for_range_tail_verification_abcdef0123456789"
          done
          if [ "${{ inputs.should_fail }}" = "true" ]; then
            echo "PROOF_FINAL_FAILURE_MARKER_TAIL"
            exit 1
          fi
"#;

    let commit_mutation = r#"
    mutation($input: CreateCommitOnBranchInput!) {
      createCommitOnBranch(input: $input) {
        commit {
          oid
          committedDate
          messageHeadline
          tree { oid }
        }
      }
    }"#;

    // 5a-0. Test whether `pard` token (without `workflow` scope) can commit `.github/workflows/proof.yml`.
    let (_, _, c_wf_pard) = pard
        .graphql(
            commit_mutation,
            json!({
                "input": {
                    "branch": { "repositoryNameWithOwner": full, "branchName": default_branch },
                    "message": { "headline": "chore: try workflow commit without workflow scope" },
                    "expectedHeadOid": initial_oid,
                    "fileChanges": {
                        "additions": [
                            { "path": ".github/workflows/proof.yml", "contents": encode_base64(workflow_yml.as_bytes()) }
                        ]
                    }
                }
            }),
        )
        .await?;
    let oid_after_wf = if let Some(oid) =
        c_wf_pard["data"]["createCommitOnBranch"]["commit"]["oid"].as_str()
    {
        println!(
            "  5a. pard (no workflow scope) commit .github/workflows/proof.yml: SUCCEEDED oid={oid}"
        );
        oid.to_string()
    } else {
        println!(
            "  5a. pard (no workflow scope) commit .github/workflows/proof.yml: REFUSED errors={}",
            c_wf_pard["errors"]
        );
        // Commit workflow using `gh` token (which has `workflow` scope) so Actions proofs can run.
        let (_, _, c_wf_gh) = gh
            .graphql(
                commit_mutation,
                json!({
                    "input": {
                        "branch": { "repositoryNameWithOwner": full, "branchName": default_branch },
                        "message": { "headline": "chore: add proof workflow via gh (workflow scope)" },
                        "expectedHeadOid": initial_oid,
                        "fileChanges": {
                            "additions": [
                                { "path": ".github/workflows/proof.yml", "contents": encode_base64(workflow_yml.as_bytes()) }
                            ]
                        }
                    }
                }),
            )
            .await?;
        c_wf_gh["data"]["createCommitOnBranch"]["commit"]["oid"]
            .as_str()
            .ok_or_else(|| format!("gh workflow commit failed: {c_wf_gh}"))?
            .to_string()
    };

    // 5a-1. createCommitOnBranch with `pard` token: add 2 docs files in 1 commit.
    let before_c1 = pard.rate_limit().await?;
    let (_, _, c1) = pard
        .graphql(
            commit_mutation,
            json!({
                "input": {
                    "branch": { "repositoryNameWithOwner": full, "branchName": default_branch },
                    "message": { "headline": "docs: add initial proof docs" },
                    "expectedHeadOid": oid_after_wf,
                    "fileChanges": {
                        "additions": [
                            { "path": "docs/a.md", "contents": encode_base64(b"# Doc A\n\nInitial content.\n") },
                            { "path": "docs/b.md", "contents": encode_base64(b"# Doc B\n\nTo be deleted.\n") }
                        ]
                    }
                }
            }),
        )
        .await?;
    let after_c1 = pard.rate_limit().await?;
    let oid1 = c1["data"]["createCommitOnBranch"]["commit"]["oid"]
        .as_str()
        .ok_or_else(|| format!("commit 1 failed: {c1}"))?
        .to_string();
    println!(
        "  5a. createCommitOnBranch (2 docs via pard): oid={oid1} committedDate={} graphql_delta=+{}",
        c1["data"]["createCommitOnBranch"]["commit"]["committedDate"],
        after_c1.graphql_used.saturating_sub(before_c1.graphql_used)
    );

    // 5a-2. Edit docs/a.md + delete docs/b.md in one call + large file (200 KB) test.
    let mut big_doc = String::with_capacity(205_000);
    big_doc.push_str("# Large Document\n\n");
    for i in 0..2500 {
        big_doc.push_str(&format!(
            "Line {i:04}: This is a realistic markdown paragraph with **bold** and `code`.\n"
        ));
    }
    let before_c2 = pard.rate_limit().await?;
    let t_big = clock.now();
    let (_, _, c2) = pard
        .graphql(
            commit_mutation,
            json!({
                "input": {
                    "branch": { "repositoryNameWithOwner": full, "branchName": default_branch },
                    "message": { "headline": "docs: edit a, delete b, add 200KB doc" },
                    "expectedHeadOid": oid1,
                    "fileChanges": {
                        "additions": [
                            { "path": "docs/a.md", "contents": encode_base64(b"# Doc A\n\nUpdated content.\n") },
                            { "path": "docs/large.md", "contents": encode_base64(big_doc.as_bytes()) }
                        ],
                        "deletions": [
                            { "path": "docs/b.md" }
                        ]
                    }
                }
            }),
        )
        .await?;
    let after_c2 = pard.rate_limit().await?;
    let oid2 = c2["data"]["createCommitOnBranch"]["commit"]["oid"]
        .as_str()
        .ok_or_else(|| format!("commit 2 failed: {c2}"))?
        .to_string();
    println!(
        "  5a. createCommitOnBranch (edit+delete+{}B): oid={oid2} latency={}ms graphql_delta=+{}",
        big_doc.len(),
        elapsed_ms(clock, t_big),
        after_c2.graphql_used.saturating_sub(before_c2.graphql_used)
    );

    // 5a-3. Stale expectedHeadOid conflict check.
    let (_, _, conflict) = pard
        .graphql(
            commit_mutation,
            json!({
                "input": {
                    "branch": { "repositoryNameWithOwner": full, "branchName": default_branch },
                    "message": { "headline": "docs: should conflict" },
                    "expectedHeadOid": initial_oid,
                    "fileChanges": {
                        "additions": [
                            { "path": "docs/a.md", "contents": encode_base64(b"conflict\n") }
                        ]
                    }
                }
            }),
        )
        .await?;
    println!(
        "  5a. createCommitOnBranch stale expectedHeadOid error: {}",
        conflict["errors"]
    );

    // Prime events ETag before PR actions to measure /events latency.
    let ev_init = pard
        .rest(
            reqwest::Method::GET,
            &format!("/repos/{full}/events?per_page=30"),
            &[],
            None,
        )
        .await?;
    let mut events_etag = hdr(&ev_init.headers, "etag").map(str::to_string);
    let events_poll = hdr(&ev_init.headers, "x-poll-interval").map(str::to_string);
    println!(
        "  5c. initial /events status={} X-Poll-Interval={:?}",
        ev_init.status, events_poll
    );

    // 5b. Create branch, commit, open PR, measure PR.updatedAt before & after check finishes!
    let (_, _, ref_res) = pard
        .graphql(
            r#"mutation($repoId: ID!, $name: String!, $oid: GitObjectID!) {
              createRef(input: { repositoryId: $repoId, name: $name, oid: $oid }) {
                ref { id name target { oid } }
              }
            }"#,
            json!({ "repoId": repo_id, "name": "refs/heads/proof/pr-1", "oid": oid2 }),
        )
        .await?;
    let branch_ref_id = ref_res["data"]["createRef"]["ref"]["id"]
        .as_str()
        .ok_or_else(|| format!("createRef failed: {ref_res}"))?
        .to_string();

    let (_, _, c_pr) = pard
        .graphql(
            commit_mutation,
            json!({
                "input": {
                    "branch": { "repositoryNameWithOwner": full, "branchName": "proof/pr-1" },
                    "message": { "headline": "feat: change on PR branch" },
                    "expectedHeadOid": oid2,
                    "fileChanges": {
                        "additions": [
                            { "path": "docs/pr-change.md", "contents": encode_base64(b"# PR Change\n") }
                        ]
                    }
                }
            }),
        )
        .await?;
    let pr_head_oid = c_pr["data"]["createCommitOnBranch"]["commit"]["oid"]
        .as_str()
        .ok_or("missing pr head oid")?
        .to_string();

    let pr_open_time = clock.now();
    let (_, _, pr_created) = pard
        .graphql(
            r#"mutation($repoId: ID!, $base: String!, $head: String!, $title: String!, $body: String!) {
              createPullRequest(input: { repositoryId: $repoId, baseRefName: $base, headRefName: $head, title: $title, body: $body }) {
                pullRequest { id number state isDraft updatedAt headRefOid }
              }
            }"#,
            json!({
                "repoId": repo_id,
                "base": default_branch,
                "head": "proof/pr-1",
                "title": "Proof PR #1",
                "body": "Testing PR lifecycle and check completion updatedAt."
            }),
        )
        .await?;
    let pr_id = pr_created["data"]["createPullRequest"]["pullRequest"]["id"]
        .as_str()
        .ok_or_else(|| format!("createPullRequest failed: {pr_created}"))?
        .to_string();
    let pr_number = pr_created["data"]["createPullRequest"]["pullRequest"]["number"]
        .as_u64()
        .ok_or("missing pr number")?;
    let pr_updated_before_check =
        pr_created["data"]["createPullRequest"]["pullRequest"]["updatedAt"]
            .as_str()
            .unwrap_or("")
            .to_string();
    println!(
        "  5b. PR #{pr_number} created: id={pr_id} updatedAt(before check)={pr_updated_before_check}"
    );

    // Poll /events to measure latency of PullRequestEvent, and poll check-runs until completion.
    let mut pr_event_latency_ms: Option<i64> = None;
    let mut check_completed = false;
    for _ in 0..45 {
        tokio::time::sleep(Duration::from_secs(2)).await;

        if pr_event_latency_ms.is_none() {
            let extra: Vec<(&str, &str)> = events_etag
                .as_deref()
                .map(|t| vec![("If-None-Match", t)])
                .unwrap_or_default();
            let ev = pard
                .rest(
                    reqwest::Method::GET,
                    &format!("/repos/{full}/events?per_page=30"),
                    &extra,
                    None,
                )
                .await?;
            if ev.status == 200 {
                events_etag = hdr(&ev.headers, "etag").map(str::to_string);
                if let Ok(arr) = serde_json::from_str::<Value>(&ev.body)
                    && let Some(items) = arr.as_array()
                    && items
                        .iter()
                        .any(|e| e["type"].as_str() == Some("PullRequestEvent"))
                {
                    pr_event_latency_ms = Some(elapsed_ms(clock, pr_open_time));
                    println!(
                        "  5c. PullRequestEvent appeared in /events after {}ms",
                        pr_event_latency_ms.unwrap_or(0)
                    );
                }
            }
        }

        let cr = pard
            .rest(
                reqwest::Method::GET,
                &format!("/repos/{full}/commits/{pr_head_oid}/check-runs"),
                &[],
                None,
            )
            .await?;
        let cr_json: Value = serde_json::from_str(&cr.body)?;
        if let Some(runs) = cr_json["check_runs"].as_array()
            && !runs.is_empty()
            && runs
                .iter()
                .all(|r| r["status"].as_str() == Some("completed"))
        {
            println!(
                "  5b. PR check-run completed: name={} conclusion={} completed_at={}",
                runs[0]["name"], runs[0]["conclusion"], runs[0]["completed_at"]
            );
            check_completed = true;
            break;
        }
    }
    if !check_completed {
        println!("  5b. WARNING: PR check-run did not complete within 90s");
    }

    // Re-read PR updatedAt (GraphQL + REST) AFTER check completion!
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (_, _, pr_after_check) = pard
        .graphql(
            r#"query($id: ID!) { node(id: $id) { ... on PullRequest { updatedAt commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } } } }"#,
            json!({ "id": pr_id }),
        )
        .await?;
    let rest_pr_after = pard
        .rest(
            reqwest::Method::GET,
            &format!("/repos/{full}/pulls/{pr_number}"),
            &[],
            None,
        )
        .await?;
    let rest_pr_json: Value = serde_json::from_str(&rest_pr_after.body)?;
    println!(
        "  5b. PR.updatedAt BEFORE check={pr_updated_before_check} | AFTER check GraphQL={} REST={} rollup={}",
        pr_after_check["data"]["node"]["updatedAt"],
        rest_pr_json["updated_at"],
        pr_after_check["data"]["node"]["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"]
    );

    // Check if /events saw any check_run or workflow_run event.
    let ev_after_check = pard
        .rest(
            reqwest::Method::GET,
            &format!("/repos/{full}/events?per_page=30"),
            &[],
            None,
        )
        .await?;
    let ev_types: Vec<String> = serde_json::from_str::<Value>(&ev_after_check.body)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| e["type"].as_str().map(str::to_string))
        .collect();
    println!("  5c. /events types observed after check completion: {ev_types:?}");

    // 5b-2. PR mutations: review (COMMENT + own APPROVE), draft/ready, merge, deleteRef.
    let (_, _, rev_comment) = pard
        .graphql(
            r#"mutation($prId: ID!) {
              addPullRequestReview(input: { pullRequestId: $prId, event: COMMENT, body: "Proof review comment" }) {
                pullRequestReview { id state submittedAt pullRequest { updatedAt } }
              }
            }"#,
            json!({ "prId": pr_id }),
        )
        .await?;
    println!(
        "  5b. addPullRequestReview(COMMENT): review={}",
        rev_comment["data"]["addPullRequestReview"]["pullRequestReview"]
    );

    let (_, _, rev_approve) = pard
        .graphql(
            r#"mutation($prId: ID!) {
              addPullRequestReview(input: { pullRequestId: $prId, event: APPROVE, body: "Self approve test" }) {
                pullRequestReview { id state }
              }
            }"#,
            json!({ "prId": pr_id }),
        )
        .await?;
    println!(
        "  5b. addPullRequestReview(APPROVE on own PR) errors={}",
        rev_approve["errors"]
    );

    let (_, _, to_draft) = pard
        .graphql(
            r#"mutation($prId: ID!) {
              convertPullRequestToDraft(input: { pullRequestId: $prId }) {
                pullRequest { id isDraft state updatedAt }
              }
            }"#,
            json!({ "prId": pr_id }),
        )
        .await?;
    let (_, _, to_ready) = pard
        .graphql(
            r#"mutation($prId: ID!) {
              markPullRequestReadyForReview(input: { pullRequestId: $prId }) {
                pullRequest { id isDraft state updatedAt }
              }
            }"#,
            json!({ "prId": pr_id }),
        )
        .await?;
    println!(
        "  5b. convertPullRequestToDraft={} | markPullRequestReadyForReview={}",
        to_draft["data"]["convertPullRequestToDraft"]["pullRequest"],
        to_ready["data"]["markPullRequestReadyForReview"]["pullRequest"]
    );

    // Merge PR with pard OAuth device-flow token!
    let before_merge = pard.rate_limit().await?;
    let (_, _, merged) = pard
        .graphql(
            r#"mutation($prId: ID!) {
              mergePullRequest(input: { pullRequestId: $prId, mergeMethod: SQUASH }) {
                pullRequest { id state merged mergedAt updatedAt mergeCommit { oid } }
              }
            }"#,
            json!({ "prId": pr_id }),
        )
        .await?;
    let after_merge = pard.rate_limit().await?;
    let rest_after_merge = pard
        .rest(
            reqwest::Method::GET,
            &format!("/repos/{full}/pulls/{pr_number}"),
            &[],
            None,
        )
        .await?;
    let rest_merged_json: Value = serde_json::from_str(&rest_after_merge.body)?;
    println!(
        "  5b. mergePullRequest (OAuth device-flow): resp={} | REST updated_at={} | graphql_delta=+{}",
        merged["data"]["mergePullRequest"]["pullRequest"],
        rest_merged_json["updated_at"],
        after_merge
            .graphql_used
            .saturating_sub(before_merge.graphql_used)
    );

    // Delete branch with deleteRef.
    let (_, _, del_ref) = pard
        .graphql(
            r#"mutation($refId: ID!) { deleteRef(input: { refId: $refId }) { clientMutationId } }"#,
            json!({ "refId": branch_ref_id }),
        )
        .await?;
    println!("  5b. deleteRef errors={:?}", del_ref.get("errors"));

    // 5d. Actions: workflow_dispatch (with failing job), job log Range tail, rerun-failed-jobs, created>= filter, cancel.
    let dispatch_t = clock.now();
    let dispatch = pard
        .rest(
            reqwest::Method::POST,
            &format!("/repos/{full}/actions/workflows/proof.yml/dispatches"),
            &[],
            Some(&json!({
                "ref": default_branch,
                "inputs": { "should_fail": "true", "sleep_seconds": "0" }
            })),
        )
        .await?;
    println!(
        "  5d. workflow_dispatch (OAuth device-flow) -> status={} body_len={}",
        dispatch.status,
        dispatch.body.len()
    );

    // Wait for the dispatched run to appear and complete (failing).
    let mut dispatched_run_id: Option<u64> = None;
    let mut dispatched_created_at: Option<String> = None;
    let mut run_appear_ms: Option<i64> = None;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let runs_resp = pard
            .rest(
                reqwest::Method::GET,
                &format!("/repos/{full}/actions/runs?event=workflow_dispatch&per_page=5"),
                &[],
                None,
            )
            .await?;
        let runs_json: Value = serde_json::from_str(&runs_resp.body)?;
        if let Some(run) = runs_json["workflow_runs"]
            .as_array()
            .and_then(|a| a.first())
        {
            let id = run["id"].as_u64();
            if run_appear_ms.is_none() {
                run_appear_ms = Some(elapsed_ms(clock, dispatch_t));
                println!(
                    "  5d. dispatched run {:?} appeared after {}ms (status={})",
                    id,
                    run_appear_ms.unwrap_or(0),
                    run["status"]
                );
            }
            if run["status"].as_str() == Some("completed") {
                dispatched_run_id = id;
                dispatched_created_at = run["created_at"].as_str().map(str::to_string);
                println!(
                    "  5d. dispatched run completed: id={:?} conclusion={} created_at={} updated_at={}",
                    id, run["conclusion"], run["created_at"], run["updated_at"]
                );
                break;
            }
        }
    }

    if let Some(run_id) = dispatched_run_id {
        // Find the failed job and test log tail with HTTP Range!
        let jobs_resp = pard
            .rest(
                reqwest::Method::GET,
                &format!("/repos/{full}/actions/runs/{run_id}/jobs"),
                &[],
                None,
            )
            .await?;
        let jobs_json: Value = serde_json::from_str(&jobs_resp.body)?;
        if let Some(failed_job) = jobs_json["jobs"].as_array().and_then(|arr| {
            arr.iter()
                .find(|j| j["conclusion"].as_str() == Some("failure"))
        }) && let Some(job_id) = failed_job["id"].as_u64()
        {
            let log_redir = pard
                .rest_no_redirect(&format!("/repos/{full}/actions/jobs/{job_id}/logs"))
                .await?;
            let location = hdr(&log_redir.headers, "location").map(str::to_string);
            println!(
                "  5d. job {job_id} /logs (no-redirect): status={} has_location={}",
                log_redir.status,
                location.is_some()
            );
            if let Some(signed_url) = location {
                let raw_http = reqwest::Client::builder().user_agent(USER_AGENT).build()?;
                let head = raw_http.head(&signed_url).send().await?;
                let content_len =
                    hdr(head.headers(), "content-length").and_then(|s| s.parse::<u64>().ok());
                println!(
                    "  5d. signed job log HEAD: status={} content-length={content_len:?} accept-ranges={:?} content-type={:?}",
                    head.status().as_u16(),
                    hdr(head.headers(), "accept-ranges"),
                    hdr(head.headers(), "content-type")
                );
                let tail = raw_http
                    .get(&signed_url)
                    .header(header::RANGE, "bytes=-2048")
                    .send()
                    .await?;
                let tail_status = tail.status().as_u16();
                let content_range = hdr(tail.headers(), "content-range").map(str::to_string);
                let tail_text = tail.text().await?;
                let has_marker = tail_text.contains("PROOF_FINAL_FAILURE_MARKER_TAIL");
                println!(
                    "  5d. signed job log suffix Range(bytes=-2048): status={tail_status} content-range={content_range:?} bytes={} contains_failure_marker={has_marker}",
                    tail_text.len()
                );
                if let Some(total) = content_len
                    && total > 0
                {
                    let start = total.saturating_sub(2048);
                    let end = total - 1;
                    let explicit = raw_http
                        .get(&signed_url)
                        .header(header::RANGE, format!("bytes={start}-{end}"))
                        .send()
                        .await?;
                    let exp_status = explicit.status().as_u16();
                    let exp_range = hdr(explicit.headers(), "content-range").map(str::to_string);
                    let exp_text = explicit.text().await?;
                    println!(
                        "  5d. signed job log explicit Range(bytes={start}-{end}): status={exp_status} content-range={exp_range:?} bytes={} contains_failure_marker={}",
                        exp_text.len(),
                        exp_text.contains("PROOF_FINAL_FAILURE_MARKER_TAIL")
                    );
                }
            }
        }

        // Wait 3s, record cutoff timestamp, then call rerun-failed-jobs and test `created>=`!
        tokio::time::sleep(Duration::from_secs(3)).await;
        let rerun = pard
            .rest(
                reqwest::Method::POST,
                &format!("/repos/{full}/actions/runs/{run_id}/rerun-failed-jobs"),
                &[],
                None,
            )
            .await?;
        println!(
            "  5d. rerun-failed-jobs (OAuth device-flow): status={} body={}",
            rerun.status, rerun.body
        );
        tokio::time::sleep(Duration::from_secs(4)).await;

        let after_rerun = pard
            .rest(
                reqwest::Method::GET,
                &format!("/repos/{full}/actions/runs/{run_id}"),
                &[],
                None,
            )
            .await?;
        let ar_json: Value = serde_json::from_str(&after_rerun.body)?;
        println!(
            "  5d. run {run_id} after rerun: created_at={} run_started_at={} updated_at={} run_attempt={} status={}",
            ar_json["created_at"],
            ar_json["run_started_at"],
            ar_json["updated_at"],
            ar_json["run_attempt"],
            ar_json["status"]
        );

        // Filter created>= using run_started_at (which is AFTER original created_at!).
        if let Some(started_after) = ar_json["run_started_at"].as_str() {
            let filtered = pard
                .rest(
                    reqwest::Method::GET,
                    &format!("/repos/{full}/actions/runs?created=>={started_after}"),
                    &[],
                    None,
                )
                .await?;
            let fj: Value = serde_json::from_str(&filtered.body)?;
            let found_rerun = fj["workflow_runs"]
                .as_array()
                .is_some_and(|arr| arr.iter().any(|r| r["id"].as_u64() == Some(run_id)));
            println!(
                "  5d. created>={started_after} (original created_at={dispatched_created_at:?}): total_count={} includes_rerun={found_rerun}",
                fj["total_count"]
            );
        }

        // Cancel the in-progress rerun (or dispatch a sleeping run and cancel it).
        let cancel = pard
            .rest(
                reqwest::Method::POST,
                &format!("/repos/{full}/actions/runs/{run_id}/cancel"),
                &[],
                None,
            )
            .await?;
        println!(
            "  5d. cancel run {run_id} (OAuth device-flow): status={} body={}",
            cancel.status, cancel.body
        );
    }

    // 5e. Releases: generate-notes, create draft, edit & publish, delete.
    let gen_notes = pard
        .rest(
            reqwest::Method::POST,
            &format!("/repos/{full}/releases/generate-notes"),
            &[],
            Some(&json!({
                "tag_name": "v0.1.0-proof",
                "target_commitish": default_branch
            })),
        )
        .await?;
    println!(
        "  5e. releases/generate-notes: status={} body={}",
        gen_notes.status,
        gen_notes.body.chars().take(180).collect::<String>()
    );

    let draft_rel = pard
        .rest(
            reqwest::Method::POST,
            &format!("/repos/{full}/releases"),
            &[],
            Some(&json!({
                "tag_name": "v0.1.0-proof",
                "target_commitish": default_branch,
                "name": "v0.1.0-proof",
                "body": "Draft release notes",
                "draft": true
            })),
        )
        .await?;
    let draft_json: Value = serde_json::from_str(&draft_rel.body)?;
    let rel_id = draft_json["id"].as_u64();
    println!(
        "  5e. create draft release: status={} id={rel_id:?} draft={} created_at={}",
        draft_rel.status, draft_json["draft"], draft_json["created_at"]
    );

    if let Some(id) = rel_id {
        let pub_rel = pard
            .rest(
                reqwest::Method::PATCH,
                &format!("/repos/{full}/releases/{id}"),
                &[],
                Some(&json!({
                    "body": "Published release notes",
                    "draft": false
                })),
            )
            .await?;
        let pub_json: Value = serde_json::from_str(&pub_rel.body)?;
        let read_rel = pard
            .rest(
                reqwest::Method::GET,
                &format!("/repos/{full}/releases/{id}"),
                &[],
                None,
            )
            .await?;
        let read_json: Value = serde_json::from_str(&read_rel.body)?;
        println!(
            "  5e. publish release: status={} draft={} published_at={} matches_read={}",
            pub_rel.status,
            pub_json["draft"],
            pub_json["published_at"],
            pub_json["published_at"] == read_json["published_at"]
                && pub_json["body"] == read_json["body"]
        );
        let del_rel = pard
            .rest(
                reqwest::Method::DELETE,
                &format!("/repos/{full}/releases/{id}"),
                &[],
                None,
            )
            .await?;
        println!("  5e. delete release: status={}", del_rel.status);
    }

    Ok(())
}

async fn prove_ten_repo_budget(
    pard: &Client,
    gh: &Client,
    clock: &SystemClock,
) -> Result<(), Error> {
    println!("\n=== 6. 10-REPO + LARGE-REPO RATE-LIMIT MEASUREMENT ===");

    // Discover up to 10 most recently pushed repos of the signed-in account.
    let my_repos_resp = pard
        .rest(
            reqwest::Method::GET,
            "/user/repos?sort=pushed&per_page=10&affiliation=owner,collaborator",
            &[],
            None,
        )
        .await?;
    let my_repos: Vec<(String, String)> = serde_json::from_str::<Value>(&my_repos_resp.body)?
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            let full = r["full_name"].as_str()?;
            let (o, n) = full.split_once('/')?;
            Some((o.to_string(), n.to_string()))
        })
        .collect();
    println!(
        "  account active repos ({}): {:?}",
        my_repos.len(),
        my_repos
    );

    // Measure 1 cold cycle (200) + 1 warm cycle (304) across the 10 account repos,
    // with gh making 10 parallel agent-like calls in the same window.
    let mut etags: BTreeMap<String, String> = BTreeMap::new();
    let t0 = clock.now();
    let b0 = pard.rate_limit().await?;
    for (o, r) in &my_repos {
        for suffix in [
            "pulls?state=open&per_page=100",
            "actions/runs?per_page=30",
            "releases?per_page=30",
            "events?per_page=30",
        ] {
            let path = format!("/repos/{o}/{r}/{suffix}");
            let resp = pard.rest(reqwest::Method::GET, &path, &[], None).await?;
            if let Some(tag) = hdr(&resp.headers, "etag") {
                etags.insert(path, tag.to_string());
            }
        }
    }
    let b1 = pard.rate_limit().await?;
    println!(
        "  10 account repos COLD cycle (4 endpoints x {} repos): core_delta=+{} ({}ms)",
        my_repos.len(),
        b1.core_used.saturating_sub(b0.core_used),
        elapsed_ms(clock, t0)
    );

    // Warm cycle (If-None-Match) + simulated agent (5 gh REST calls).
    let t1 = clock.now();
    let b2 = pard.rate_limit().await?;
    let mut hits_304 = 0u32;
    let mut hits_200 = 0u32;
    for (path, tag) in &etags {
        let resp = pard
            .rest(
                reqwest::Method::GET,
                path,
                &[("If-None-Match", tag.as_str())],
                None,
            )
            .await?;
        if resp.status == 304 {
            hits_304 += 1;
        } else {
            hits_200 += 1;
        }
    }
    let b3 = pard.rate_limit().await?;
    for _ in 0..5 {
        let _ = gh
            .rest(reqwest::Method::GET, "/repos/kuxyy/pard", &[], None)
            .await?;
    }
    let b4 = pard.rate_limit().await?;
    println!(
        "  10 account repos WARM cycle: 304={hits_304} 200={hits_200} pard_core_delta=+{} ({}ms) | +5 gh agent calls -> total_core_delta=+{}",
        b3.core_used.saturating_sub(b2.core_used),
        elapsed_ms(clock, t1),
        b4.core_used.saturating_sub(b2.core_used)
    );

    // Stress test: 10 large public repos (cold + warm + GraphQL 50-PR rollup).
    let mut large_etags: BTreeMap<String, String> = BTreeMap::new();
    let lb0 = pard.rate_limit().await?;
    for (o, r) in LARGE_PUBLIC_REPOS {
        for suffix in [
            "pulls?state=open&per_page=100",
            "actions/runs?per_page=30",
            "releases?per_page=30",
        ] {
            let path = format!("/repos/{o}/{r}/{suffix}");
            let resp = pard.rest(reqwest::Method::GET, &path, &[], None).await?;
            if let Some(tag) = hdr(&resp.headers, "etag") {
                large_etags.insert(path, tag.to_string());
            }
        }
    }
    let lb1 = pard.rate_limit().await?;
    let mut l304 = 0u32;
    let mut l200 = 0u32;
    for (path, tag) in &large_etags {
        let resp = pard
            .rest(
                reqwest::Method::GET,
                path,
                &[("If-None-Match", tag.as_str())],
                None,
            )
            .await?;
        if resp.status == 304 {
            l304 += 1;
        } else {
            l200 += 1;
        }
    }
    let lb2 = pard.rate_limit().await?;

    // GraphQL rollup across all 10 large repos (1 query per repo, 50 open PRs with rollup state).
    let mut gql_total_cost = 0u64;
    let mut total_prs_read = 0usize;
    let q_rollup = r#"
    query($owner: String!, $repo: String!) {
      rateLimit { cost }
      repository(owner: $owner, name: $repo) {
        pullRequests(first: 50, states: OPEN, orderBy: { field: UPDATED_AT, direction: DESC }) {
          nodes {
            id number updatedAt reviewDecision
            commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
          }
        }
      }
    }"#;
    for (o, r) in LARGE_PUBLIC_REPOS {
        let (_, _, v) = pard
            .graphql(q_rollup, json!({ "owner": o, "repo": r }))
            .await?;
        gql_total_cost += v["data"]["rateLimit"]["cost"].as_u64().unwrap_or(0);
        total_prs_read += v["data"]["repository"]["pullRequests"]["nodes"]
            .as_array()
            .map_or(0, Vec::len);
    }

    println!(
        "  10 LARGE public repos: COLD REST=+{} | WARM REST 304={l304} 200={l200} cost=+{} | GraphQL 50-PR rollup ({total_prs_read} PRs across 10 repos) total_cost={gql_total_cost} pts",
        lb1.core_used.saturating_sub(lb0.core_used),
        lb2.core_used.saturating_sub(lb1.core_used)
    );
    Ok(())
}
