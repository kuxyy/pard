//! Domain types shared by the Replica, the Readers and the Sender.

use serde::{Deserialize, Serialize};

pub use crate::planning::IssuePlanning;

/// A repository, as `owner/name`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RepoRef {
    pub owner: String,
    pub name: String,
}

impl RepoRef {
    pub fn new(owner: &str, name: &str) -> RepoRef {
        RepoRef {
            owner: owner.to_string(),
            name: name.to_string(),
        }
    }

    /// `owner/name`, the form GitHub uses in URLs and the key of a repository in the cache.
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IssueState {
    Open,
    Closed,
}

impl IssueState {
    pub fn as_str(self) -> &'static str {
        match self {
            IssueState::Open => "open",
            IssueState::Closed => "closed",
        }
    }
}

/// An issue as GitHub returned it. `updated_at` is GitHub's ISO 8601 UTC text
/// (`2026-12-09T10:00:00Z`), so text order is time order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteIssue {
    pub node_id: String,
    pub repo: RepoRef,
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: IssueState,
    pub labels: Vec<Label>,
    pub assignees: Vec<Assignee>,
    pub updated_at: String,
    /// Status, priority, effort and milestone (ADR-0012). Absent in an answer stored by the build
    /// before planning existed (`write_queue::finish_halfway` reads that case apart).
    #[serde(default)]
    pub planning: IssuePlanning,
}

/// An issue's label as GitHub returned it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub name: String,
    /// GitHub's six hex digits without `#` (`d73a4a`); empty when GitHub sent none.
    pub color: String,
}

/// A user assigned to an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignee {
    pub login: String,
    /// Empty when GitHub sent none.
    pub avatar_url: String,
}

/// Available labels and assignable users of a repository, for the label (`L`) and assignee (`A`)
/// pickers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoIssueOptions {
    pub repo: RepoRef,
    pub labels: Vec<Label>,
    pub assignees: Vec<Assignee>,
}

/// A comment on an issue, as GitHub returned it and the cache holds it. Its issue is named by
/// repository and number, which is all a comment carries: the UI's store finds the issue by its
/// key (`owner/name#12`), whether or not the issue was read first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub node_id: String,
    /// GitHub's numeric id (REST `id`), which the REST calls to edit or delete it take.
    pub database_id: u64,
    pub repo: RepoRef,
    pub issue_number: u64,
    /// `ghost` when the author's account was deleted.
    pub author_login: String,
    /// Empty when GitHub sent none.
    pub author_avatar_url: String,
    /// Markdown.
    pub body: String,
    pub created_at: String,
    /// Moves when the body is edited. ISO 8601 UTC text, so text order is time order.
    pub updated_at: String,
}

/// An open issue's links as GitHub returned them. Links carry no date, and adding one does not
/// move the issue's `updated_at` (API proof, part 1), so they are read again as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteIssueLinks {
    /// The issue's `node_id`.
    pub node_id: String,
    /// `node_id`s of its sub-issues.
    pub sub_issues: Vec<String>,
    /// `node_id`s of the issues it is blocked by.
    pub blocked_by: Vec<String>,
}

/// An issue as the cache holds it, for the UI's in-memory store (ADR-0006): the issue with its
/// links. The body is included; issue bodies are small next to documents and logs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub node_id: String,
    pub repo: RepoRef,
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: IssueState,
    pub labels: Vec<Label>,
    pub assignees: Vec<Assignee>,
    pub updated_at: String,
    /// Status, priority, effort and milestone (ADR-0012).
    pub planning: IssuePlanning,
    /// `node_id`s of its sub-issues, in id order.
    pub sub_issues: Vec<String>,
    /// `node_id`s of the issues it is blocked by, in id order.
    pub blocked_by: Vec<String>,
    /// A change made in pard to its title, body or state, or its creation, not settled yet, or
    /// the last one GitHub refused. The other fields already show a pending change (the
    /// overlay, ADR-0008 decision 2).
    pub write: Option<ItemWrite>,
}

/// The prefix of the temporary `node_id` of an issue created in pard and not confirmed yet. Its
/// `number` is 0 until GitHub gives it one.
pub const NEW_ISSUE_PREFIX: &str = "new-";

/// Where the latest change made in pard to an issue stands, for the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemWrite {
    /// Waiting to be sent, or sent and not answered yet.
    Pending,
    /// GitHub could not be reached: it is sent again later, with a growing wait.
    Retrying { error: String },
    /// GitHub refused it, or changed the field first: the field shows GitHub's value again.
    /// Kept until the next change to the issue or the next start.
    Rejected { reason: String },
}

/// Where a comment written, edited or deleted in pard stands, for the UI. The comment already
/// shows the change (the overlay); a post not settled yet has the id the UI chose for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommentWrite {
    /// Waiting to be sent, or sent and not answered yet.
    Pending,
    /// GitHub could not be reached, or a lost post was not found there: it is sent again later.
    Retrying { error: String },
    /// A post was sent and its answer never came: pard is looking for it on GitHub before
    /// sending it again, and holds the changes queued after it meanwhile.
    Unconfirmed,
    /// GitHub refused it: an edit or a delete shows GitHub's comment again; a refused post leaves
    /// the list and its text goes back to the comment box. Kept until the next change to the
    /// comment (or post on the issue) or the next start.
    Rejected { reason: String },
}
