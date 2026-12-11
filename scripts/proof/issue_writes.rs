//! Proof against the real GitHub: what each issue mutation of milestone 3 returns and costs,
//! before the Sender depends on it (ADR-0005: no re-fetch after a confirmed write).
//!
//! For each write it records whether the response carries every field the cache stores, whether
//! its `updatedAt` is the one a later read returns, and what it cost in primary points, read from
//! `GET /rate_limit` (free on the primary limit) right before and right after the call:
//!
//! - edit title and body: GraphQL `updateIssue`, then REST `PATCH` to put them back (#1);
//! - close and reopen: `closeIssue` and `reopenIssue`, then REST `PATCH state` (#3, the test issue
//!   outside the test Project, so the Project's "Item closed" workflow does not run);
//! - comment: `addComment`, `updateIssueComment`, `deleteIssueComment`, then the REST equivalents
//!   (#1); the same `clientMutationId` sent twice; and a REST create cut by a client timeout;
//! - create: `createIssue` with `projectV2Ids`, REST `POST`, `addProjectV2ItemById`, and
//!   `updateProjectV2ItemFieldValue` for Status and the priority field, alone and aliased.
//!
//! Writes go only to test issues #1 and #3 of `kuxyy/pard`, to the test Project "teste marco 0"
//! and to the issues this proof creates. Status is never set to Done. Everything is undone at the
//! end, even when a step fails: titles, bodies and states restored, comments deleted, created
//! issues removed from the Project and deleted (or closed, if deleting is refused). A final read
//! checks that the test issues and the Project's items are as they were.
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with repo and project> cargo run -p engine --example issue_writes
//! For a quick check, `gh auth token` gives one.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;

use reqwest::Method;
use serde_json::{Value, json};

const OWNER: &str = "kuxyy";
const REPO: &str = "pard";
const PROJECT_NUMBER: i64 = 1;
const PROJECT_TITLE: &str = "teste marco 0";
/// Every text this proof writes starts with it, so a leftover is easy to find.
const PREFIX: &str = "[pard proof]";
const API: &str = "https://api.github.com";
/// The Status option the proof sets. Never Done: the test Project's workflow closes the issue.
const STATUS_TO_SET: &str = "In Progress";
/// Client timeouts tried, in order, to cut a comment create before GitHub answers.
const TIMEOUTS_MS: [u64; 3] = [250, 100, 30];

type Error = Box<dyn std::error::Error>;

/// What the cache stores of an issue (`db.rs`, table `issue`), plus `stateReason`.
const ISSUE_FIELDS: &str = "fragment IssueFields on Issue {
  id number title body state stateReason updatedAt
  repository { nameWithOwner }
  labels(first: 20) { nodes { name color } }
  assignees(first: 20) { nodes { login avatarUrl } }
}";

/// What the cache stores of a Project item (`db.rs`, table `project_item`).
const ITEM_FIELDS: &str = "fragment ItemFields on ProjectV2Item {
  id updatedAt
  project { id }
  content { ... on Issue { id updatedAt } }
  fieldValues(first: 20) {
    nodes {
      __typename
      ... on ProjectV2ItemFieldSingleSelectValue { name field { ... on ProjectV2FieldCommon { name } } }
      ... on ProjectV2ItemFieldIterationValue { title field { ... on ProjectV2FieldCommon { name } } }
      ... on ProjectV2ItemFieldNumberValue { number field { ... on ProjectV2FieldCommon { name } } }
      ... on ProjectV2ItemFieldTextValue { text field { ... on ProjectV2FieldCommon { name } } }
      ... on ProjectV2ItemFieldDateValue { date field { ... on ProjectV2FieldCommon { name } } }
    }
  }
}";

/// What a future `comment` table would need (architecture.md, data model).
const COMMENT_FIELDS: &str = "fragment CommentFields on IssueComment {
  id databaseId body createdAt updatedAt lastEditedAt url
  author { login avatarUrl }
  issue { id }
}";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let proof = Proof::new(token);
    let before = snapshot(&proof).await?;
    println!(
        "run marker {}; project {} ({}); {} items; sets Status {STATUS_TO_SET:?} and {} {:?}",
        before.marker,
        PROJECT_TITLE,
        before.project_id,
        before.items.len(),
        before.priority_field_name,
        before.priority_option_name,
    );

    for (id, (fields, updated_at)) in &before.items {
        println!("item {id}: updatedAt {updated_at}, fields {fields:?}");
    }
    let mut undo = Undo::default();
    let run_result = run(&proof, &before, &mut undo).await;
    if let Err(e) = &run_result {
        eprintln!("RUN FAILED: {e}");
    }
    let cleanup_result = cleanup(&proof, &before, &undo).await;
    if let Err(e) = &cleanup_result {
        eprintln!("CLEANUP FAILED: {e}");
    }
    let verify_result = verify(&proof, &before, &undo).await;
    if let Err(e) = &verify_result {
        eprintln!("VERIFY FAILED: {e}");
    }
    proof.print_summary();
    run_result?;
    cleanup_result?;
    verify_result?;
    Ok(())
}

/// The state before any write, to undo and to compare with at the end.
struct Snapshot {
    marker: String,
    viewer_login: String,
    repo_id: String,
    /// Issues #1, #2 and #3, with `IssueFields`.
    issues: BTreeMap<i64, Value>,
    project_id: String,
    status_field_id: String,
    status_option_id: String,
    priority_field_id: String,
    priority_field_name: String,
    priority_option_id: String,
    priority_option_name: String,
    /// Item id → (own field values by name, `updatedAt`).
    items: BTreeMap<String, (BTreeMap<String, String>, String)>,
}

/// What still has to be undone.
#[derive(Default)]
struct Undo {
    issue1_edited: bool,
    issue3_closed: bool,
    /// Comment node ids not deleted yet.
    comments: Vec<String>,
    /// Created issues: (node id, number).
    created: Vec<(String, i64)>,
}

async fn snapshot(proof: &Proof) -> Result<Snapshot, Error> {
    let answer = proof
        .gql_answer(
            "read: test issues and Project",
            &with(
                "query($owner: String!, $repo: String!, $project: Int!) {
                  viewer { login }
                  repository(owner: $owner, name: $repo) {
                    id
                    i1: issue(number: 1) { ...IssueFields }
                    i2: issue(number: 2) { ...IssueFields }
                    i3: issue(number: 3) { ...IssueFields }
                  }
                  user(login: $owner) {
                    projectV2(number: $project) {
                      id title
                      fields(first: 30) {
                        nodes { ... on ProjectV2SingleSelectField { id name options { id name } } }
                      }
                      items(first: 50) { nodes { ...ItemFields } }
                    }
                  }
                }",
                &[ISSUE_FIELDS, ITEM_FIELDS],
            ),
            json!({ "owner": OWNER, "repo": REPO, "project": PROJECT_NUMBER }),
        )
        .await?;
    let data = answer.data()?;
    let project = &data["user"]["projectV2"];
    if text(project, "title") != PROJECT_TITLE {
        return Err(
            format!("Project #{PROJECT_NUMBER} is not {PROJECT_TITLE:?}: {project}").into(),
        );
    }
    let fields = project["fields"]["nodes"]
        .as_array()
        .ok_or("no Project fields")?;
    let status = fields
        .iter()
        .find(|f| text(f, "name") == "Status")
        .ok_or("no Status field")?;
    let priority = fields
        .iter()
        .find(|f| text(f, "name").to_lowercase().contains("prior"))
        .ok_or("no priority field")?;
    let priority_option = &priority["options"][0];
    let mut issues = BTreeMap::new();
    for n in 1..=3 {
        let issue = &data["repository"][format!("i{n}")];
        if issue.is_null() {
            return Err(format!("test issue #{n} not found").into());
        }
        issues.insert(n, issue.clone());
    }
    let items = project["items"]["nodes"]
        .as_array()
        .ok_or("no Project items")?
        .iter()
        .map(|i| (text(i, "id"), (own_fields(i), text(i, "updatedAt"))))
        .collect();
    Ok(Snapshot {
        marker: format!("pard-proof-{}", answer.request_id.replace(':', "-")),
        viewer_login: text(&data["viewer"], "login"),
        repo_id: text(&data["repository"], "id"),
        issues,
        project_id: text(project, "id"),
        status_field_id: text(status, "id"),
        status_option_id: option_id(status, STATUS_TO_SET)?,
        priority_field_id: text(priority, "id"),
        priority_field_name: text(priority, "name"),
        priority_option_id: text(priority_option, "id"),
        priority_option_name: text(priority_option, "name"),
        items,
    })
}

async fn run(proof: &Proof, before: &Snapshot, undo: &mut Undo) -> Result<(), Error> {
    edit_title_and_body(proof, before, undo).await?;
    close_and_reopen(proof, before, undo).await?;
    comments(proof, before, undo).await?;
    create(proof, before, undo).await?;
    Ok(())
}

async fn edit_title_and_body(
    proof: &Proof,
    before: &Snapshot,
    undo: &mut Undo,
) -> Result<(), Error> {
    let original = &before.issues[&1];
    let (title, body) = (text(original, "title"), text(original, "body"));
    let new_title = format!("{title} {PREFIX}");
    let new_body = format!("{body}\n\n{PREFIX} edited body {}", before.marker);

    undo.issue1_edited = true;
    let data = proof
        .gql(
            "updateIssue (title, body)",
            &with(
                "mutation($id: ID!, $title: String!, $body: String!) {
                  updateIssue(input: { id: $id, title: $title, body: $body }) { issue { ...IssueFields } }
                }",
                &[ISSUE_FIELDS],
            ),
            json!({ "id": text(original, "id"), "title": new_title, "body": new_body }),
        )
        .await?;
    let edited = &data["updateIssue"]["issue"];
    let read = read_issue(proof, 1, "read #1 after updateIssue").await?;
    proof.note(format!(
        "updateIssue: {}; echoes the new title and body: {}; updatedAt {} -> {}; a read right after returns the same updatedAt: {}",
        check_gql_issue(edited),
        text(edited, "title") == new_title && text(edited, "body") == new_body,
        text(original, "updatedAt"),
        text(edited, "updatedAt"),
        text(&read, "updatedAt") == text(edited, "updatedAt"),
    ));

    let restored = proof
        .rest(
            "REST PATCH issue (title, body)",
            Method::PATCH,
            &format!("/repos/{OWNER}/{REPO}/issues/1"),
            Some(json!({ "title": title, "body": body })),
        )
        .await?
        .ok()?;
    undo.issue1_edited = false;
    let read = read_issue(proof, 1, "read #1 after REST PATCH").await?;
    proof.note(format!(
        "REST PATCH issue: {}; updated_at {}; a read right after returns the same updatedAt: {}",
        check_rest_issue(&restored),
        text(&restored, "updated_at"),
        text(&read, "updatedAt") == text(&restored, "updated_at"),
    ));
    Ok(())
}

async fn close_and_reopen(proof: &Proof, before: &Snapshot, undo: &mut Undo) -> Result<(), Error> {
    let issue = &before.issues[&3];
    if text(issue, "state") != "OPEN" {
        return Err("test issue #3 is not open; refusing to close and reopen it".into());
    }
    let id = text(issue, "id");

    undo.issue3_closed = true;
    let closed = proof
        .gql(
            "closeIssue",
            &with(
                "mutation($id: ID!) {
                  closeIssue(input: { issueId: $id, stateReason: COMPLETED }) { issue { ...IssueFields } }
                }",
                &[ISSUE_FIELDS],
            ),
            json!({ "id": id }),
        )
        .await?;
    let closed = &closed["closeIssue"]["issue"];
    let reopened = proof
        .gql(
            "reopenIssue",
            &with(
                "mutation($id: ID!) { reopenIssue(input: { issueId: $id }) { issue { ...IssueFields } } }",
                &[ISSUE_FIELDS],
            ),
            json!({ "id": id }),
        )
        .await?;
    let reopened = &reopened["reopenIssue"]["issue"];
    undo.issue3_closed = false;
    proof.note(format!(
        "closeIssue: {}; state {} ({}), updatedAt {}. reopenIssue: {}; state {} ({}), updatedAt {}",
        check_gql_issue(closed),
        text(closed, "state"),
        text(closed, "stateReason"),
        text(closed, "updatedAt"),
        check_gql_issue(reopened),
        text(reopened, "state"),
        text(reopened, "stateReason"),
        text(reopened, "updatedAt"),
    ));

    let path = format!("/repos/{OWNER}/{REPO}/issues/3");
    undo.issue3_closed = true;
    let closed = proof
        .rest(
            "REST PATCH issue (state closed)",
            Method::PATCH,
            &path,
            Some(json!({ "state": "closed", "state_reason": "completed" })),
        )
        .await?
        .ok()?;
    let reopened = proof
        .rest(
            "REST PATCH issue (state open)",
            Method::PATCH,
            &path,
            Some(json!({ "state": "open" })),
        )
        .await?
        .ok()?;
    undo.issue3_closed = false;
    let read = read_issue(proof, 3, "read #3 after reopening").await?;
    proof.note(format!(
        "REST close: {}; state {} ({}). REST reopen: {}; state {} ({}), updated_at {}; a read right after returns the same updatedAt: {}",
        check_rest_issue(&closed),
        text(&closed, "state"),
        text(&closed, "state_reason"),
        check_rest_issue(&reopened),
        text(&reopened, "state"),
        text(&reopened, "state_reason"),
        text(&reopened, "updated_at"),
        text(&read, "updatedAt") == text(&reopened, "updated_at"),
    ));
    Ok(())
}

async fn comments(proof: &Proof, before: &Snapshot, undo: &mut Undo) -> Result<(), Error> {
    let issue_id = text(&before.issues[&1], "id");
    let issue_before = read_issue(proof, 1, "read #1 before commenting").await?;

    // GraphQL: add, edit, delete.
    let added = proof
        .gql(
            "addComment",
            &with(
                "mutation($subjectId: ID!, $body: String!) {
                  addComment(input: { subjectId: $subjectId, body: $body }) {
                    commentEdge { node { ...CommentFields } }
                    subject { ... on Issue { id updatedAt } }
                  }
                }",
                &[COMMENT_FIELDS],
            ),
            json!({ "subjectId": issue_id, "body": format!("{PREFIX} comment {}", before.marker) }),
        )
        .await?;
    let comment = &added["addComment"]["commentEdge"]["node"];
    let comment_id = text(comment, "id");
    undo.comments.push(comment_id.clone());
    let subject = &added["addComment"]["subject"];
    proof.note(format!(
        "addComment: {}; createdAt {} updatedAt {}; the issue's updatedAt {} -> {} (in the same response, as `subject`)",
        check_comment(comment),
        text(comment, "createdAt"),
        text(comment, "updatedAt"),
        text(&issue_before, "updatedAt"),
        text(subject, "updatedAt"),
    ));

    let edited = proof
        .gql(
            "updateIssueComment",
            &with(
                "mutation($id: ID!, $body: String!) {
                  updateIssueComment(input: { id: $id, body: $body }) { issueComment { ...CommentFields } }
                }",
                &[COMMENT_FIELDS],
            ),
            json!({ "id": comment_id, "body": format!("{PREFIX} edited comment {}", before.marker) }),
        )
        .await?;
    let edited = &edited["updateIssueComment"]["issueComment"];
    let issue_after_edit = read_issue(proof, 1, "read #1 after editing the comment").await?;
    proof.note(format!(
        "updateIssueComment: {}; updatedAt {} lastEditedAt {}; the issue's updatedAt after the edit {} (moved: {})",
        check_comment(edited),
        text(edited, "updatedAt"),
        text(edited, "lastEditedAt"),
        text(&issue_after_edit, "updatedAt"),
        text(&issue_after_edit, "updatedAt") != text(subject, "updatedAt"),
    ));

    let deleted = proof
        .gql(
            "deleteIssueComment",
            "mutation($id: ID!) { deleteIssueComment(input: { id: $id }) { clientMutationId } }",
            json!({ "id": comment_id }),
        )
        .await?;
    undo.comments.retain(|c| *c != comment_id);
    let issue_after_delete = read_issue(proof, 1, "read #1 after deleting the comment").await?;
    proof.note(format!(
        "deleteIssueComment: returns only {}; the issue's updatedAt after the delete {} (moved: {})",
        deleted["deleteIssueComment"],
        text(&issue_after_delete, "updatedAt"),
        text(&issue_after_delete, "updatedAt") != text(&issue_after_edit, "updatedAt"),
    ));

    // REST: add, edit, delete.
    let added = proof
        .rest(
            "REST POST comment",
            Method::POST,
            &format!("/repos/{OWNER}/{REPO}/issues/1/comments"),
            Some(json!({ "body": format!("{PREFIX} REST comment {}", before.marker) })),
        )
        .await?
        .ok()?;
    let node_id = text(&added, "node_id");
    undo.comments.push(node_id.clone());
    let database_id = added["id"].as_i64().ok_or("REST comment without id")?;
    let edited = proof
        .rest(
            "REST PATCH comment",
            Method::PATCH,
            &format!("/repos/{OWNER}/{REPO}/issues/comments/{database_id}"),
            Some(json!({ "body": format!("{PREFIX} REST edited comment {}", before.marker) })),
        )
        .await?
        .ok()?;
    let deleted = proof
        .rest(
            "REST DELETE comment",
            Method::DELETE,
            &format!("/repos/{OWNER}/{REPO}/issues/comments/{database_id}"),
            None,
        )
        .await?;
    if deleted.status != 204 {
        return Err(format!("REST DELETE comment answered {}", deleted.status).into());
    }
    undo.comments.retain(|c| *c != node_id);
    proof.note(format!(
        "REST POST comment: {}. REST PATCH comment: {}; updated_at {}. REST DELETE comment: {} with no body",
        check_rest_comment(&added),
        check_rest_comment(&edited),
        text(&edited, "updated_at"),
        deleted.status,
    ));

    // The same clientMutationId twice: does GitHub deduplicate?
    let client_id = format!("{}-dedupe", before.marker);
    let mut ids = Vec::new();
    for attempt in 1..=2 {
        let data = proof
            .gql(
                &format!("addComment with the same clientMutationId ({attempt})"),
                "mutation($subjectId: ID!, $body: String!, $cid: String!) {
                  addComment(input: { subjectId: $subjectId, body: $body, clientMutationId: $cid }) {
                    clientMutationId commentEdge { node { id } }
                  }
                }",
                json!({
                    "subjectId": issue_id,
                    "body": format!("{PREFIX} same clientMutationId {}", before.marker),
                    "cid": client_id,
                }),
            )
            .await?;
        let id = text(&data["addComment"]["commentEdge"]["node"], "id");
        undo.comments.push(id.clone());
        proof.note(format!(
            "addComment attempt {attempt} with clientMutationId {client_id}: echoed {}, comment {id}",
            data["addComment"]["clientMutationId"]
        ));
        ids.push(id);
    }
    proof.note(format!(
        "same clientMutationId twice made {} comment(s): GitHub {} deduplicate on it",
        if ids[0] == ids[1] { 1 } else { 2 },
        if ids[0] == ids[1] { "does" } else { "does not" },
    ));
    for id in ids {
        delete_comment(proof, &id).await?;
        undo.comments.retain(|c| *c != id);
    }

    timed_out_comment(proof, before, undo).await
}

/// Cuts a REST comment create with a client timeout, then looks for the comment by its marker.
async fn timed_out_comment(proof: &Proof, before: &Snapshot, undo: &mut Undo) -> Result<(), Error> {
    let path = format!("/repos/{OWNER}/{REPO}/issues/1/comments");
    for ms in TIMEOUTS_MS {
        let marker = format!("{}-timeout-{ms}", before.marker);
        let sent = proof
            .gh
            .send(
                Method::POST,
                &path,
                Some(&json!({ "body": format!("{PREFIX} timeout check {marker}") })),
                Some(Duration::from_millis(ms)),
            )
            .await;
        match sent {
            Ok(answer) => {
                let id = text(&answer.body, "node_id");
                proof.note(format!(
                    "comment create with a {ms} ms client timeout answered {} in time; no timeout to observe",
                    answer.status
                ));
                if !id.is_empty() {
                    undo.comments.push(id.clone());
                    delete_comment(proof, &id).await?;
                    undo.comments.retain(|c| *c != id);
                }
            }
            Err(e) if e.is_timeout() => {
                proof.note(format!(
                    "comment create cut by a {ms} ms client timeout (no answer received)"
                ));
                for attempt in 1..=5 {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    let list = proof
                        .rest(
                            &format!("lookup: list #1 comments ({attempt})"),
                            Method::GET,
                            &format!("{path}?per_page=100"),
                            None,
                        )
                        .await?
                        .ok()?;
                    let found = list
                        .as_array()
                        .and_then(|cs| cs.iter().find(|c| text(c, "body").contains(&marker)));
                    if let Some(found) = found {
                        let id = text(found, "node_id");
                        undo.comments.push(id.clone());
                        proof.note(format!(
                            "the timed-out create DID create the comment: found by its marker on lookup {attempt} (~{} s after the timeout), created_at {}",
                            attempt * 2,
                            text(found, "created_at"),
                        ));
                        delete_comment(proof, &id).await?;
                        undo.comments.retain(|c| *c != id);
                        return Ok(());
                    }
                }
                proof.note(format!(
                    "the comment cut at {ms} ms was not found after 10 s: GitHub did not create it this time"
                ));
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

async fn create(proof: &Proof, before: &Snapshot, undo: &mut Undo) -> Result<(), Error> {
    // GraphQL createIssue straight into the Project.
    let marker = format!("{}-gql", before.marker);
    let answer = proof
        .gql_answer(
            "createIssue (projectV2Ids)",
            &with(
                "mutation($repositoryId: ID!, $title: String!, $body: String!, $projects: [ID!]) {
                  createIssue(input: { repositoryId: $repositoryId, title: $title, body: $body, projectV2Ids: $projects }) {
                    issue { ...IssueFields projectItems(first: 5) { nodes { ...ItemFields } } }
                  }
                }",
                &[ISSUE_FIELDS, ITEM_FIELDS],
            ),
            json!({
                "repositoryId": before.repo_id,
                "title": format!("{PREFIX} created with createIssue"),
                "body": format!("Created by scripts/proof/issue_writes.rs and deleted at the end. {marker}"),
                "projects": [before.project_id],
            }),
        )
        .await?;
    let issue = answer.body["data"]["createIssue"]["issue"].clone();
    if !issue.is_null() {
        undo.created
            .push((text(&issue, "id"), int(&issue, "number")));
    }
    let lookup = find_created_issue(proof, before, &marker).await?;
    if let Some((id, number)) = &lookup
        && !undo.created.iter().any(|(c, _)| c == id)
    {
        undo.created.push((id.clone(), *number));
    }
    let search = proof
        .rest(
            "lookup: search issues by marker",
            Method::GET,
            &format!("/search/issues?q=repo:{OWNER}/{REPO}+in:body+%22{marker}%22"),
            None,
        )
        .await?;
    proof.note(format!(
        "createIssue with projectV2Ids: errors {}; the REST issues list finds it by its marker: {}; then the search API finds it: {} result(s)",
        answer.body.get("errors").unwrap_or(&Value::Null),
        lookup.is_some(),
        search.body["total_count"],
    ));
    if issue.is_null() {
        return Err("createIssue returned no issue".into());
    }
    let items = issue["projectItems"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    proof.note(format!(
        "createIssue: {}; updatedAt {}; returns {} Project item(s): {}",
        check_gql_issue(&issue),
        text(&issue, "updatedAt"),
        items.len(),
        items
            .iter()
            .map(|i| format!(
                "{} updatedAt {} fields {:?}",
                text(i, "id"),
                text(i, "updatedAt"),
                own_fields(i)
            ))
            .collect::<Vec<_>>()
            .join("; "),
    ));
    // Did `projectV2Ids` add the item after the response? The lookup above took a few seconds.
    let later = proof
        .gql(
            "read the createIssue issue's items",
            &with(
                "query($id: ID!) {
                  node(id: $id) { ... on Issue { updatedAt projectItems(first: 5) { nodes { ...ItemFields } } } }
                }",
                &[ITEM_FIELDS],
            ),
            json!({ "id": text(&issue, "id") }),
        )
        .await?;
    let later_items = later["node"]["projectItems"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let in_project = later_items
        .iter()
        .find(|i| text(&i["project"], "id") == before.project_id);
    proof.note(format!(
        "after the lookup, the createIssue issue is in the Project: {}{}; issue updatedAt {} (create {})",
        in_project.is_some(),
        in_project
            .map(|i| format!(
                ", item {} updatedAt {} fields {:?}",
                text(i, "id"),
                text(i, "updatedAt"),
                own_fields(i)
            ))
            .unwrap_or_default(),
        text(&later["node"], "updatedAt"),
        text(&issue, "updatedAt"),
    ));
    let gql_item_id = match in_project {
        Some(item) => text(item, "id"),
        None => add_item(proof, before, &text(&issue, "id")).await?,
    };

    // Status, then priority, one call each.
    let mut item_updates = Vec::new();
    for (label, field, option) in [
        (
            "updateProjectV2ItemFieldValue (Status)",
            &before.status_field_id,
            &before.status_option_id,
        ),
        (
            "updateProjectV2ItemFieldValue (priority)",
            &before.priority_field_id,
            &before.priority_option_id,
        ),
    ] {
        let data = proof
            .gql(
                label,
                &with(
                    "mutation($projectId: ID!, $itemId: ID!, $fieldId: ID!, $optionId: String!) {
                      updateProjectV2ItemFieldValue(input: {
                        projectId: $projectId, itemId: $itemId, fieldId: $fieldId,
                        value: { singleSelectOptionId: $optionId }
                      }) { projectV2Item { ...ItemFields } }
                    }",
                    &[ITEM_FIELDS],
                ),
                json!({
                    "projectId": before.project_id,
                    "itemId": gql_item_id,
                    "fieldId": field,
                    "optionId": option,
                }),
            )
            .await?;
        let item = &data["updateProjectV2ItemFieldValue"]["projectV2Item"];
        proof.note(format!(
            "{label}: updatedAt {}; content updatedAt {}; field values in the response {:?}",
            text(item, "updatedAt"),
            text(&item["content"], "updatedAt"),
            own_fields(item),
        ));
        item_updates.push(item.clone());
    }

    // REST create, then add to the Project and set both fields in one aliased request.
    let rest_marker = format!("{}-rest", before.marker);
    let created = proof
        .rest(
            "REST POST issue",
            Method::POST,
            &format!("/repos/{OWNER}/{REPO}/issues"),
            Some(json!({
                "title": format!("{PREFIX} created with REST POST"),
                "body": format!("Created by scripts/proof/issue_writes.rs and deleted at the end. {rest_marker}"),
            })),
        )
        .await?
        .ok()?;
    undo.created
        .push((text(&created, "node_id"), int(&created, "number")));
    proof.note(format!(
        "REST POST issue: {}; updated_at {}",
        check_rest_issue(&created),
        text(&created, "updated_at"),
    ));
    let rest_item_id = add_item(proof, before, &text(&created, "node_id")).await?;
    let data = proof
        .gql(
            "updateProjectV2ItemFieldValue x2 in one request (aliases)",
            &with(
                "mutation($projectId: ID!, $itemId: ID!, $statusField: ID!, $status: String!,
                          $priorityField: ID!, $priority: String!) {
                  status: updateProjectV2ItemFieldValue(input: {
                    projectId: $projectId, itemId: $itemId, fieldId: $statusField,
                    value: { singleSelectOptionId: $status }
                  }) { projectV2Item { id updatedAt } }
                  priority: updateProjectV2ItemFieldValue(input: {
                    projectId: $projectId, itemId: $itemId, fieldId: $priorityField,
                    value: { singleSelectOptionId: $priority }
                  }) { projectV2Item { ...ItemFields } }
                }",
                &[ITEM_FIELDS],
            ),
            json!({
                "projectId": before.project_id,
                "itemId": rest_item_id,
                "statusField": before.status_field_id,
                "status": before.status_option_id,
                "priorityField": before.priority_field_id,
                "priority": before.priority_option_id,
            }),
        )
        .await?;
    proof.note(format!(
        "aliased Status + priority: status updatedAt {}, priority updatedAt {}, field values after both {:?}",
        text(&data["status"]["projectV2Item"], "updatedAt"),
        text(&data["priority"]["projectV2Item"], "updatedAt"),
        own_fields(&data["priority"]["projectV2Item"]),
    ));

    // Read both items back a few seconds later: do the responses still hold?
    tokio::time::sleep(Duration::from_secs(3)).await;
    let read = proof
        .gql(
            "read the two new items and issues",
            &with(
                "query($a: ID!, $b: ID!, $ia: ID!, $ib: ID!) {
                  a: node(id: $a) { ...ItemFields }
                  b: node(id: $b) { ...ItemFields }
                  ia: node(id: $ia) { ... on Issue { updatedAt } }
                  ib: node(id: $ib) { ... on Issue { updatedAt } }
                }",
                &[ITEM_FIELDS],
            ),
            json!({
                "a": gql_item_id,
                "b": rest_item_id,
                "ia": text(&issue, "id"),
                "ib": text(&created, "node_id"),
            }),
        )
        .await?;
    let last_gql = item_updates.last().cloned().unwrap_or_default();
    proof.note(format!(
        "read back after 3 s: createIssue item updatedAt {} (last response {}), fields {:?} (last response {:?}); REST item updatedAt {} (aliased response {}), fields {:?}; issue updatedAt {} (create {}) and {} (create {})",
        text(&read["a"], "updatedAt"),
        text(&last_gql, "updatedAt"),
        own_fields(&read["a"]),
        own_fields(&last_gql),
        text(&read["b"], "updatedAt"),
        text(&data["priority"]["projectV2Item"], "updatedAt"),
        own_fields(&read["b"]),
        text(&read["ia"], "updatedAt"),
        text(&issue, "updatedAt"),
        text(&read["ib"], "updatedAt"),
        text(&created, "updated_at"),
    ));
    Ok(())
}

async fn add_item(proof: &Proof, before: &Snapshot, content_id: &str) -> Result<String, Error> {
    let data = proof
        .gql(
            "addProjectV2ItemById",
            &with(
                "mutation($projectId: ID!, $contentId: ID!) {
                  addProjectV2ItemById(input: { projectId: $projectId, contentId: $contentId }) {
                    item { ...ItemFields }
                  }
                }",
                &[ITEM_FIELDS],
            ),
            json!({ "projectId": before.project_id, "contentId": content_id }),
        )
        .await?;
    let item = &data["addProjectV2ItemById"]["item"];
    proof.note(format!(
        "addProjectV2ItemById: item {} updatedAt {}, content updatedAt {}, field values {:?}",
        text(item, "id"),
        text(item, "updatedAt"),
        text(&item["content"], "updatedAt"),
        own_fields(item),
    ));
    Ok(text(item, "id"))
}

/// The Sender's "one cheap read" after an unknown create: the user's newest issues, by marker.
/// Tried at once, then every 2 s, to see how soon the list shows a new issue.
async fn find_created_issue(
    proof: &Proof,
    before: &Snapshot,
    marker: &str,
) -> Result<Option<(String, i64)>, Error> {
    for attempt in 0..5u64 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        let list = proof
            .rest(
                &format!("lookup: list newest issues by creator (after {} s)", attempt * 2),
                Method::GET,
                &format!(
                    "/repos/{OWNER}/{REPO}/issues?creator={}&state=all&sort=created&direction=desc&per_page=10",
                    before.viewer_login
                ),
                None,
            )
            .await?
            .ok()?;
        let found = list.as_array().and_then(|issues| {
            issues
                .iter()
                .find(|i| text(i, "body").contains(marker))
                .map(|i| (text(i, "node_id"), int(i, "number")))
        });
        if found.is_some() {
            proof.note(format!(
                "the REST issues list shows the new issue {} s after its create answered",
                attempt * 2
            ));
            return Ok(found);
        }
    }
    proof.note("the REST issues list did not show the new issue within 8 s".into());
    Ok(None)
}

async fn delete_comment(proof: &Proof, id: &str) -> Result<(), Error> {
    proof
        .gql(
            "deleteIssueComment",
            "mutation($id: ID!) { deleteIssueComment(input: { id: $id }) { clientMutationId } }",
            json!({ "id": id }),
        )
        .await?;
    Ok(())
}

async fn read_issue(proof: &Proof, number: i64, label: &str) -> Result<Value, Error> {
    let data = proof
        .gql(
            label,
            &with(
                "query($owner: String!, $repo: String!, $number: Int!) {
                  repository(owner: $owner, name: $repo) {
                    issue(number: $number) { ...IssueFields projectItems(first: 5) { nodes { updatedAt } } }
                  }
                }",
                &[ISSUE_FIELDS],
            ),
            json!({ "owner": OWNER, "repo": REPO, "number": number }),
        )
        .await?;
    let issue = data["repository"]["issue"].clone();
    let items: Vec<String> = issue["projectItems"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| text(i, "updatedAt"))
        .collect();
    proof.note(format!(
        "{label}: issue updatedAt {}, its Project item updatedAt {items:?}",
        text(&issue, "updatedAt")
    ));
    Ok(issue)
}

/// Undoes what is left, each step on its own so one failure does not stop the rest.
async fn cleanup(proof: &Proof, before: &Snapshot, undo: &Undo) -> Result<(), Error> {
    let mut failures = Vec::new();
    if undo.issue1_edited {
        let original = &before.issues[&1];
        let restored = proof
            .rest(
                "cleanup: restore #1",
                Method::PATCH,
                &format!("/repos/{OWNER}/{REPO}/issues/1"),
                Some(json!({ "title": text(original, "title"), "body": text(original, "body") })),
            )
            .await;
        if let Err(e) = restored.and_then(Answer::ok) {
            failures.push(format!("restore #1: {e}"));
        }
    }
    if undo.issue3_closed {
        let reopened = proof
            .rest(
                "cleanup: reopen #3",
                Method::PATCH,
                &format!("/repos/{OWNER}/{REPO}/issues/3"),
                Some(json!({ "state": "open" })),
            )
            .await;
        if let Err(e) = reopened.and_then(Answer::ok) {
            failures.push(format!("reopen #3: {e}"));
        }
    }
    for id in &undo.comments {
        if let Err(e) = delete_comment(proof, id).await {
            failures.push(format!("delete comment {id}: {e}"));
        }
    }
    for (id, number) in &undo.created {
        if let Err(e) = remove_created_issue(proof, id, *number).await {
            failures.push(format!("remove created issue #{number}: {e}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; ").into())
    }
}

/// Takes a created issue out of every Project, then deletes it; if deleting is refused, closes it
/// (its title already starts with the prefix).
async fn remove_created_issue(proof: &Proof, id: &str, number: i64) -> Result<(), Error> {
    let data = proof
        .gql(
            "cleanup: read the created issue's items",
            "query($id: ID!) {
              node(id: $id) { ... on Issue { projectItems(first: 10) { nodes { id project { id } } } } }
            }",
            json!({ "id": id }),
        )
        .await?;
    for item in data["node"]["projectItems"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        proof
            .gql(
                "deleteProjectV2Item",
                "mutation($projectId: ID!, $itemId: ID!) {
                  deleteProjectV2Item(input: { projectId: $projectId, itemId: $itemId }) { deletedItemId }
                }",
                json!({ "projectId": text(&item["project"], "id"), "itemId": text(&item, "id") }),
            )
            .await?;
    }
    let deleted = proof
        .gql_answer(
            "deleteIssue",
            "mutation($id: ID!) { deleteIssue(input: { issueId: $id }) { repository { nameWithOwner } } }",
            json!({ "id": id }),
        )
        .await?;
    if deleted.data().is_ok() {
        proof.note(format!("created issue #{number} deleted with deleteIssue"));
        return Ok(());
    }
    proof.note(format!(
        "deleteIssue refused for #{number}: {}; closing it instead",
        deleted.body["errors"]
    ));
    proof
        .gql(
            "cleanup: closeIssue",
            "mutation($id: ID!) { closeIssue(input: { issueId: $id, stateReason: NOT_PLANNED }) { issue { id } } }",
            json!({ "id": id }),
        )
        .await?;
    Ok(())
}

/// Reads the test issues, the comments of #1, the created issues and the Project's items again
/// and compares them with the snapshot.
async fn verify(proof: &Proof, before: &Snapshot, undo: &Undo) -> Result<(), Error> {
    let after = snapshot(proof).await?;
    let mut diff = Vec::new();
    for (n, issue) in &before.issues {
        let now = &after.issues[n];
        for key in ["title", "body", "state", "labels", "assignees"] {
            if issue[key] != now[key] {
                diff.push(format!("#{n} {key}: {} -> {}", issue[key], now[key]));
            }
        }
    }
    let comments = proof
        .rest(
            "verify: list #1 comments",
            Method::GET,
            &format!("/repos/{OWNER}/{REPO}/issues/1/comments?per_page=100"),
            None,
        )
        .await?
        .ok()?;
    let left = comments
        .as_array()
        .map(|cs| {
            cs.iter()
                .filter(|c| text(c, "body").contains(&before.marker))
                .count()
        })
        .unwrap_or_default();
    if left > 0 {
        diff.push(format!("{left} proof comment(s) left on #1"));
    }
    for (_, number) in &undo.created {
        let answer = proof
            .rest(
                "verify: read a created issue",
                Method::GET,
                &format!("/repos/{OWNER}/{REPO}/issues/{number}"),
                None,
            )
            .await?;
        match answer.status {
            404 | 410 => proof.note(format!(
                "created issue #{number}: gone (HTTP {})",
                answer.status
            )),
            _ if text(&answer.body, "state") == "closed"
                && text(&answer.body, "title").starts_with(PREFIX) =>
            {
                proof.note(format!(
                    "created issue #{number}: closed and titled with {PREFIX}"
                ))
            }
            _ => diff.push(format!(
                "created issue #{number} still open: {}",
                answer.status
            )),
        }
    }
    let before_fields: BTreeMap<_, _> = before.items.iter().map(|(k, v)| (k, &v.0)).collect();
    let after_fields: BTreeMap<_, _> = after.items.iter().map(|(k, v)| (k, &v.0)).collect();
    if before_fields != after_fields {
        diff.push(format!(
            "Project items changed: {before_fields:?} -> {after_fields:?}"
        ));
    }
    let moved: Vec<_> = before
        .items
        .iter()
        .filter(|(id, (_, updated))| after.items.get(*id).is_some_and(|(_, u)| u != updated))
        .map(|(id, _)| id.as_str())
        .collect();
    proof.note(format!(
        "verify: issues #1-#3 title, body, state, labels and assignees as before: {}; proof comments left on #1: {left}; Project items {} -> {}, same field values: {}; items whose updatedAt moved: {moved:?}",
        !diff.iter().any(|d| d.starts_with('#')),
        before.items.len(),
        after.items.len(),
        before_fields == after_fields,
    ));
    if diff.is_empty() {
        Ok(())
    } else {
        Err(diff.join("; ").into())
    }
}

// ---- Checks against the cache schema ----

/// The cache's issue columns, as GraphQL names them.
fn check_gql_issue(issue: &Value) -> String {
    let mut missing = Vec::new();
    for key in ["id", "title", "body", "state", "updatedAt"] {
        if !issue[key].is_string() {
            missing.push(key);
        }
    }
    if !issue["number"].is_i64() {
        missing.push("number");
    }
    if !issue["repository"]["nameWithOwner"].is_string() {
        missing.push("repository");
    }
    if !array_has(&issue["labels"]["nodes"], &["name", "color"]) {
        missing.push("labels");
    }
    if !array_has(&issue["assignees"]["nodes"], &["login", "avatarUrl"]) {
        missing.push("assignees");
    }
    verdict(&missing)
}

/// The cache's issue columns, as REST names them. A null body is stored as "".
fn check_rest_issue(issue: &Value) -> String {
    let mut missing = Vec::new();
    for key in ["node_id", "title", "state", "updated_at", "repository_url"] {
        if !issue[key].is_string() {
            missing.push(key);
        }
    }
    if !issue["number"].is_i64() {
        missing.push("number");
    }
    if issue.get("body").is_none() {
        missing.push("body");
    }
    if !array_has(&issue["labels"], &["name", "color"]) {
        missing.push("labels");
    }
    if !array_has(&issue["assignees"], &["login", "avatar_url"]) {
        missing.push("assignees");
    }
    verdict(&missing)
}

fn check_comment(comment: &Value) -> String {
    let mut missing = Vec::new();
    for key in ["id", "body", "createdAt", "updatedAt"] {
        if !comment[key].is_string() {
            missing.push(key);
        }
    }
    if !comment["author"]["login"].is_string() {
        missing.push("author");
    }
    if !comment["issue"]["id"].is_string() {
        missing.push("issue");
    }
    verdict(&missing)
}

fn check_rest_comment(comment: &Value) -> String {
    let mut missing = Vec::new();
    for key in ["node_id", "body", "created_at", "updated_at", "issue_url"] {
        if !comment[key].is_string() {
            missing.push(key);
        }
    }
    if !comment["user"]["login"].is_string() {
        missing.push("user");
    }
    verdict(&missing)
}

fn verdict(missing: &[&str]) -> String {
    if missing.is_empty() {
        "every cached field present".into()
    } else {
        format!("MISSING {}", missing.join(", "))
    }
}

fn array_has(array: &Value, keys: &[&str]) -> bool {
    array
        .as_array()
        .is_some_and(|a| a.iter().all(|n| keys.iter().all(|k| n.get(*k).is_some())))
}

/// An item's own field values by field name, as the cache stores them (`Title` left out).
fn own_fields(item: &Value) -> BTreeMap<String, String> {
    item["fieldValues"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let name = v["field"]["name"].as_str()?;
            if name == "Title" {
                return None;
            }
            let value = ["name", "title", "text", "date"]
                .iter()
                .find_map(|k| v[*k].as_str().map(str::to_string))
                .or_else(|| v["number"].as_f64().map(|n| n.to_string()))?;
            Some((name.to_string(), value))
        })
        .collect()
}

fn option_id(field: &Value, name: &str) -> Result<String, Error> {
    if name == "Done" {
        return Err("never set Status to Done in the test Project".into());
    }
    field["options"]
        .as_array()
        .and_then(|options| options.iter().find(|o| text(o, "name") == name))
        .map(|o| text(o, "id"))
        .ok_or_else(|| format!("option {name:?} not found in {field}").into())
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

fn int(value: &Value, key: &str) -> i64 {
    value[key].as_i64().unwrap_or_default()
}

/// A GraphQL document with the fragments it uses.
fn with(query: &str, fragments: &[&str]) -> String {
    let mut document = query.to_string();
    for fragment in fragments {
        document.push('\n');
        document.push_str(fragment);
    }
    document
}

// ---- HTTP, with the cost of every call ----

struct Answer {
    status: u16,
    resource: String,
    used: String,
    reset: String,
    request_id: String,
    body: Value,
}

impl Answer {
    /// The REST body of a successful answer.
    fn ok(self) -> Result<Value, Error> {
        if (200..300).contains(&self.status) {
            Ok(self.body)
        } else {
            Err(format!("HTTP {}: {}", self.status, self.body).into())
        }
    }

    /// The GraphQL `data`, failing on any error.
    fn data(&self) -> Result<Value, Error> {
        if !(200..300).contains(&self.status) {
            return Err(format!("HTTP {}: {}", self.status, self.body).into());
        }
        if let Some(errors) = self.body.get("errors") {
            return Err(format!("GraphQL errors: {errors}").into());
        }
        Ok(self.body["data"].clone())
    }
}

struct Row {
    label: String,
    status: u16,
    resource: String,
    core: i64,
    graphql: i64,
}

struct Proof {
    gh: Gh,
    rows: RefCell<Vec<Row>>,
    notes: RefCell<Vec<String>>,
}

impl Proof {
    fn new(token: String) -> Proof {
        Proof {
            gh: Gh {
                http: reqwest::Client::new(),
                token,
            },
            rows: RefCell::new(Vec::new()),
            notes: RefCell::new(Vec::new()),
        }
    }

    fn note(&self, line: String) {
        println!("  -> {line}");
        self.notes.borrow_mut().push(line);
    }

    /// Sends one call between two free `GET /rate_limit` readings and records the difference.
    async fn measured(
        &self,
        label: &str,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Answer, Error> {
        let (core_before, graphql_before) = self.gh.rate().await?;
        let answer = self.gh.send(method, path, body, None).await?;
        let (core_after, graphql_after) = self.gh.rate().await?;
        let row = Row {
            label: label.to_string(),
            status: answer.status,
            resource: answer.resource.clone(),
            core: core_after - core_before,
            graphql: graphql_after - graphql_before,
        };
        println!(
            "[{label}] HTTP {} resource={} used={} reset={} core +{} graphql +{}",
            row.status, row.resource, answer.used, answer.reset, row.core, row.graphql
        );
        self.rows.borrow_mut().push(row);
        Ok(answer)
    }

    async fn gql_answer(
        &self,
        label: &str,
        query: &str,
        variables: Value,
    ) -> Result<Answer, Error> {
        let body = json!({ "query": query, "variables": variables });
        self.measured(label, Method::POST, "/graphql", Some(&body))
            .await
    }

    async fn gql(&self, label: &str, query: &str, variables: Value) -> Result<Value, Error> {
        self.gql_answer(label, query, variables)
            .await?
            .data()
            .map_err(|e| format!("{label}: {e}").into())
    }

    async fn rest(
        &self,
        label: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Answer, Error> {
        self.measured(label, method, path, body.as_ref()).await
    }

    fn print_summary(&self) {
        println!(
            "\n## Cost of each call (primary limits, from GET /rate_limit before and after)\n"
        );
        println!("| Call | HTTP | Resource | core | graphql |");
        println!("|---|---|---|---|---|");
        for row in self.rows.borrow().iter() {
            println!(
                "| {} | {} | {} | +{} | +{} |",
                row.label, row.status, row.resource, row.core, row.graphql
            );
        }
        println!("\n## Observations\n");
        for note in self.notes.borrow().iter() {
            println!("- {note}");
        }
    }
}

struct Gh {
    http: reqwest::Client,
    token: String,
}

impl Gh {
    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        timeout: Option<Duration>,
    ) -> Result<Answer, reqwest::Error> {
        let mut request = self
            .http
            .request(method, format!("{API}{path}"))
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28");
        if let Some(body) = body {
            request = request.json(body);
        }
        if let Some(timeout) = timeout {
            request = request.timeout(timeout);
        }
        let response = request.send().await?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_string()
        };
        let status = response.status().as_u16();
        let resource = header("x-ratelimit-resource");
        let used = header("x-ratelimit-used");
        let reset = header("x-ratelimit-reset");
        let request_id = header("x-github-request-id");
        let text = response.text().await?;
        let body = if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        Ok(Answer {
            status,
            resource,
            used,
            reset,
            request_id,
            body,
        })
    }

    /// `(core used, graphql used)`. Free on the primary limit (GitHub's REST rate-limit docs).
    async fn rate(&self) -> Result<(i64, i64), Error> {
        let answer = self.send(Method::GET, "/rate_limit", None, None).await?;
        let resources = &answer.body["resources"];
        match (
            resources["core"]["used"].as_i64(),
            resources["graphql"]["used"].as_i64(),
        ) {
            (Some(core), Some(graphql)) => Ok((core, graphql)),
            _ => Err(format!("GET /rate_limit: {}", answer.body).into()),
        }
    }
}
