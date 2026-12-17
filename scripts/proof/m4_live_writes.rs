//! Live proof against the real GitHub using `RealGithub` directly:
//!
//! - verifies `fonts::system_fonts()` on the host OS (including nonstandard registry/config paths);
//! - reads `viewer()` and `list_repo_options("kuxyy/pard")`;
//! - creates two throwaway issues in `kuxyy/pard`;
//! - edits title and body, adds and removes labels and assignees (single and aliased batch);
//! - tests real production error paths (missing label, unassignable user, partial batch failure);
//! - closes and reopens an issue;
//! - deletes both throwaway issues at the end (even on error) and verifies they are gone.
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run:
//!   $env:PARD_TOKEN = gh auth token
//!   cargo run -p engine --example m4_live_writes

use engine::github::real::RealGithub;
use engine::github::{
    BatchIssueMutation, Github, GithubError, IssueAssigneeChange, IssueEdit, IssueLabelChange,
    NewIssue,
};
use engine::model::{IssueState, RepoRef};
use engine::system_fonts;
use reqwest::header;
use serde_json::json;

const OWNER: &str = "kuxyy";
const REPO: &str = "pard";
const API: &str = "https://api.github.com";

type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN (e.g. `gh auth token`)")?;

    // 0. Host font discovery check.
    let fonts = system_fonts();
    println!("fonts::system_fonts() found {} families", fonts.len());
    if fonts.is_empty() {
        return Err("system_fonts() returned empty list on host".into());
    }
    #[cfg(target_os = "windows")]
    {
        let cascadia: Vec<&str> = fonts
            .iter()
            .filter(|f| f.to_ascii_lowercase().contains("cascadia"))
            .map(String::as_str)
            .collect();
        println!("windows nonstandard registry check (Cascadia*): {cascadia:?}");
    }

    let gh = RealGithub::new(token.clone());
    let repo = RepoRef::new(OWNER, REPO);
    let mut created_ids: Vec<(String, u64)> = Vec::new();

    let run_result = run_live_checks(&gh, &repo, &mut created_ids).await;
    if let Err(ref err) = run_result {
        eprintln!("LIVE CHECK FAILED: {err}");
    }

    let cleanup_result = delete_issues(&token, &created_ids).await;
    if let Err(ref err) = cleanup_result {
        eprintln!("CLEANUP FAILED: {err}");
    }

    run_result?;
    cleanup_result?;
    println!("ALL LIVE CHECKS PASSED AND CLEANED UP.");
    Ok(())
}

async fn run_live_checks(
    gh: &RealGithub,
    repo: &RepoRef,
    created_ids: &mut Vec<(String, u64)>,
) -> Result<(), Error> {
    // 1. Viewer + repo options.
    let viewer = gh.viewer().await?;
    println!("viewer: {} (usage: {:?})", viewer.value.login, viewer.usage);
    let options = gh.list_repo_options(repo.clone()).await?;
    println!(
        "repo options for {}: {} labels, {} assignees (usage: {:?})",
        repo.full_name(),
        options.value.labels.len(),
        options.value.assignees.len(),
        options.usage
    );
    let test_label = options
        .value
        .labels
        .first()
        .ok_or("repository has no labels to test with")?
        .name
        .clone();
    let test_assignee = viewer.value.login.clone();
    println!("using label={test_label:?}, assignee={test_assignee:?}");

    // 2. Create two throwaway issues.
    let issue_a = gh
        .create_issue(NewIssue {
            repo: repo.clone(),
            title: "[pard proof] m4 live write A".into(),
            body: "Temporary proof issue A. Will be deleted automatically.".into(),
            picks: Default::default(),
        })
        .await?;
    created_ids.push((issue_a.value.node_id.clone(), issue_a.value.number));
    println!(
        "created issue A: #{} ({}, usage: {:?})",
        issue_a.value.number, issue_a.value.node_id, issue_a.usage
    );

    let issue_b = gh
        .create_issue(NewIssue {
            repo: repo.clone(),
            title: "[pard proof] m4 live write B".into(),
            body: "Temporary proof issue B. Will be deleted automatically.".into(),
            picks: Default::default(),
        })
        .await?;
    created_ids.push((issue_b.value.node_id.clone(), issue_b.value.number));
    println!(
        "created issue B: #{} ({}, usage: {:?})",
        issue_b.value.number, issue_b.value.node_id, issue_b.usage
    );

    let id_a = issue_a.value.node_id.clone();
    let id_b = issue_b.value.node_id.clone();

    // 3. Edit title and body of issue A.
    let edited = gh
        .edit_issue(IssueEdit {
            issue_id: id_a.clone(),
            title: Some("[pard proof] m4 live write A (edited)".into()),
            body: Some("Edited body for live validation.".into()),
        })
        .await?;
    if edited.value.title != "[pard proof] m4 live write A (edited)"
        || edited.value.body != "Edited body for live validation."
    {
        return Err(format!("edit_issue mismatch: {:?}", edited.value).into());
    }
    println!("edit_issue ok (usage: {:?})", edited.usage);

    // 4. Single label add + remove on issue A.
    let added_label = gh
        .add_issue_labels(IssueLabelChange {
            issue_id: id_a.clone(),
            repo: repo.clone(),
            labels: vec![test_label.clone()],
        })
        .await?;
    if !added_label
        .value
        .labels
        .iter()
        .any(|l| l.name.eq_ignore_ascii_case(&test_label))
    {
        return Err(format!("label {test_label} missing after add_issue_labels").into());
    }
    println!("add_issue_labels ok (usage: {:?})", added_label.usage);

    let removed_label = gh
        .remove_issue_labels(IssueLabelChange {
            issue_id: id_a.clone(),
            repo: repo.clone(),
            labels: vec![test_label.clone()],
        })
        .await?;
    if removed_label
        .value
        .labels
        .iter()
        .any(|l| l.name.eq_ignore_ascii_case(&test_label))
    {
        return Err(format!("label {test_label} still present after remove_issue_labels").into());
    }
    println!("remove_issue_labels ok (usage: {:?})", removed_label.usage);

    // 5. Single assignee add + remove on issue A.
    let added_assignee = gh
        .add_issue_assignees(IssueAssigneeChange {
            issue_id: id_a.clone(),
            repo: repo.clone(),
            assignees: vec![test_assignee.clone()],
        })
        .await?;
    if !added_assignee
        .value
        .assignees
        .iter()
        .any(|a| a.login.eq_ignore_ascii_case(&test_assignee))
    {
        return Err(format!("assignee {test_assignee} missing after add_issue_assignees").into());
    }
    println!("add_issue_assignees ok (usage: {:?})", added_assignee.usage);

    let removed_assignee = gh
        .remove_issue_assignees(IssueAssigneeChange {
            issue_id: id_a.clone(),
            repo: repo.clone(),
            assignees: vec![test_assignee.clone()],
        })
        .await?;
    if removed_assignee
        .value
        .assignees
        .iter()
        .any(|a| a.login.eq_ignore_ascii_case(&test_assignee))
    {
        return Err(
            format!("assignee {test_assignee} still present after remove_issue_assignees").into(),
        );
    }
    println!(
        "remove_issue_assignees ok (usage: {:?})",
        removed_assignee.usage
    );

    // 6. Real error paths: missing label + unassignable user.
    let missing_label = gh
        .add_issue_labels(IssueLabelChange {
            issue_id: id_a.clone(),
            repo: repo.clone(),
            labels: vec!["pard-nonexistent-label-xyz-999999".into()],
        })
        .await;
    match missing_label {
        Err(GithubError::NotFound(msg)) => {
            let unreported = gh.take_unreported_usage();
            println!("missing label -> NotFound({msg:?}), unreported usage={unreported:?}");
            if unreported.graphql_points == 0 {
                return Err("expected unreported lookup usage after missing label refresh".into());
            }
        }
        other => {
            return Err(format!("expected NotFound for missing label, got {other:?}").into());
        }
    }

    let unassignable = gh
        .add_issue_assignees(IssueAssigneeChange {
            issue_id: id_a.clone(),
            repo: repo.clone(),
            assignees: vec!["octocat".into()],
        })
        .await;
    match unassignable {
        Ok(metered) => {
            let assigned = metered
                .value
                .assignees
                .iter()
                .any(|a| a.login.eq_ignore_ascii_case("octocat"));
            println!(
                "unassignable user 'octocat' -> GitHub returned Ok with assigned={assigned} (usage: {:?})",
                metered.usage
            );
            if assigned {
                return Err("did not expect octocat to be assignable on kuxyy/pard".into());
            }
        }
        Err(err) => {
            println!("unassignable user 'octocat' -> Err({err:?})");
        }
    }

    // 7. Aliased batch write across both issues (4 mutations in 1 GraphQL request).
    let batch_add = gh
        .batch_issue_writes(vec![
            BatchIssueMutation::AddLabels(IssueLabelChange {
                issue_id: id_a.clone(),
                repo: repo.clone(),
                labels: vec![test_label.clone()],
            }),
            BatchIssueMutation::AddLabels(IssueLabelChange {
                issue_id: id_b.clone(),
                repo: repo.clone(),
                labels: vec![test_label.clone()],
            }),
            BatchIssueMutation::AddAssignees(IssueAssigneeChange {
                issue_id: id_a.clone(),
                repo: repo.clone(),
                assignees: vec![test_assignee.clone()],
            }),
            BatchIssueMutation::AddAssignees(IssueAssigneeChange {
                issue_id: id_b.clone(),
                repo: repo.clone(),
                assignees: vec![test_assignee.clone()],
            }),
        ])
        .await?;
    if batch_add.value.len() != 4 || batch_add.value.iter().any(Result::is_err) {
        return Err(format!("batch_add had unexpected results: {:?}", batch_add.value).into());
    }
    println!(
        "batch_issue_writes (4 adds) ok in 1 request (usage: {:?})",
        batch_add.usage
    );

    // 8. Partial failure batch: valid remove on A + missing label on B.
    let batch_partial = gh
        .batch_issue_writes(vec![
            BatchIssueMutation::RemoveLabels(IssueLabelChange {
                issue_id: id_a.clone(),
                repo: repo.clone(),
                labels: vec![test_label.clone()],
            }),
            BatchIssueMutation::AddLabels(IssueLabelChange {
                issue_id: id_b.clone(),
                repo: repo.clone(),
                labels: vec!["pard-nonexistent-label-xyz-999999".into()],
            }),
        ])
        .await?;
    if batch_partial.value.len() != 2
        || batch_partial.value[0].is_err()
        || !matches!(batch_partial.value[1], Err(GithubError::NotFound(_)))
    {
        return Err(format!("batch_partial mismatch: {:?}", batch_partial.value).into());
    }
    println!(
        "batch_issue_writes partial failure ok (valid applied, missing refused; usage: {:?})",
        batch_partial.usage
    );

    // 9. Batch cleanup of remaining label & assignees.
    let batch_clean = gh
        .batch_issue_writes(vec![
            BatchIssueMutation::RemoveLabels(IssueLabelChange {
                issue_id: id_b.clone(),
                repo: repo.clone(),
                labels: vec![test_label],
            }),
            BatchIssueMutation::RemoveAssignees(IssueAssigneeChange {
                issue_id: id_a.clone(),
                repo: repo.clone(),
                assignees: vec![test_assignee.clone()],
            }),
            BatchIssueMutation::RemoveAssignees(IssueAssigneeChange {
                issue_id: id_b,
                repo: repo.clone(),
                assignees: vec![test_assignee],
            }),
        ])
        .await?;
    if batch_clean.value.iter().any(Result::is_err) {
        return Err(format!("batch_clean had errors: {:?}", batch_clean.value).into());
    }
    println!(
        "batch_issue_writes (3 removes) ok (usage: {:?})",
        batch_clean.usage
    );

    // 10. Close and reopen issue A.
    let closed = gh.set_issue_state(id_a.clone(), IssueState::Closed).await?;
    if closed.value.state != IssueState::Closed {
        return Err(format!("expected Closed, got {:?}", closed.value.state).into());
    }
    let reopened = gh.set_issue_state(id_a, IssueState::Open).await?;
    if reopened.value.state != IssueState::Open {
        return Err(format!("expected Open, got {:?}", reopened.value.state).into());
    }
    println!("set_issue_state close + reopen ok");

    println!("latest rate_limits: {:?}", gh.rate_limits());
    Ok(())
}

async fn delete_issues(token: &str, issues: &[(String, u64)]) -> Result<(), Error> {
    if issues.is_empty() {
        return Ok(());
    }
    let http = reqwest::Client::new();
    let mut first_err: Option<String> = None;

    for (node_id, number) in issues {
        let resp = http
            .post(format!("{API}/graphql"))
            .bearer_auth(token)
            .header(header::USER_AGENT, "pard-proof")
            .json(&json!({
                "query": "mutation($id: ID!) { deleteIssue(input: { issueId: $id }) { clientMutationId } }",
                "variables": { "id": node_id }
            }))
            .send()
            .await?;
        let status = resp.status();
        let body = resp.text().await?;
        let parsed: serde_json::Value = serde_json::from_str(&body)?;
        if !status.is_success() || parsed.get("errors").is_some() {
            let msg = format!("deleteIssue #{number} ({node_id}) failed ({status}): {body}");
            eprintln!("{msg}");
            if first_err.is_none() {
                first_err = Some(msg);
            }
        } else {
            println!("deleted throwaway issue #{number} ({node_id})");
        }
    }

    // Verify none of the deleted issues still resolve.
    for (node_id, number) in issues {
        let resp = http
            .post(format!("{API}/graphql"))
            .bearer_auth(token)
            .header(header::USER_AGENT, "pard-proof")
            .json(&json!({
                "query": "query($id: ID!) { node(id: $id) { id } }",
                "variables": { "id": node_id }
            }))
            .send()
            .await?;
        let body = resp.text().await?;
        let parsed: serde_json::Value = serde_json::from_str(&body)?;
        if !parsed["data"]["node"].is_null() {
            let msg = format!("issue #{number} ({node_id}) still exists after deleteIssue");
            eprintln!("{msg}");
            if first_err.is_none() {
                first_err = Some(msg);
            }
        }
    }

    if let Some(err) = first_err {
        return Err(err.into());
    }
    Ok(())
}
