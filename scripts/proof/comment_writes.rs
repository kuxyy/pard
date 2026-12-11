//! Proof against the real GitHub: the real adapter's comment writes on test issue #1 of
//! `kuxyy/pard`, as the Sender uses them (milestone 3, slice 4).
//!
//! 1. `add_comment` (`addComment`): the answer carries every column the cache keeps, and the issue's
//!    new `updatedAt`.
//! 2. `list_comments_of_issue` since a minute before the send, as the lookup of a post whose answer
//!    was lost does: the comment is found by exact text, and it is the same comment the answer
//!    gave (same id, same `updated_at`), so the comments Reader's next read brings no event.
//! 3. `update_comment` (`updateIssueComment`): the same check after the edit.
//! 4. `delete_comment` (`deleteIssueComment`): the list no longer has it; a second delete is
//!    `NotFound`, which the Sender takes as done.
//!
//! Everything it posts is deleted at the end, even when a step fails. Not part of the test suite
//! (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with repo> cargo run -p engine --example comment_writes
//! For a quick check, `gh auth token` gives one.

use std::time::{SystemTime, UNIX_EPOCH};

use engine::clock::Timestamp;
use engine::github::real::RealGithub;
use engine::github::{CommentEdit, Github, GithubError, IssueCommentsQuery, NewComment};
use engine::model::{Comment, RepoRef};

const ISSUE_NUMBER: u64 = 1;
/// Every text this proof writes starts with it, so a leftover is easy to find.
const PREFIX: &str = "[pard proof]";

type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let github = RealGithub::new(token.clone());
    let repo = RepoRef::new("kuxyy", "pard");
    let issue_id = issue_node_id(&token).await?;
    let viewer = github.viewer().await?.value.login;
    println!("issue #{ISSUE_NUMBER} is {issue_id}; signed in as {viewer}");

    #[expect(
        clippy::disallowed_methods,
        reason = "a proof script dates its own text"
    )]
    let now_ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let sent_at = Timestamp(i64::try_from(now_ms)?);
    let body = format!("{PREFIX} comment_writes {}", sent_at.to_iso());
    let posted = github
        .add_comment(NewComment {
            issue_id: issue_id.clone(),
            repo: repo.clone(),
            issue_number: ISSUE_NUMBER,
            body: body.clone(),
        })
        .await?;
    let id = posted.value.comment.node_id.clone();
    println!("\nadd_comment: cost {:?}", posted.usage);
    println!("  answer: {:?}", posted.value);

    let result = steps(
        &github,
        &repo,
        &viewer,
        sent_at,
        &body,
        posted.value.comment,
    )
    .await;
    // Undo, whatever happened above.
    match github.delete_comment(id.clone()).await {
        Ok(_) | Err(GithubError::NotFound(_)) => println!("\n{id} is deleted"),
        Err(e) => println!("\nCOULD NOT DELETE {id}: {e} — delete it by hand"),
    }
    result
}

async fn steps(
    github: &RealGithub,
    repo: &RepoRef,
    viewer: &str,
    sent_at: Timestamp,
    body: &str,
    posted: Comment,
) -> Result<(), Error> {
    let mut ok = true;
    ok &= check(
        "the answer has the viewer as author",
        posted.author_login == viewer,
    );
    ok &= check("the answer has the body sent", posted.body == body);

    // The lookup of a lost post: since a minute before the send, the viewer's comment with the
    // identical body, created after the send.
    let since = Timestamp(sent_at.0 - 60_000).to_iso();
    let found = find(github, repo, &since, viewer, body).await?;
    println!("\nlookup since {since}: {found:?}");
    ok &= check("the lookup finds it by exact text", found.is_some());
    if let Some(found) = &found {
        ok &= check(
            "it is the same comment (id)",
            found.node_id == posted.node_id,
        );
        ok &= check(
            "with the same updated_at: the next read brings no event",
            found.updated_at == posted.updated_at,
        );
        // Seen on 2026-12-11: GraphQL's `avatarUrl` carries a `u=` parameter REST's
        // `avatar_url` does not. Both show the same picture; the cache keeps the answer's until
        // the comment changes, since a read with the same `updated_at` writes nothing.
        println!(
            "  info same avatar URL as REST: {} ({} / {})",
            found.author_avatar_url == posted.author_avatar_url,
            posted.author_avatar_url,
            found.author_avatar_url
        );
        ok &= check(
            "created after the send, with a minute of slack",
            found.created_at >= since,
        );
    }

    let edited_body = format!("{body}, edited");
    let edited = github
        .update_comment(CommentEdit {
            comment_id: posted.node_id.clone(),
            repo: repo.clone(),
            issue_number: ISSUE_NUMBER,
            body: edited_body.clone(),
        })
        .await?;
    println!("\nupdate_comment: cost {:?}", edited.usage);
    println!("  answer: {:?}", edited.value);
    let read = find(github, repo, &since, viewer, &edited_body).await?;
    ok &= check(
        "the read after the edit has the answer's updated_at",
        read.as_ref().map(|c| &c.updated_at) == Some(&edited.value.updated_at),
    );

    let deleted = github.delete_comment(posted.node_id.clone()).await?;
    println!("\ndelete_comment: cost {:?}", deleted.usage);
    let gone = find(github, repo, &since, viewer, &edited_body).await?;
    ok &= check("the list no longer has it", gone.is_none());
    let again = github.delete_comment(posted.node_id.clone()).await;
    println!("  a second delete: {again:?}");
    ok &= check(
        "a second delete is NotFound",
        matches!(again, Err(GithubError::NotFound(_))),
    );

    if ok {
        println!("\nall checks hold");
        Ok(())
    } else {
        Err("a check failed".into())
    }
}

async fn find(
    github: &RealGithub,
    repo: &RepoRef,
    since: &str,
    viewer: &str,
    body: &str,
) -> Result<Option<Comment>, Error> {
    let listed = github
        .list_comments_of_issue(IssueCommentsQuery {
            repo: repo.clone(),
            issue_number: ISSUE_NUMBER,
            since: Some(since.to_string()),
        })
        .await?;
    Ok(listed
        .value
        .into_iter()
        .find(|c| c.author_login == viewer && c.body == body && c.created_at.as_str() >= since))
}

fn check(what: &str, holds: bool) -> bool {
    println!("  {} {what}", if holds { "ok  " } else { "FAIL" });
    holds
}

async fn issue_node_id(token: &str) -> Result<String, Error> {
    let issue: serde_json::Value = reqwest::Client::new()
        .get(format!(
            "https://api.github.com/repos/kuxyy/pard/issues/{ISSUE_NUMBER}"
        ))
        .bearer_auth(token)
        .header("user-agent", "pard-proof")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(issue["node_id"]
        .as_str()
        .ok_or("the issue has no node_id")?
        .to_string())
}
