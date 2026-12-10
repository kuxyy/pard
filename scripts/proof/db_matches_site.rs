//! Proof against the real GitHub, read-only: after the initial read, the database matches the
//! website (milestone 1, "How to check").
//!
//! The engine reads `kuxyy/pard` and the test Project "teste marco 0" into a fresh data directory
//! through the facade. Then this proof asks GitHub for the same data on its own, through GraphQL
//! (the engine reads issues and Project items through REST), and compares it with `cache.db`.
//! Nothing is written to GitHub. Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with the repo and project scopes> cargo run -p engine --example db_matches_site
//! For a quick check, `gh auth token` gives one. Exits with 1 on any mismatch.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use engine::clock::{Clock, SystemClock};
use engine::github::real::RealGithub;
use engine::model::RepoRef;
use engine::{Attention, Config, Deps, Engine, InitialPhase, InitialRead, Sources};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

const OWNER: &str = "kuxyy";
const REPO: &str = "pard";
const PROJECT_TITLE: &str = "teste marco 0";
/// The initial read of a small repository takes a few `advance` calls; this is a safety stop.
const MAX_ADVANCES: usize = 50;
/// The engine keeps only a Project's own fields (`github::real::PROJECT_FIELD_TYPES`).
const PROJECT_FIELD_TYPES: [&str; 5] = ["SINGLE_SELECT", "ITERATION", "TEXT", "NUMBER", "DATE"];

type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let dir = tempfile::tempdir()?;
    let project_id = engine_read(&token, dir.path()).await?;

    let cache = Connection::open_with_flags(
        dir.path().join("cache.db"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let site = Site::new(token);
    let mut diff = Vec::new();
    let issues = compare_issues(&site, &cache, &mut diff).await?;
    let items = compare_items(&site, &cache, &project_id, &mut diff).await?;

    if diff.is_empty() {
        println!(
            "match: {} issues ({} open, {} assignees not stored), {} links, {} Project items ({} field values)",
            issues.issues, issues.open, issues.assignees, issues.links, items.items, items.values
        );
        Ok(())
    } else {
        println!("{} differences:", diff.len());
        for line in &diff {
            println!("  {line}");
        }
        std::process::exit(1);
    }
}

/// Runs the engine until the initial read of every scope is done. Returns the Project's id.
async fn engine_read(token: &str, dir: &std::path::Path) -> Result<String, Error> {
    let clock = Arc::new(SystemClock);
    let engine = Engine::open(
        Config {
            data_dir: dir.to_path_buf(),
        },
        Deps {
            github: Arc::new(RealGithub::new(token.to_string())),
            clock: clock.clone(),
        },
    )?;
    let available = engine.available().await?;
    let project = available
        .projects
        .iter()
        .find(|p| p.owner == OWNER && p.title == PROJECT_TITLE)
        .ok_or("the test Project is not in the picker list")?;
    println!("Project {PROJECT_TITLE:?}: {}", project.id);
    engine
        .set_sources(Sources {
            repos: vec![RepoRef::new(OWNER, REPO)],
            projects: vec![project.id.clone()],
        })
        .await?;

    let latest: Arc<Mutex<Vec<InitialRead>>> = Arc::default();
    let kept = latest.clone();
    engine
        .on_initial_read(Arc::new(move |all: &[InitialRead]| {
            if let Ok(mut latest) = kept.lock() {
                *latest = all.to_vec();
            }
        }))
        .await;

    for _ in 0..MAX_ADVANCES {
        let advanced = engine.advance(Attention::Focused).await;
        for failure in &advanced.failed {
            println!("failed: {} ({:?})", failure.what, failure.cause);
        }
        let reads = latest.lock().map(|l| l.clone()).unwrap_or_default();
        let done = !reads.is_empty() && reads.iter().all(|r| r.phase == InitialPhase::Done);
        if done {
            for read in &reads {
                println!(
                    "initial read of {}: {} pages, {} items",
                    read.what, read.pages, read.items
                );
            }
            println!(
                "spent in the last hour: {:?}",
                engine.spent_last_hour().await
            );
            return Ok(project.id.clone());
        }
        let wait = (advanced.next_wake.0 - clock.now().0).clamp(0, 60_000);
        tokio::time::sleep(Duration::from_millis(u64::try_from(wait)?)).await;
    }
    Err("the initial read did not finish".into())
}

/// GitHub's GraphQL API, called directly: independent of the engine's adapter.
struct Site {
    http: reqwest::Client,
    token: String,
}

impl Site {
    fn new(token: String) -> Site {
        Site {
            http: reqwest::Client::new(),
            token,
        }
    }

    async fn graphql(&self, query: &str, variables: Value) -> Result<Value, Error> {
        let answer: Value = self
            .http
            .post("https://api.github.com/graphql")
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        if let Some(errors) = answer.get("errors") {
            return Err(format!("GraphQL errors: {errors}").into());
        }
        Ok(answer["data"].clone())
    }
}

const ISSUES_QUERY: &str = "query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 50, after: $after) {
      pageInfo { hasNextPage endCursor }
      nodes {
        id number title body state updatedAt
        labels(first: 100) { nodes { name } }
        assignees(first: 100) { totalCount }
        subIssues(first: 100) { nodes { id } }
        blockedBy(first: 100) { nodes { id } }
      }
    }
  }
}";

const ITEMS_QUERY: &str = "query($id: ID!, $after: String) {
  node(id: $id) {
    ... on ProjectV2 {
      items(first: 50, after: $after) {
        pageInfo { hasNextPage endCursor }
        nodes {
          id type updatedAt
          content { ... on Issue { id } ... on PullRequest { id } }
          fieldValues(first: 50) {
            nodes {
              __typename
              ... on ProjectV2ItemFieldSingleSelectValue { name field { ...F } }
              ... on ProjectV2ItemFieldIterationValue { title field { ...F } }
              ... on ProjectV2ItemFieldTextValue { text field { ...F } }
              ... on ProjectV2ItemFieldNumberValue { number field { ...F } }
              ... on ProjectV2ItemFieldDateValue { date field { ...F } }
            }
          }
        }
      }
    }
  }
}
fragment F on ProjectV2FieldConfiguration { ... on ProjectV2FieldCommon { name dataType } }";

/// Every node of a paged connection found at `path` in the answer.
async fn all_nodes(
    site: &Site,
    query: &str,
    variables: Value,
    path: &[&str],
) -> Result<Vec<Value>, Error> {
    let mut nodes = Vec::new();
    let mut after = Value::Null;
    loop {
        let mut vars = variables.clone();
        vars["after"] = after;
        let data = site.graphql(query, vars).await?;
        let connection = path.iter().fold(&data, |v, key| &v[*key]);
        let page = connection["nodes"]
            .as_array()
            .ok_or_else(|| format!("no nodes at {path:?}: {data}"))?;
        nodes.extend(page.iter().cloned());
        if connection["pageInfo"]["hasNextPage"].as_bool() != Some(true) {
            return Ok(nodes);
        }
        after = connection["pageInfo"]["endCursor"].clone();
    }
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn ids(v: &Value) -> BTreeSet<String> {
    v["nodes"]
        .as_array()
        .map(|a| a.iter().map(|n| text(&n["id"])).collect())
        .unwrap_or_default()
}

#[derive(Default)]
struct IssueCounts {
    issues: usize,
    open: usize,
    assignees: usize,
    links: usize,
}

#[derive(Debug, PartialEq)]
struct IssueRow {
    number: i64,
    title: String,
    body: String,
    state: String,
    labels: BTreeSet<String>,
    updated_at: String,
}

async fn compare_issues(
    site: &Site,
    cache: &Connection,
    diff: &mut Vec<String>,
) -> Result<IssueCounts, Error> {
    let nodes = all_nodes(
        site,
        ISSUES_QUERY,
        json!({ "owner": OWNER, "name": REPO }),
        &["repository", "issues"],
    )
    .await?;
    let mut counts = IssueCounts::default();
    let mut site_issues = BTreeMap::new();
    let mut site_links = BTreeSet::new();
    for n in &nodes {
        let id = text(&n["id"]);
        let state = text(&n["state"]).to_lowercase();
        // Assignees are not stored yet (the cache's `issue` table has no column for them), so
        // they are counted, not compared.
        counts.assignees += usize::try_from(n["assignees"]["totalCount"].as_u64().unwrap_or(0))?;
        // The links Reader reads open issues only; a closed issue keeps the links it had when
        // it closed (sync/links.rs). In a fresh database a closed issue has none stored.
        if state == "open" {
            counts.open += 1;
            for to in ids(&n["subIssues"]) {
                site_links.insert((id.clone(), "sub_issue".to_string(), to));
            }
            for to in ids(&n["blockedBy"]) {
                site_links.insert((id.clone(), "blocked_by".to_string(), to));
            }
        }
        site_issues.insert(
            id,
            IssueRow {
                number: n["number"].as_i64().unwrap_or_default(),
                title: text(&n["title"]),
                body: text(&n["body"]),
                state,
                labels: n["labels"]["nodes"]
                    .as_array()
                    .map(|a| a.iter().map(|l| text(&l["name"])).collect())
                    .unwrap_or_default(),
                updated_at: text(&n["updatedAt"]),
            },
        );
    }
    counts.issues = site_issues.len();

    let mut statement = cache.prepare(
        "SELECT node_id, number, title, body, state, labels, updated_at FROM issue WHERE repo = ?1",
    )?;
    let rows = statement.query_map([format!("{OWNER}/{REPO}")], |r| {
        let labels: String = r.get(5)?;
        Ok((
            r.get::<_, String>(0)?,
            IssueRow {
                number: r.get(1)?,
                title: r.get(2)?,
                body: r.get(3)?,
                state: r.get(4)?,
                // The cache keeps each label as `{ name, color }`; the site check compares names.
                labels: serde_json::from_str::<Vec<serde_json::Value>>(&labels)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|l| l["name"].as_str().map(str::to_owned))
                    .collect(),
                updated_at: r.get(6)?,
            },
        ))
    })?;
    let db_issues: BTreeMap<String, IssueRow> = rows.collect::<Result<_, _>>()?;
    compare_maps("issue", &site_issues, &db_issues, diff);

    let mut statement = cache.prepare("SELECT from_id, kind, to_id FROM issue_link")?;
    let db_links: BTreeSet<(String, String, String)> = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    for link in site_links.difference(&db_links) {
        diff.push(format!("link {link:?}: on the site, not in the database"));
    }
    for link in db_links.difference(&site_links) {
        diff.push(format!("link {link:?}: in the database, not on the site"));
    }
    counts.links = site_links.len();
    Ok(counts)
}

#[derive(Default)]
struct ItemCounts {
    items: usize,
    values: usize,
}

#[derive(Debug, PartialEq)]
struct ItemRow {
    content_id: Option<String>,
    fields: BTreeMap<String, String>,
    updated_at: String,
}

/// A field value as the engine keeps it (`github::real::field_text`): a date without its time.
fn field_value(v: &Value) -> Option<String> {
    let typename = v["__typename"].as_str()?;
    let value = match typename {
        "ProjectV2ItemFieldSingleSelectValue" => text(&v["name"]),
        "ProjectV2ItemFieldIterationValue" => text(&v["title"]),
        "ProjectV2ItemFieldTextValue" => text(&v["text"]),
        "ProjectV2ItemFieldNumberValue" => number_text(v["number"].as_f64()?),
        "ProjectV2ItemFieldDateValue" => text(&v["date"]).get(..10)?.to_string(),
        _ => return None,
    };
    Some(value)
}

/// GraphQL gives every number as a float; REST gives `3` for a whole number.
fn number_text(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

async fn compare_items(
    site: &Site,
    cache: &Connection,
    project_id: &str,
    diff: &mut Vec<String>,
) -> Result<ItemCounts, Error> {
    let nodes = all_nodes(
        site,
        ITEMS_QUERY,
        json!({ "id": project_id }),
        &["node", "items"],
    )
    .await?;
    let mut counts = ItemCounts::default();
    let mut site_items = BTreeMap::new();
    for n in &nodes {
        let mut fields = BTreeMap::new();
        for v in n["fieldValues"]["nodes"].as_array().into_iter().flatten() {
            let field = &v["field"];
            let own = PROJECT_FIELD_TYPES.contains(&field["dataType"].as_str().unwrap_or_default());
            // Title, assignees, labels and the like belong to the issue, not the Project.
            if let (true, Some(value)) = (own, field_value(v)) {
                fields.insert(text(&field["name"]), value);
            }
        }
        counts.values += fields.len();
        let draft = n["type"].as_str() == Some("DRAFT_ISSUE");
        site_items.insert(
            text(&n["id"]),
            ItemRow {
                content_id: n["content"]["id"]
                    .as_str()
                    .map(str::to_string)
                    .filter(|_| !draft),
                fields,
                updated_at: text(&n["updatedAt"]),
            },
        );
    }
    counts.items = site_items.len();

    let mut statement = cache.prepare(
        "SELECT node_id, content_id, fields, updated_at FROM project_item WHERE project_id = ?1",
    )?;
    let rows = statement.query_map([project_id], |r| {
        let fields: String = r.get(2)?;
        Ok((
            r.get::<_, String>(0)?,
            ItemRow {
                content_id: r.get(1)?,
                fields: serde_json::from_str(&fields).unwrap_or_default(),
                updated_at: r.get(3)?,
            },
        ))
    })?;
    let db_items: BTreeMap<String, ItemRow> = rows.collect::<Result<_, _>>()?;
    compare_maps("Project item", &site_items, &db_items, diff);
    Ok(counts)
}

fn compare_maps<T: PartialEq + std::fmt::Debug>(
    what: &str,
    site: &BTreeMap<String, T>,
    db: &BTreeMap<String, T>,
    diff: &mut Vec<String>,
) {
    for (id, on_site) in site {
        match db.get(id) {
            None => diff.push(format!("{what} {id}: on the site, not in the database")),
            Some(in_db) if in_db != on_site => {
                diff.push(format!(
                    "{what} {id}:\n    site:     {on_site:?}\n    database: {in_db:?}"
                ));
            }
            Some(_) => {}
        }
    }
    for id in db.keys().filter(|id| !site.contains_key(*id)) {
        diff.push(format!("{what} {id}: in the database, not on the site"));
    }
}
