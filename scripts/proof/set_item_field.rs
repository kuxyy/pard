//! Proof against the real GitHub: the real adapter's `set_item_field` on the test Project
//! "teste marco 0". Changes the priority of issue #1's item to another option, clears it, then
//! puts the original value back. After each write it reads the Project's items with REST, as the
//! Project items Reader does, and checks that the mutation's answer is the same item the cache
//! would get from that read: same fields, same `updated_at`. Status is never touched (Done
//! closes the issue through the Project's workflow).
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with the project scope> PARD_TEST_PROJECT_ID=<PVT_...> cargo run -p engine --example set_item_field
//! For a quick check, `gh auth token` gives one.

use engine::github::real::RealGithub;
use engine::github::{Conditional, Github, ItemFieldChange, ProjectItemsQuery};
use engine::model::{ProjectFieldType, RemoteProjectItem};

const ISSUE_NUMBER: u64 = 1;

type Error = Box<dyn std::error::Error>;

fn project_id() -> Result<String, Error> {
    std::env::var("PARD_TEST_PROJECT_ID").map_err(|_| "set PARD_TEST_PROJECT_ID".into())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let pid = project_id()?;
    let github = RealGithub::new(token);

    let (items, issue_id) = read_items(&github).await?;
    let issue_id = issue_id.ok_or("issue #1 is not in the test Project")?;
    let before = items
        .iter()
        .find(|i| i.content_id.as_deref() == Some(issue_id.as_str()))
        .cloned()
        .ok_or("issue #1 has no item")?;
    let project = github
        .cached_project(&pid)
        .ok_or("the layout read found no fields")?;
    let priority = project
        .fields
        .iter()
        .find(|f| {
            f.data_type == ProjectFieldType::SingleSelect
                && f.name.to_lowercase().starts_with("priorid")
        })
        .ok_or("no priority field")?;
    let original = before.fields.get(&priority.name).cloned();
    let original_id = original
        .as_ref()
        .and_then(|name| priority.options.iter().find(|o| &o.name == name))
        .map(|o| o.id.clone());
    let other = priority
        .options
        .iter()
        .find(|o| Some(&o.name) != original.as_ref())
        .ok_or("the priority field has one option")?;
    println!(
        "item {} of issue #{ISSUE_NUMBER}: {} = {original:?}, updated_at {}",
        before.node_id, priority.name, before.updated_at
    );
    println!("REST fields before: {:?}", before.fields);

    let change = |option_id: Option<String>| ItemFieldChange {
        project_id: pid.clone(),
        item_id: before.node_id.clone(),
        field_id: priority.id.clone(),
        option_id,
    };
    let mut same = true;
    for (what, option) in [
        (format!("set to {}", other.name), Some(other.id.clone())),
        ("cleared".to_string(), None),
        (format!("put back to {original:?}"), original_id.clone()),
    ] {
        let answer = github.set_item_field(change(option)).await?;
        println!("\n{what}: cost {:?}", answer.usage);
        println!("  mutation answer: {:?}", answer.value);
        let read = read_back(&github, &answer.value).await?;
        println!("  REST read:       {read:?}");
        let matches = read == answer.value;
        println!("  the same item: {matches}");
        same &= matches;
    }
    println!(
        "\nrate limits: {:?}",
        github
            .rate_limits()
            .iter()
            .map(|r| (r.resource, r.remaining))
            .collect::<Vec<_>>()
    );
    if !same {
        return Err("the mutation's answer differs from the REST read".into());
    }
    Ok(())
}

/// Every item of the test Project, and the `node_id` of issue #1 of `kuxyy/pard`.
async fn read_items(
    github: &RealGithub,
) -> Result<(Vec<RemoteProjectItem>, Option<String>), Error> {
    let mut items = Vec::new();
    let mut issue = None;
    let mut after = None;
    let pid = project_id()?;
    loop {
        let page = github
            .list_project_items(ProjectItemsQuery {
                project_id: pid.clone(),
                updated_since_day: None,
                after: after.take(),
                etag: None,
            })
            .await?;
        let Conditional::Modified { value, .. } = page.value else {
            return Err("a read without ETag answered 304".into());
        };
        issue = issue.or_else(|| {
            value
                .issues
                .iter()
                .find(|i| i.repo.full_name() == "kuxyy/pard" && i.number == ISSUE_NUMBER)
                .map(|i| i.node_id.clone())
        });
        items.extend(value.items);
        match value.end_cursor {
            Some(next) => after = Some(next),
            None => return Ok((items, issue)),
        }
    }
}

/// The item as REST gives it now, waiting up to 10 s for the read to catch up with the write.
async fn read_back(
    github: &RealGithub,
    written: &RemoteProjectItem,
) -> Result<RemoteProjectItem, Error> {
    let mut last = None;
    for _ in 0..10 {
        let (items, _) = read_items(github).await?;
        let item = items.into_iter().find(|i| i.node_id == written.node_id);
        if item.as_ref() == Some(written) {
            return Ok(written.clone());
        }
        last = item;
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    last.ok_or_else(|| "the item is gone".into())
}
