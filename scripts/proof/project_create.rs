//! Proof against the real GitHub (milestone 3, slice 5): the real adapter's Project writes, the
//! ones pard's default Project is made of (ADR-0011 decisions 2 and 4).
//!
//! On a throwaway Project linked to `kuxyy/pard`, deleted at the end even when a step fails:
//! `createProjectV2` with the repository, the lookup of a lost create (`projectsV2` by
//! `CREATED_AT`, exact title, created since the send), Status replaced keeping the ids of `Todo`,
//! `In Progress` and `Done`, Priority, Cycle and Estimate created, a second Priority refused,
//! the repository linked again, and the Project read back. Nothing else is written.
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with repo and project> cargo run -p engine --example project_create
//! For a quick check, `gh auth token` gives one.

use engine::clock::{Clock, SystemClock, Timestamp};
use engine::github::real::RealGithub;
use engine::github::{
    CreatedProjectQuery, FieldOptions, Github, NewField, NewFieldKind, NewProject, OptionInput,
    RepositoryLink,
};
use engine::model::{ProjectField, RepoRef};
use serde_json::{Value, json};

type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let github = RealGithub::new(token.clone());
    let repo = RepoRef::new("kuxyy", "pard");
    let sent_at = SystemClock.now();
    let title = format!("pard api proof (delete me) {}", sent_at.0);

    let created = github
        .create_project(NewProject {
            title: title.clone(),
            repo: repo.clone(),
        })
        .await?;
    let project = created.value.project.clone();
    println!(
        "createProjectV2: {} {:?} at {} ({} points)",
        project.id, project.title, created.value.url, created.usage.graphql_points
    );
    println!("  repositories: {:?}", names(&project.repositories));
    println!("  fields: {}", fields(&project.fields));

    let outcome = run(&github, &repo, &project.id, &title, sent_at).await;

    let deleted = delete(&token, &project.id).await;
    println!("\ndeleteProjectV2 {}: {deleted:?}", project.id);
    outcome?;
    deleted?;
    Ok(())
}

async fn run(
    github: &RealGithub,
    repo: &RepoRef,
    project_id: &str,
    title: &str,
    sent_at: Timestamp,
) -> Result<(), Error> {
    // The lookup a lost create makes: from a minute before the send.
    let found = github
        .find_created_project(CreatedProjectQuery {
            title: title.to_string(),
            created_since: Timestamp(sent_at.0 - 60_000).to_iso(),
        })
        .await?;
    let found_id = found.value.as_ref().map(|p| p.project.id.as_str());
    println!(
        "\nlookup by exact title since the send: {found_id:?} (matches: {})",
        found_id == Some(project_id)
    );
    let missing = github
        .find_created_project(CreatedProjectQuery {
            title: format!("{title} (other)"),
            created_since: Timestamp(sent_at.0 - 60_000).to_iso(),
        })
        .await?;
    println!(
        "lookup of another title: {:?}",
        missing.value.map(|p| p.project.id)
    );

    let read = github
        .read_project(project_id.to_string())
        .await?
        .value
        .ok_or("the new Project is not readable")?;
    let status = read
        .fields
        .iter()
        .find(|f| f.name == "Status")
        .ok_or("no Status field")?
        .clone();
    let id_of = |name: &str| {
        status
            .options
            .iter()
            .find(|o| o.name == name)
            .map(|o| o.id.clone())
    };
    let option = |id: Option<String>, name: &str, color: &str| OptionInput {
        id,
        name: name.to_string(),
        color: color.to_string(),
        description: String::new(),
    };
    let replaced = github
        .set_field_options(FieldOptions {
            project_id: project_id.to_string(),
            field_id: status.id.clone(),
            options: vec![
                option(None, "Backlog", "GRAY"),
                option(id_of("Todo"), "Todo", "BLUE"),
                option(id_of("In Progress"), "In progress", "YELLOW"),
                option(None, "In review", "PURPLE"),
                option(id_of("Done"), "Done", "GREEN"),
                option(None, "Canceled", "GRAY"),
            ],
        })
        .await?;
    let kept: Vec<bool> = ["Todo", "In Progress", "Done"]
        .iter()
        .map(|n| id_of(n).is_some_and(|id| replaced.value.options.iter().any(|o| o.id == id)))
        .collect();
    println!("\nStatus replaced: {}", options(&replaced.value));
    println!("  Todo, In Progress and Done kept their ids: {kept:?}");

    let priority = github
        .create_field(NewField {
            project_id: project_id.to_string(),
            name: "Priority".into(),
            kind: NewFieldKind::SingleSelect(vec![
                option(None, "Urgent", "RED"),
                option(None, "High", "ORANGE"),
                option(None, "Medium", "YELLOW"),
                option(None, "Low", "GRAY"),
            ]),
        })
        .await?;
    println!(
        "Priority created: {} {}",
        priority.value.id,
        options(&priority.value)
    );
    let start = SystemClock.now().week_start();
    let cycle = github
        .create_field(NewField {
            project_id: project_id.to_string(),
            name: "Cycle".into(),
            kind: NewFieldKind::Iteration {
                start_date: start.clone(),
                duration: 14,
                titles: vec!["Cycle 1".into(), "Cycle 2".into(), "Cycle 3".into()],
            },
        })
        .await?;
    let iterations: Vec<String> = cycle
        .value
        .iterations
        .iter()
        .map(|i| format!("{} {} {}d", i.title, i.start_date, i.duration))
        .collect();
    println!(
        "Cycle created from {start}: {} {iterations:?}",
        cycle.value.id
    );
    let estimate = github
        .create_field(NewField {
            project_id: project_id.to_string(),
            name: "Estimate".into(),
            kind: NewFieldKind::Number,
        })
        .await?;
    println!(
        "Estimate created: {} {:?}",
        estimate.value.id, estimate.value.data_type
    );
    let again = github
        .create_field(NewField {
            project_id: project_id.to_string(),
            name: "Priority".into(),
            kind: NewFieldKind::Number,
        })
        .await;
    println!("a second Priority: {:?}", again.map(|f| f.value.id));

    let linked = github
        .link_repository(RepositoryLink {
            project_id: project_id.to_string(),
            repo: repo.clone(),
        })
        .await?;
    println!(
        "linkProjectV2ToRepository again: {}",
        linked.value.full_name()
    );

    let after = github
        .read_project(project_id.to_string())
        .await?
        .value
        .ok_or("the Project is gone")?;
    println!("\nread back: {}", fields(&after.fields));
    let answered = [
        &replaced.value,
        &priority.value,
        &cycle.value,
        &estimate.value,
    ];
    let same = answered
        .iter()
        .all(|f| after.fields.iter().any(|g| g == *f));
    println!("each answer equals the field read back (the cache needs no read): {same}");
    println!("repositories: {:?}", names(&after.repositories));
    Ok(())
}

fn names(repos: &[RepoRef]) -> Vec<String> {
    repos.iter().map(RepoRef::full_name).collect()
}

fn fields(fields: &[ProjectField]) -> String {
    fields
        .iter()
        .map(|f| format!("{} ({:?})", f.name, f.data_type))
        .collect::<Vec<_>>()
        .join(", ")
}

fn options(field: &ProjectField) -> String {
    field
        .options
        .iter()
        .map(|o| format!("{} [{}]", o.name, o.id))
        .collect::<Vec<_>>()
        .join(", ")
}

async fn delete(token: &str, project_id: &str) -> Result<bool, Error> {
    let body: Value = reqwest::Client::new()
        .post("https://api.github.com/graphql")
        .bearer_auth(token)
        .header("user-agent", "pard-proof")
        .json(&json!({
            "query": "mutation($id: ID!) { deleteProjectV2(input: { projectId: $id }) { projectV2 { id } } }",
            "variables": { "id": project_id },
        }))
        .send()
        .await?
        .json()
        .await?;
    if let Some(errors) = body.get("errors") {
        return Err(format!("GraphQL errors: {errors}").into());
    }
    Ok(body["data"]["deleteProjectV2"]["projectV2"]["id"] == project_id)
}
