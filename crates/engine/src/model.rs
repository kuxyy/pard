//! Domain types shared by the Replica, the Readers and the Sender.

use serde::{Deserialize, Serialize};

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
    pub labels: Vec<String>,
    pub updated_at: String,
}

/// An item of a GitHub Project (v2), as GitHub returned it.
///
/// Changing a field moves only the item's `updated_at`, never the issue's (API proof, part 1),
/// which is why Project items have a Reader of their own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteProjectItem {
    pub node_id: String,
    pub project_id: String,
    /// The issue's `node_id`. `None` for a draft item.
    pub content_id: Option<String>,
    /// Field name to its value as text: `Status` → `In progress`, `Priority` → `P1`.
    pub fields: std::collections::BTreeMap<String, String>,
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
    /// Label names. Colors are not read yet.
    pub labels: Vec<String>,
    pub updated_at: String,
    /// `node_id`s of its sub-issues, in id order.
    pub sub_issues: Vec<String>,
    /// `node_id`s of the issues it is blocked by, in id order.
    pub blocked_by: Vec<String>,
}

/// A Project item as the cache holds it. Its issue is `content_id`; Status, Priority and the
/// other fields are in `fields` by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectItem {
    pub node_id: String,
    pub project_id: String,
    /// The issue's `node_id`. `None` for a draft item.
    pub content_id: Option<String>,
    pub fields: std::collections::BTreeMap<String, String>,
    pub updated_at: String,
}
