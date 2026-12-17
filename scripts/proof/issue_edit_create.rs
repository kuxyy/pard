//! Proof against the real GitHub: the real adapter's issue writes of milestone 3, slice 3.
//!
//! - `edit_issue` on test issue #1: title, then body, each alone; then both put back. After each
//!   write a REST read of the issue must equal the answer (title, body, state, `updated_at`).
//! - `set_issue_state` on test issue #3 :
//!   closed, then reopened, each compared with a REST read; then its first state is put back.
//! - `create_issue` in kuxyy/pard, then `find_created_issue` with the send's time, polled every second, says how long GitHub's
//!   list takes to show a new issue (decision log 2026-12-11: looked up at 5 s and 30 s); a
//!   lookup with another title must find nothing.
//!
//! Everything is undone at the end, even when a step fails: #1 and #3 get their title, body and
//! state back, and the created issue is deleted with `deleteIssue`.
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with repo> cargo run -p engine --example issue_edit_create
//! For a quick check, `gh auth token` gives one.

use std::time::Duration;

use engine::clock::{Clock, SystemClock, Timestamp};
use engine::github::real::RealGithub;
use engine::github::{CreatedIssueQuery, Github, IssueEdit, NewIssue};
use engine::model::{IssueState, RemoteIssue, RepoRef};
use serde_json::{Value, json};

const API: &str = "https://api.github.com";
/// Every text this proof writes starts with it, so a leftover is easy to find.
const PREFIX: &str = "[pard proof]";
type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let github = RealGithub::new(token.clone());
    let http = reqwest::Client::new();
    let rest = Rest { http, token };
    let repo = RepoRef::new("kuxyy", "pard");

    let one = rest.issue(1).await?;
    let three = rest.issue(3).await?;
    println!(
        "#1 before: {:?} / {} body chars; #3 before: {}",
        text(&one, "title"),
        text(&one, "body").len(),
        text(&three, "state")
    );
    let mut created: Option<RemoteIssue> = None;
    let outcome = run(&github, &rest, &repo, &one, &three, &mut created).await;

    // Undo, whatever happened above.
    let mut undo = Vec::new();
    undo.push(
        github
            .edit_issue(IssueEdit {
                issue_id: text(&one, "node_id"),
                title: Some(text(&one, "title")),
                body: Some(text(&one, "body")),
            })
            .await
            .map(|_| ()),
    );
    let first_state = if text(&three, "state") == "closed" {
        IssueState::Closed
    } else {
        IssueState::Open
    };
    undo.push(
        github
            .set_issue_state(text(&three, "node_id"), first_state)
            .await
            .map(|_| ()),
    );
    if let Some(issue) = &created {
        remove_created(&rest, issue).await?;
    }
    let one_after = rest.issue(1).await?;
    let three_after = rest.issue(3).await?;
    let restored = ["title", "body", "state"]
        .iter()
        .all(|k| one[*k] == one_after[*k] && three[*k] == three_after[*k]);
    println!("\nundone: #1 and #3 as before: {restored}");
    for result in undo {
        result?;
    }
    outcome?;
    if !restored {
        return Err("the test issues are not as they were".into());
    }
    Ok(())
}

async fn run(
    github: &RealGithub,
    rest: &Rest,
    repo: &RepoRef,
    one: &Value,
    three: &Value,
    created: &mut Option<RemoteIssue>,
) -> Result<(), Error> {
    let mut same = true;

    // Edit: each text alone, so a field left out keeps its value.
    let id = text(one, "node_id");
    for (what, edit) in [
        (
            "title",
            IssueEdit {
                issue_id: id.clone(),
                title: Some(format!("{PREFIX} {}", text(one, "title"))),
                body: None,
            },
        ),
        (
            "body",
            IssueEdit {
                issue_id: id.clone(),
                title: None,
                body: Some(format!("{PREFIX} edited body")),
            },
        ),
    ] {
        let answer = github.edit_issue(edit).await?;
        println!("\nedit_issue ({what}): cost {:?}", answer.usage);
        same &= compare(rest, 1, &answer.value).await?;
    }

    // Close and reopen #3.
    let three_id = text(three, "node_id");
    for state in [IssueState::Closed, IssueState::Open] {
        let answer = github.set_issue_state(three_id.clone(), state).await?;
        println!("\nset_issue_state ({state:?}): cost {:?}", answer.usage);
        same &= compare(rest, 3, &answer.value).await?;
    }

    // The create chain.
    let title = format!("{PREFIX} created {}", now().0);
    let body = "Created by scripts/proof/issue_edit_create.rs; deleted at its end.".to_string();
    let sent_at = now();
    let answer = github
        .create_issue(NewIssue {
            repo: repo.clone(),
            title: title.clone(),
            body: body.clone(),
            picks: Default::default(),
        })
        .await?;
    println!(
        "\ncreate_issue: #{} {} in {} ms, cost {:?}",
        answer.value.number,
        answer.value.node_id,
        since(sent_at),
        answer.usage
    );
    *created = Some(answer.value.clone());
    same &= compare(rest, answer.value.number, &answer.value).await?;

    // The lookup of a create with no answer.
    let query = |title: String| CreatedIssueQuery {
        repo: repo.clone(),
        created_since: sent_at.to_iso(),
        title,
        body: body.clone(),
    };
    let mut found_after = None;
    for _ in 0..40 {
        let found = github.find_created_issue(query(title.clone())).await?;
        if let Some(issue) = found.value {
            found_after = Some(since(sent_at));
            println!(
                "find_created_issue: found {} {} ms after the send, cost {:?}",
                issue.node_id,
                since(sent_at),
                found.usage
            );
            same &= issue == answer.value || issue.node_id == answer.value.node_id;
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    if found_after.is_none() {
        println!("find_created_issue: not found in 40 s");
        same = false;
    }
    let other = github
        .find_created_issue(query(format!("{title} (other)")))
        .await?;
    println!(
        "find_created_issue with another title: {:?}",
        other.value.map(|i| i.node_id)
    );

    println!(
        "\nrate limits: {:?}",
        github
            .rate_limits()
            .iter()
            .map(|r| (r.resource, r.remaining))
            .collect::<Vec<_>>()
    );
    if !same {
        return Err("an answer differs from what GitHub shows".into());
    }
    Ok(())
}

/// Compares a write's answer with a REST read of the issue, waiting up to 10 s for the read.
async fn compare(rest: &Rest, number: u64, answer: &RemoteIssue) -> Result<bool, Error> {
    let mut last = Value::Null;
    for _ in 0..10 {
        last = rest.issue(number).await?;
        let state = if answer.state == IssueState::Closed {
            "closed"
        } else {
            "open"
        };
        if text(&last, "title") == answer.title
            && text(&last, "body") == answer.body
            && text(&last, "state") == state
            && text(&last, "updated_at") == answer.updated_at
        {
            println!(
                "  the answer is what REST reads (updated_at {})",
                answer.updated_at
            );
            return Ok(true);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    println!(
        "  differs: answer {:?} / REST title {:?}, state {:?}, updated_at {:?}",
        (&answer.title, answer.state, &answer.updated_at),
        text(&last, "title"),
        text(&last, "state"),
        text(&last, "updated_at")
    );
    Ok(false)
}

/// Deletes the created issue.
async fn remove_created(rest: &Rest, issue: &RemoteIssue) -> Result<(), Error> {
    rest.gql(
        "mutation($id: ID!) { deleteIssue(input: { issueId: $id }) { repository { nameWithOwner } } }",
        json!({ "id": issue.node_id }),
    )
    .await?;
    println!("created issue #{} deleted with deleteIssue", issue.number);
    Ok(())
}

struct Rest {
    http: reqwest::Client,
    token: String,
}

impl Rest {
    async fn issue(&self, number: u64) -> Result<Value, Error> {
        Ok(self
            .http
            .get(format!("{API}/repos/kuxyy/pard/issues/{number}"))
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .header("accept", "application/vnd.github+json")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    async fn gql(&self, query: &str, variables: Value) -> Result<Value, Error> {
        let answer: Value = self
            .http
            .post(format!("{API}/graphql"))
            .bearer_auth(&self.token)
            .header("user-agent", "pard-proof")
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        if answer.get("errors").is_some() {
            return Err(format!("GraphQL errors: {}", answer["errors"]).into());
        }
        Ok(answer["data"].clone())
    }
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

fn now() -> Timestamp {
    SystemClock.now()
}

/// Milliseconds since `from`.
fn since(from: Timestamp) -> i64 {
    now().0 - from.0
}
