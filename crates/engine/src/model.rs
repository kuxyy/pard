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

/// The temporary `node_id` of the Project item of a new issue, named after the issue's.
pub fn new_item_id(issue_id: &str) -> String {
    format!("{issue_id}:item")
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
    /// A change made in pard and not settled yet, or the last one GitHub refused. `fields`
    /// already show a pending change (the overlay, ADR-0008 decision 2).
    pub write: Option<ItemWrite>,
}

/// Where the latest change made in pard to a Project item or an issue stands, for the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemWrite {
    /// Waiting to be sent, or sent and not answered yet.
    Pending,
    /// GitHub could not be reached: it is sent again later, with a growing wait.
    Retrying { error: String },
    /// GitHub refused it, or changed the field first: the field shows GitHub's value again.
    /// Kept until the next change to the item or the next start.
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

/// The type of a Project's own field. Fields that belong to the issue (title, assignees,
/// labels, repository and so on) are left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectFieldType {
    SingleSelect,
    Iteration,
    Text,
    Number,
    Date,
}

impl ProjectFieldType {
    /// The name kept in `cache.db`.
    pub fn as_str(self) -> &'static str {
        match self {
            ProjectFieldType::SingleSelect => "single_select",
            ProjectFieldType::Iteration => "iteration",
            ProjectFieldType::Text => "text",
            ProjectFieldType::Number => "number",
            ProjectFieldType::Date => "date",
        }
    }

    pub fn parse(text: &str) -> Option<ProjectFieldType> {
        Some(match text {
            "single_select" => ProjectFieldType::SingleSelect,
            "iteration" => ProjectFieldType::Iteration,
            "text" => ProjectFieldType::Text,
            "number" => ProjectFieldType::Number,
            "date" => ProjectFieldType::Date,
            _ => return None,
        })
    }
}

/// An option of a single-select field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldOption {
    pub id: String,
    pub name: String,
}

/// An iteration of an iteration field (a cycle).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldIteration {
    pub id: String,
    pub title: String,
    /// `YYYY-MM-DD`.
    pub start_date: String,
    /// In days.
    pub duration: u32,
}

/// A Project's own field. Options and iterations keep the Project's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectField {
    /// GraphQL `node_id`.
    pub id: String,
    pub name: String,
    pub data_type: ProjectFieldType,
    pub options: Vec<FieldOption>,
    pub iterations: Vec<FieldIteration>,
}

/// A Project's title and its own fields, in the Project's order, as GitHub returned them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteProject {
    pub id: String,
    pub title: String,
    pub fields: Vec<ProjectField>,
    /// The repositories linked to the Project (`ProjectV2.repositories`): where pard creates its
    /// issues (ADR-0011 decision 5).
    #[serde(default)]
    pub repositories: Vec<RepoRef>,
    /// GitHub's built-in workflows of the Project (`ProjectV2.workflows`), as last read. pard
    /// reads "Item added to project" (ADR-0011 decision 6); not "Auto-add to project" (ADR-0011).
    #[serde(default)]
    pub workflows: Vec<ProjectWorkflow>,
    /// Its page on github.com (`https://github.com/<users|orgs>/<login>/projects/<n>`), empty
    /// while unknown. Its Workflows page is where GitHub's auto-add is turned on.
    #[serde(default)]
    pub url: String,
    /// The Project's `readme` (Markdown), its overview page; `None` when empty (ADR-0011
    /// decision 9).
    #[serde(default)]
    pub readme: Option<String>,
    /// The Project's one-line description; `None` when empty.
    #[serde(default)]
    pub short_description: Option<String>,
    /// The Project's GitHub views, in GitHub's order (ADR-0011 decision 9).
    #[serde(default)]
    pub views: Vec<ProjectView>,
}

/// How a Project view draws its items (`ProjectV2View.layout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewLayout {
    Board,
    Table,
    Roadmap,
}

/// One sort key of a view: a field's name and its direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewSort {
    pub field: String,
    pub descending: bool,
}

/// One of a Project's GitHub views (`ProjectV2View`): read from GitHub, never stored as pard's
/// own. Fields are named as the Project names them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectView {
    /// GraphQL `node_id`.
    pub id: String,
    pub number: u64,
    pub name: String,
    pub layout: ViewLayout,
    /// GitHub's filter string, empty when the view has none.
    pub filter: String,
    /// A table's or roadmap's rows are grouped by these.
    pub group_by: Vec<String>,
    /// A board's columns.
    pub vertical_group_by: Vec<String>,
    pub sort_by: Vec<ViewSort>,
}

/// One of a Project's built-in workflows, as `ProjectV2.workflows` gives it. Turning one on or
/// editing it is done only on github.com (api-proof.md › Create and adapt Projects).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectWorkflow {
    /// GraphQL `node_id`.
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// GitHub's ISO 8601 UTC text.
    #[serde(default)]
    pub created_at: String,
    /// GitHub's ISO 8601 UTC text. Editing the workflow's filter does not move it
    /// (api-proof.md › Auto-add).
    pub updated_at: String,
}

/// The workflow that adds new issues from a repository to the Project.
pub const AUTO_ADD_WORKFLOW: &str = "Auto-add to project";

/// The workflow that sets the status of an item added to the Project.
pub const ITEM_ADDED_WORKFLOW: &str = "Item added to project";

impl RemoteProject {
    /// The workflow named `name`, when GitHub lists it and it is on.
    pub fn enabled_workflow(&self, name: &str) -> Option<&ProjectWorkflow> {
        self.workflows.iter().find(|w| w.name == name && w.enabled)
    }
}

/// Which of a Project's fields play pard's status, priority, cycle and estimate (ADR-0011
/// decision 3).
/// Kept per Project in `state.db`; `None` when the Project has no such field or the user
/// cleared it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectMapping {
    pub status_field_id: Option<String>,
    pub priority_field_id: Option<String>,
    pub cycle_field_id: Option<String>,
    /// A number field. Absent in mappings saved before it existed.
    #[serde(default)]
    pub estimate_field_id: Option<String>,
}

/// What a status option means to pard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StatusMeaning {
    Backlog,
    Todo,
    InProgress,
    Done,
    Canceled,
}

/// What a priority option means to pard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PriorityLevel {
    Urgent,
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MappedStatusOption {
    pub id: String,
    pub name: String,
    pub meaning: StatusMeaning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MappedPriorityOption {
    pub id: String,
    pub name: String,
    pub level: PriorityLevel,
}

/// A chosen Project for the UI: its fields, the mapping, and the mapped fields' options in the
/// Project's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub id: String,
    pub title: String,
    pub fields: Vec<ProjectField>,
    pub mapping: ProjectMapping,
    pub status_field_name: Option<String>,
    pub priority_field_name: Option<String>,
    pub cycle_field_name: Option<String>,
    pub estimate_field_name: Option<String>,
    pub status_options: Vec<MappedStatusOption>,
    pub priority_options: Vec<MappedPriorityOption>,
    /// The cycle field's iterations, oldest first.
    pub iterations: Vec<FieldIteration>,
    /// True once the Project's fields were read: a missing field is then really missing.
    pub fields_loaded: bool,
    /// The repositories linked to the Project, once read.
    pub repositories: Vec<RepoRef>,
    /// Its page on github.com, once read or created.
    pub url: Option<String>,
    /// The Project's `readme` (Markdown), once read; `None` when empty.
    pub readme: Option<String>,
    /// The Project's one-line description, once read; `None` when empty.
    pub short_description: Option<String>,
    /// The Project's GitHub views, in GitHub's order.
    pub views: Vec<ProjectView>,
    /// The status option a new issue gets in this Project, chosen in Sources; it applies while
    /// "Item added to project" is off (owner, 2026-12-11). `None`: the first option.
    pub initial_status: Option<String>,
    /// Whether GitHub's "Item added to project" is on: GitHub then decides the initial status,
    /// and pard sends none on its own adds.
    pub status_set_by_github: bool,
    /// The status option that workflow puts on new items, as pard learned it from the first
    /// read of the items it added; `None` until learned.
    pub github_status: Option<String>,
    /// A Project created or adapted in pard and not settled yet, or the last such change GitHub
    /// refused. The fields above already show it (the overlay).
    pub write: Option<ItemWrite>,
}
