//! Proof against the real GitHub (milestone 3, slice 5): after pard replaces a new Project's
//! Status options with its own six, does the Project's "Item added to project" workflow (on in
//! every new Project) still set a status on added items, and which one?
//!
//! Runs twice, each time on its own throwaway Project linked to `kuxyy/pard`: adds test issue #3
//! and waits for its status (the control), replaces the Status options (without ids, then keeping
//! the ids of `Todo`, `In Progress` and `Done`), adds test issues #1 and #2, and polls each item's
//! Status for 20 s and the workflows. Deletes the throwaway Project at the end, even when a step
//! fails. Test issues are only added to the throwaway Projects, which deleting them undoes.
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with repo and project> cargo run -p engine --example project_workflow
//! For a quick check, `gh auth token` gives one.

use std::time::Duration;

use serde_json::{Value, json};

const OWNER: &str = "kuxyy";
const REPO: &str = "pard";
const THROWAWAY_TITLE: &str = "pard api proof (delete me)";
const POLL_SECS: u64 = 20;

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
                one: issue(number: 1) { id }
                two: issue(number: 2) { id }
                three: issue(number: 3) { id }
              }
            }",
            json!({ "owner": OWNER, "repo": REPO }),
        )
        .await?;
    for keep_ids in [false, true] {
        println!();
        println!(
            "== Status options replaced {} ==",
            if keep_ids {
                "keeping the ids of Todo, In Progress and Done"
            } else {
                "without ids"
            }
        );
        let created = gh
            .graphql(
                "mutation($ownerId: ID!, $title: String!, $repositoryId: ID!) {
                  createProjectV2(input: { ownerId: $ownerId, title: $title, repositoryId: $repositoryId }) {
                    projectV2 {
                      id
                      field(name: \"Status\") { ... on ProjectV2SingleSelectField { id options { id name } } }
                      workflows(first: 20) { nodes { name enabled } }
                    }
                  }
                }",
                json!({
                    "ownerId": text(&setup, &["viewer", "id"])?,
                    "title": THROWAWAY_TITLE,
                    "repositoryId": text(&setup, &["repository", "id"])?,
                }),
            )
            .await?;
        let project = &created["createProjectV2"]["projectV2"];
        let project_id = text(project, &["id"])?;
        println!("created {project_id}");
        let result = run(&gh, &setup, project, &project_id, keep_ids).await;
        let deleted = gh
            .graphql(
                "mutation($id: ID!) { deleteProjectV2(input: { projectId: $id }) { projectV2 { id } } }",
                json!({ "id": project_id }),
            )
            .await;
        println!("deleted the throwaway Project: {}", deleted.is_ok());
        result?;
    }
    Ok(())
}

async fn run(
    gh: &Client,
    setup: &Value,
    project: &Value,
    project_id: &str,
    keep_ids: bool,
) -> Result<(), Error> {
    println!("workflows at creation: {}", project["workflows"]["nodes"]);
    let status = &project["field"];
    println!("Status options at creation: {}", status["options"]);
    let control = add(
        gh,
        project_id,
        &text(setup, &["repository", "three", "id"])?,
    )
    .await?;
    // The control's status is set before the options change, so it shows the workflow at work.
    let mut waited = 0;
    loop {
        let shown = status_of(gh, &control).await?;
        if shown != "(none)" || waited >= POLL_SECS {
            println!("control #3 after {waited}s: {shown}");
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        waited += 2;
    }
    let old = |name: &str| -> Option<String> {
        status["options"]
            .as_array()?
            .iter()
            .find(|o| o["name"].as_str() == Some(name))?["id"]
            .as_str()
            .map(str::to_string)
    };

    let options: Vec<Value> = [
        ("Backlog", "GRAY"),
        ("Todo", "BLUE"),
        ("In progress", "YELLOW"),
        ("In review", "PURPLE"),
        ("Done", "GREEN"),
        ("Canceled", "RED"),
    ]
    .iter()
    .map(|(name, color)| {
        let kept = match *name {
            "Todo" => old("Todo"),
            "In progress" => old("In Progress"),
            "Done" => old("Done"),
            _ => None,
        };
        match kept.filter(|_| keep_ids) {
            Some(id) => json!({ "id": id, "name": name, "color": color, "description": "" }),
            None => json!({ "name": name, "color": color, "description": "" }),
        }
    })
    .collect();
    let replaced = gh
        .graphql(
            "mutation($fieldId: ID!, $options: [ProjectV2SingleSelectFieldOptionInput!]!) {
              updateProjectV2Field(input: { fieldId: $fieldId, singleSelectOptions: $options }) {
                projectV2Field { ... on ProjectV2SingleSelectField { options { id name } } }
              }
            }",
            json!({ "fieldId": text(status, &["id"])?, "options": options }),
        )
        .await?;
    println!(
        "Status options after the replacement: {}",
        replaced["updateProjectV2Field"]["projectV2Field"]["options"]
    );
    let one = add(gh, project_id, &text(setup, &["repository", "one", "id"])?).await?;
    let two = add(gh, project_id, &text(setup, &["repository", "two", "id"])?).await?;

    for second in (0..=POLL_SECS).step_by(4) {
        let mut line = format!("t+{second:>2}s:");
        for (name, item) in [("#3 (control)", &control), ("#1", &one), ("#2", &two)] {
            line.push_str(&format!(" {name}={}", status_of(gh, item).await?));
        }
        println!("{line}");
        tokio::time::sleep(Duration::from_secs(4)).await;
    }
    let after = gh
        .graphql(
            "query($id: ID!) { node(id: $id) { ... on ProjectV2 { workflows(first: 20) { nodes { name enabled updatedAt } } } } }",
            json!({ "id": project_id }),
        )
        .await?;
    println!(
        "workflows at the end: {}",
        after["node"]["workflows"]["nodes"]
    );
    Ok(())
}

async fn add(gh: &Client, project_id: &str, content_id: &str) -> Result<String, Error> {
    let added = gh
        .graphql(
            "mutation($p: ID!, $c: ID!) { addProjectV2ItemById(input: { projectId: $p, contentId: $c }) { item { id } } }",
            json!({ "p": project_id, "c": content_id }),
        )
        .await?;
    text(&added, &["addProjectV2ItemById", "item", "id"])
}

async fn status_of(gh: &Client, item_id: &str) -> Result<String, Error> {
    let item = gh
        .graphql(
            "query($id: ID!) { node(id: $id) { ... on ProjectV2Item {
              fieldValueByName(name: \"Status\") { ... on ProjectV2ItemFieldSingleSelectValue { name } }
            } } }",
            json!({ "id": item_id }),
        )
        .await?;
    Ok(item["node"]["fieldValueByName"]["name"]
        .as_str()
        .unwrap_or("(none)")
        .to_string())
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
