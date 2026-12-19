//! Comment writes against the real GitHub (milestone 3): `addComment`, `updateIssueComment` and
//! `deleteIssueComment`, with the selections proven in
//! `scripts/proof/comment_writes.rs` (api-proof.md › Issue writes), and the REST list of one
//! issue's comments that looks up a post whose answer was lost.
//!
//! A write may reach GitHub and still lose its answer. What tells the cases apart is read here,
//! by pure functions tested offline: a request that never left (a refused connection, DNS) is
//! `Network` and safe to send again; one that left and got no answer (a client timeout, a
//! connection dropped, GitHub's `502` or `504`) is `NoAnswer`.

use reqwest::StatusCode;
use serde::Deserialize;

use super::{Answer, parse_graphql, read_graphql};
use crate::github::{
    CommentEdit, GithubError, IssueCommentsQuery, MUTATION_POINTS, Metered, NewComment,
    PostedComment, Usage,
};
use crate::model::{Comment, RepoRef};

/// How long a write waits for its answer. GitHub gives up on its own side after about 10 s and
/// answers `502` or `504`; past this the answer is taken as lost.
pub(crate) const WRITE_TIMEOUT_SECS: u64 = 30;

/// What the cache keeps of a comment (`db.rs`, table `comment`), with where it is.
pub(crate) const COMMENT_FRAGMENT: &str = "fragment comment on IssueComment {
  id databaseId body createdAt updatedAt
  author { login avatarUrl }
  issue { number repository { nameWithOwner } }
}";

/// `addComment`, which also answers the issue's new `updatedAt`.
pub(crate) const ADD_COMMENT_MUTATION: &str = "mutation($subject: ID!, $body: String!) {
  answer: addComment(input: { subjectId: $subject, body: $body }) {
    commentEdge { node { ...comment } }
    subject { ... on Issue { id updatedAt } }
  }
}";

pub(crate) const UPDATE_COMMENT_MUTATION: &str = "mutation($id: ID!, $body: String!) {
  answer: updateIssueComment(input: { id: $id, body: $body }) { issueComment { ...comment } }
}";

/// GitHub answers a delete with nothing but `clientMutationId`.
pub(crate) const DELETE_COMMENT_MUTATION: &str = "mutation($id: ID!) {
  answer: deleteIssueComment(input: { id: $id }) { clientMutationId }
}";

pub(crate) const DELETE_ISSUE_MUTATION: &str = "mutation($id: ID!) {
  answer: deleteIssue(input: { issueId: $id }) { clientMutationId }
}";

pub(crate) fn delete_issue_request(issue_id: &str) -> (String, serde_json::Value) {
    (
        DELETE_ISSUE_MUTATION.to_string(),
        serde_json::json!({ "id": issue_id }),
    )
}

pub(crate) fn add_comment_request(new: &NewComment) -> (String, serde_json::Value) {
    (
        format!("{ADD_COMMENT_MUTATION}\n{COMMENT_FRAGMENT}"),
        serde_json::json!({ "subject": new.issue_id, "body": new.body }),
    )
}

pub(crate) fn update_comment_request(edit: &CommentEdit) -> (String, serde_json::Value) {
    (
        format!("{UPDATE_COMMENT_MUTATION}\n{COMMENT_FRAGMENT}"),
        serde_json::json!({ "id": edit.comment_id, "body": edit.body }),
    )
}

pub(crate) fn delete_comment_request(comment_id: &str) -> (String, serde_json::Value) {
    (
        DELETE_COMMENT_MUTATION.to_string(),
        serde_json::json!({ "id": comment_id }),
    )
}

/// A write that failed before any answer: `connect` says the request never left (refused
/// connection, DNS, TLS), so sending it again is safe. Anything else (a timeout, a connection
/// dropped after sending) may have reached GitHub.
pub(crate) fn unanswered(connect: bool, error: String) -> GithubError {
    if connect {
        GithubError::Network(error)
    } else {
        GithubError::NoAnswer(error)
    }
}

/// Reads a write's answer with `parse`. GitHub's own `502` and `504` say only that it gave up
/// waiting, not whether the write was carried out.
pub(crate) fn read_write<T>(
    answer: &Answer,
    what: &str,
    parse: impl FnOnce(&str) -> Result<T, GithubError>,
) -> Result<T, GithubError> {
    if matches!(
        answer.status,
        StatusCode::BAD_GATEWAY | StatusCode::GATEWAY_TIMEOUT
    ) {
        return Err(GithubError::NoAnswer(format!(
            "{what}: HTTP {}",
            answer.status.as_u16()
        )));
    }
    read_graphql(answer, what, parse)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlComment {
    id: String,
    database_id: u64,
    body: String,
    created_at: String,
    updated_at: String,
    /// `null` for a deleted account; GitHub shows it as `ghost`.
    author: Option<GqlAuthor>,
    issue: Option<GqlIssueRef>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlAuthor {
    login: String,
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlIssueRef {
    number: u64,
    repository: GqlRepository,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlRepository {
    name_with_owner: String,
}

impl GqlComment {
    /// The comment as the cache keeps it. `repo` and `issue_number` stand in when GitHub did
    /// not say where it is.
    fn into_comment(self, repo: &RepoRef, issue_number: u64) -> Comment {
        let (repo, issue_number) = self
            .issue
            .and_then(|i| {
                let (owner, name) = i.repository.name_with_owner.split_once('/')?;
                Some((RepoRef::new(owner, name), i.number))
            })
            .unwrap_or_else(|| (repo.clone(), issue_number));
        let (author_login, author_avatar_url) = match self.author {
            Some(a) => (a.login, a.avatar_url.unwrap_or_default()),
            None => ("ghost".to_string(), String::new()),
        };
        Comment {
            node_id: self.id,
            database_id: self.database_id,
            repo,
            issue_number,
            author_login,
            author_avatar_url,
            body: self.body,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
struct AddData {
    answer: Option<AddAnswer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddAnswer {
    comment_edge: Option<CommentEdge>,
    subject: Option<IssueStamp>,
}

#[derive(Deserialize)]
struct CommentEdge {
    node: Option<GqlComment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IssueStamp {
    id: Option<String>,
    updated_at: Option<String>,
}

pub(crate) fn parse_posted(
    body: &str,
    new: &NewComment,
) -> Result<Metered<PostedComment>, GithubError> {
    let data: AddData = parse_graphql(body, &new.issue_id)?;
    let empty =
        || GithubError::Unexpected(format!("the comment on {} came back empty", new.issue_id));
    let answer = data.answer.ok_or_else(empty)?;
    let comment = answer
        .comment_edge
        .and_then(|e| e.node)
        .ok_or_else(empty)?
        .into_comment(&new.repo, new.issue_number);
    let stamp = answer.subject.ok_or_else(empty)?;
    Ok(Metered {
        value: PostedComment {
            issue_id: stamp.id.unwrap_or_else(|| new.issue_id.clone()),
            issue_updated_at: stamp.updated_at.ok_or_else(empty)?,
            comment,
        },
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

#[derive(Deserialize)]
struct UpdateData {
    answer: Option<UpdateAnswer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateAnswer {
    issue_comment: Option<GqlComment>,
}

pub(crate) fn parse_edited(
    body: &str,
    edit: &CommentEdit,
) -> Result<Metered<Comment>, GithubError> {
    let data: UpdateData = parse_graphql(body, &edit.comment_id)?;
    let comment = data
        .answer
        .and_then(|a| a.issue_comment)
        .ok_or_else(|| GithubError::Unexpected(format!("{} came back empty", edit.comment_id)))?;
    Ok(Metered {
        value: comment.into_comment(&edit.repo, edit.issue_number),
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

#[derive(Deserialize)]
struct DeleteData {
    answer: Option<serde_json::Value>,
}

pub(crate) fn parse_deleted(body: &str, comment_id: &str) -> Result<Metered<()>, GithubError> {
    let data: DeleteData = parse_graphql(body, comment_id)?;
    data.answer
        .ok_or_else(|| GithubError::Unexpected(format!("deleting {comment_id} came back empty")))?;
    Ok(Metered {
        value: (),
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

/// The path and query of one issue's comments, oldest first, 100 at most: the lookup only
/// needs the newest ones, which `since` keeps.
pub(crate) fn issue_comments_path(query: &IssueCommentsQuery) -> String {
    let mut path = format!(
        "repos/{}/{}/issues/{}/comments?per_page=100",
        query.repo.owner, query.repo.name, query.issue_number
    );
    if let Some(since) = &query.since {
        path.push_str("&since=");
        path.push_str(since);
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderMap;

    fn new_comment() -> NewComment {
        NewComment {
            issue_id: "I_1".into(),
            repo: RepoRef::new("kuxyy", "pard"),
            issue_number: 1,
            body: "Looks good".into(),
        }
    }

    fn answer(status: StatusCode, body: &str) -> Answer {
        Answer {
            status,
            headers: HeaderMap::new(),
            body: body.into(),
        }
    }

    /// The shape `scripts/proof/comment_writes.rs` saw from `addComment`.
    const POSTED: &str = r#"{"data":{"answer":{
        "commentEdge":{"node":{"id":"IC_kw1","databaseId":3651234567,"body":"Looks good",
          "createdAt":"2026-12-11T10:00:01Z","updatedAt":"2026-12-11T10:00:01Z",
          "author":{"login":"kuxyy","avatarUrl":"https://avatars.githubusercontent.com/u/1?v=4"},
          "issue":{"number":1,"repository":{"nameWithOwner":"kuxyy/pard"}}}},
        "subject":{"id":"I_1","updatedAt":"2026-12-11T10:00:01Z"}}}}"#;

    #[test]
    fn a_posted_comment_carries_every_cached_column_and_the_issues_new_date() {
        let posted = parse_posted(POSTED, &new_comment()).unwrap();
        assert_eq!(posted.usage, Usage::graphql(MUTATION_POINTS));
        assert_eq!(
            posted.value,
            PostedComment {
                comment: Comment {
                    node_id: "IC_kw1".into(),
                    database_id: 3_651_234_567,
                    repo: RepoRef::new("kuxyy", "pard"),
                    issue_number: 1,
                    author_login: "kuxyy".into(),
                    author_avatar_url: "https://avatars.githubusercontent.com/u/1?v=4".into(),
                    body: "Looks good".into(),
                    created_at: "2026-12-11T10:00:01Z".into(),
                    updated_at: "2026-12-11T10:00:01Z".into(),
                },
                issue_id: "I_1".into(),
                issue_updated_at: "2026-12-11T10:00:01Z".into(),
            }
        );
    }

    #[test]
    fn the_add_request_sends_the_issue_and_the_body_with_the_fragment() {
        let (query, variables) = add_comment_request(&new_comment());
        assert!(query.contains("addComment") && query.contains("fragment comment"));
        assert_eq!(
            variables,
            serde_json::json!({ "subject": "I_1", "body": "Looks good" })
        );
    }

    #[test]
    fn an_edited_comment_comes_back_whole_and_a_deleted_author_is_ghost() {
        let edit = CommentEdit {
            comment_id: "IC_kw1".into(),
            repo: RepoRef::new("kuxyy", "pard"),
            issue_number: 1,
            body: "Edited".into(),
        };
        let body = r#"{"data":{"answer":{"issueComment":{"id":"IC_kw1","databaseId":7,
            "body":"Edited","createdAt":"2026-12-11T10:00:01Z","updatedAt":"2026-12-11T10:05:00Z",
            "author":null,"issue":null}}}}"#;
        let edited = parse_edited(body, &edit).unwrap().value;
        assert_eq!(edited.body, "Edited");
        assert_eq!(edited.updated_at, "2026-12-11T10:05:00Z");
        assert_eq!(edited.author_login, "ghost");
        assert_eq!(
            (edited.repo, edited.issue_number),
            (RepoRef::new("kuxyy", "pard"), 1),
            "where the edit was sent, when GitHub does not say"
        );
    }

    #[test]
    fn a_delete_answers_nothing_but_a_missing_comment_is_not_found() {
        let done = r#"{"data":{"answer":{"clientMutationId":null}}}"#;
        assert_eq!(parse_deleted(done, "IC_1").unwrap().value, ());
        let gone = r#"{"data":{"answer":null},"errors":[{"type":"NOT_FOUND",
            "message":"Could not resolve to a node with the global id of 'IC_1'"}]}"#;
        assert_eq!(
            parse_deleted(gone, "IC_1").unwrap_err(),
            GithubError::NotFound("IC_1".into())
        );
    }

    #[test]
    fn a_refused_post_says_why() {
        let body = r#"{"data":{"answer":null},"errors":[{"type":"FORBIDDEN",
            "message":"Unable to create comment because issue is locked."}]}"#;
        assert_eq!(
            parse_posted(body, &new_comment()).unwrap_err(),
            GithubError::Unexpected("Unable to create comment because issue is locked.".into())
        );
    }

    /// api-proof.md › Issue writes: GitHub's `502` and `504` do not say whether the write was
    /// carried out, and a request cut after it left may have been.
    #[test]
    fn a_write_with_no_answer_is_told_apart_from_one_that_never_left() {
        for status in [StatusCode::BAD_GATEWAY, StatusCode::GATEWAY_TIMEOUT] {
            let lost = read_write(&answer(status, ""), "IC_1", |_| Ok(()));
            assert!(
                matches!(lost, Err(GithubError::NoAnswer(_))),
                "{status}: {lost:?}"
            );
        }
        let unavailable = read_write(&answer(StatusCode::SERVICE_UNAVAILABLE, ""), "IC_1", |_| {
            Ok(())
        });
        assert!(matches!(unavailable, Err(GithubError::Network(_))));
        assert!(matches!(
            unanswered(true, "connection refused".into()),
            GithubError::Network(_)
        ));
        assert!(matches!(
            unanswered(false, "operation timed out".into()),
            GithubError::NoAnswer(_)
        ));
    }

    #[test]
    fn the_lookup_lists_one_issues_comments_since_a_time() {
        let query = IssueCommentsQuery {
            repo: RepoRef::new("kuxyy", "pard"),
            issue_number: 12,
            since: Some("2026-12-11T09:59:00Z".into()),
        };
        assert_eq!(
            issue_comments_path(&query),
            "repos/kuxyy/pard/issues/12/comments?per_page=100&since=2026-12-11T09:59:00Z"
        );
    }
}
