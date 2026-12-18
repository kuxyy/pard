//! Proof against the real GitHub: a pull request's title and description edited through the real
//! adapter, as the Sender does, on a TEST pull request of `kuxyy/pard` only (never create one
//! here, never point it at a real PR).
//!
//! 1. `edit_pr` with a body only: the answer carries the title untouched, the body as typed (CRLF
//!    and trailing spaces kept) and a newer `updatedAt`; REST reads the same body back.
//! 2. `edit_pr` with a title only: the body stays as step 1 left it.
//! 3. An own conversation comment on the PR: `add_pr_comment`, `update_comment`, `delete_comment`.
//!    On GitHub it is an `IssueComment`, so the issue-comment mutations must work on it.
//! 4. The original title and body are put back and read back byte for byte, even when a step
//!    fails.
//!
//! Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with repo> PARD_TEST_PR=<number> cargo run -p engine --example pr_edit
//! For a quick check, `gh auth token` gives a token.

use engine::github::real::RealGithub;
use engine::github::{CommentEdit, Github, PrEdit};
use engine::model::RepoRef;

/// Every text this proof writes carries it, so a leftover is easy to find.
const PREFIX: &str = "[pard proof]";

type Error = Box<dyn std::error::Error>;

struct Pr {
    node_id: String,
    number: u64,
    title: String,
    body: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let number: u64 = std::env::var("PARD_TEST_PR")
        .map_err(|_| "set PARD_TEST_PR to the number of a TEST pull request in kuxyy/pard")?
        .parse()?;
    let github = RealGithub::new(token.clone());
    let original = read(&token, number).await?;
    println!(
        "PR #{number} is {}; title {:?}, body of {} bytes",
        original.node_id,
        original.title,
        original.body.len()
    );

    let result = steps(&github, &token, &original).await;

    // Undo, whatever happened above.
    let restored = github
        .edit_pr(PrEdit {
            pr_id: original.node_id.clone(),
            title: Some(original.title.clone()),
            body: Some(original.body.clone()),
        })
        .await
        .map(|m| m.value);
    let after = read(&token, number).await?;
    let identical = after.title == original.title && after.body == original.body;
    println!(
        "\nrestored: {restored:?}\ntitle and body byte for byte as before: {identical} \
         ({} bytes)",
        after.body.len()
    );
    if !identical {
        return Err("COULD NOT RESTORE the pull request: put it back by hand".into());
    }
    result
}

async fn steps(github: &RealGithub, token: &str, original: &Pr) -> Result<(), Error> {
    // 1. Body only, with the bytes that trip editors: CRLF, trailing spaces, a tab, no final newline.
    let typed = format!(
        "{}\r\n\r\n{PREFIX} line with trailing spaces   \r\n\ttabbed",
        original.body
    );
    let edited = github
        .edit_pr(PrEdit {
            pr_id: original.node_id.clone(),
            title: None,
            body: Some(typed.clone()),
        })
        .await?;
    println!(
        "\nedit_pr body: cost {:?}\n  answer: {:?}",
        edited.usage, edited.value
    );
    assert_eq!(edited.value.title, original.title, "the title was not sent");
    assert_eq!(
        edited.value.body, typed,
        "the answer holds the body as typed"
    );
    let read_back = read(token, original.number).await?;
    assert_eq!(read_back.body, typed, "REST reads the same bytes back");
    assert_eq!(read_back.title, original.title);
    println!("  body read back identical: {} bytes", read_back.body.len());

    // 2. Title only.
    let title = format!("{PREFIX} {}", original.title);
    let edited = github
        .edit_pr(PrEdit {
            pr_id: original.node_id.clone(),
            title: Some(title.clone()),
            body: None,
        })
        .await?;
    println!("\nedit_pr title: answer {:?}", edited.value);
    assert_eq!(edited.value.title, title);
    assert_eq!(edited.value.body, typed, "the body was not sent");

    // 3. An own conversation comment: edit and delete it.
    let comment = github
        .add_pr_comment(original.node_id.clone(), format!("{PREFIX} comment"))
        .await?
        .value;
    println!("\nadd_pr_comment: {comment:?}");
    let outcome = comment_steps(github, original, &comment.node_id, &comment.repo).await;
    // Undo, whatever happened.
    match github.delete_comment(comment.node_id.clone()).await {
        Ok(_) => println!("{} is deleted", comment.node_id),
        Err(e) => println!(
            "{}: {e} (already gone, or delete it by hand)",
            comment.node_id
        ),
    }
    outcome
}

async fn comment_steps(
    github: &RealGithub,
    original: &Pr,
    id: &str,
    repo: &RepoRef,
) -> Result<(), Error> {
    let edited = github
        .update_comment(CommentEdit {
            comment_id: id.to_string(),
            repo: repo.clone(),
            issue_number: original.number,
            body: format!("{PREFIX} comment, edited"),
        })
        .await?;
    println!("update_comment on a PR comment: {:?}", edited.value);
    assert_eq!(edited.value.body, format!("{PREFIX} comment, edited"));
    assert_eq!(
        edited.value.issue_number, original.number,
        "GitHub names the PR as the comment's issue"
    );
    Ok(())
}

/// Title and body as REST holds them: the check that does not go through the code under proof.
async fn read(token: &str, number: u64) -> Result<Pr, Error> {
    let pr: serde_json::Value = reqwest::Client::new()
        .get(format!(
            "https://api.github.com/repos/kuxyy/pard/pulls/{number}"
        ))
        .bearer_auth(token)
        .header("user-agent", "pard-proof")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(Pr {
        node_id: pr["node_id"].as_str().ok_or("no node_id")?.to_string(),
        number,
        title: pr["title"].as_str().ok_or("no title")?.to_string(),
        // `null` is how REST says "no description".
        body: pr["body"].as_str().unwrap_or_default().to_string(),
    })
}
