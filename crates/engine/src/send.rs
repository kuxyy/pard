//! The Sender: write queue entry → GitHub call → settle (ADR-0005, ADR-0008 decision 3).
//!
//! An action ([`propose`] and its siblings) never touches the network: it checks what it can,
//! keeps the base value of every field it changes, adds `pending` entries to the write queue and
//! says what changed. The overlay (`replica::overlay`) shows the change at once.
//!
//! [`send_due`] runs inside `advance`, before the Readers. It takes the entries in order, paced
//! by the Budget under the secondary limits (ADR-0004), and settles each one:
//!
//! - GitHub's answer carries the object with every field the cache keeps: it is written to the
//!   cache in the three confirmation steps and the entry leaves the queue. The object is never
//!   read again for it (ADR-0005 point 3).
//! - A refusal: the entry becomes `rejected` with GitHub's reason, which takes it out of the
//!   overlay, so the field shows GitHub's value again.
//! - The network, GitHub's own trouble or a refused token: the entry waits and is sent again,
//!   2 s after the first failure and twice as long after each next one, up to 5 minutes. A rate
//!   limit waits for the time GitHub gives.
//! - No answer at all (a timeout, a dropped connection, a `502` or `504`) for a create, which
//!   GitHub may have carried out: the entry becomes `unknown` and is never sent again blindly. It
//!   is looked up by its exact text about 5 s after the send, and again at about 30 s; found, it
//!   is confirmed with what the lookup found; not found twice, it is sent again (decision log,
//!   2026-12-11). Nothing queued after it goes before that.
//!
//! Creating an issue into a Project is a chain of entries queued together: the create, the add
//! to the Project, then status and priority. The later ones name the new issue and item by
//! temporary ids; each confirmation hands GitHub's ids to the entries after it, in the same
//! transaction, and a refusal refuses the entries that depended on it.
//!
//! Before sending, the remote value is compared with the entry's base value (architecture.md ›
//! Conflicts): if GitHub changed the field since, GitHub's value wins and the entry is rejected
//! with a reason that says so; if GitHub already holds the target, nothing is sent.

pub(crate) mod batch;
pub(crate) mod comments;
pub(crate) mod notifications;
pub(crate) mod planning;
pub(crate) mod projects;
pub(crate) mod prs;
pub(crate) mod releases;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::clock::Timestamp;
use crate::db::{DbError, Storage};
use crate::github::{
    CreatedIssueQuery, Github, GithubError, IssueAssigneeChange, IssueEdit, IssueLabelChange,
    ItemFieldChange, Metered, NewIssue, ProjectAdd, RateReading, Usage,
};
use crate::model::{
    Assignee, Issue, IssueState, Label, NEW_ISSUE_PREFIX, ProjectFieldType, ProjectInfo, RepoRef,
    new_item_id,
};
use crate::planning::{NewIssuePlanning, PlanningChange};
use crate::replica::write_queue::{self, MutationId, Next, Response};
use crate::replica::{self, Changed, Created, overlay};
use crate::sync::SyncError;
use crate::sync::budget::Budget;

/// A single-select option: its id for GitHub and its name, which the cache keeps as the
/// field's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OptionValue {
    pub(crate) id: String,
    pub(crate) name: String,
}

/// Which of an issue's texts a change sets. Each is its own field for conflicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TextField {
    Title,
    Body,
}

impl TextField {
    fn name(self) -> &'static str {
        match self {
            TextField::Title => "Title",
            TextField::Body => "Description",
        }
    }
}

/// Who picked the option a [`Mutation::SetItemOption`] sets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Picked {
    /// The user: compared with GitHub's value before sending (architecture.md › Conflicts).
    #[default]
    User,
    /// The status auto-add sets on an issue it adds (the Project's initial status, or its
    /// first option): pard never rewrites a status already set (owner, 2026-12-11), so when
    /// GitHub already holds any value for the item it stays, and the change leaves the queue
    /// without a call or a refusal.
    AutoAdd,
    /// The user, on an issue created in pard, in the new-issue form: the item is new, so a value
    /// GitHub put there first (its "Item added to project" workflow) is not a change made on
    /// GitHub, and the pick goes over it.
    NewIssue,
}

impl Picked {
    fn is_user(&self) -> bool {
        *self == Picked::User
    }
}

/// What a write queue entry asks of GitHub, kept as JSON in its `payload`. Each kind keeps the
/// base value of every field it changes: the value shown when the user made the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Mutation {
    /// Sets a single-select field of a Project item to an option, or clears it.
    SetItemOption {
        project_id: String,
        item_id: String,
        field_id: String,
        /// The field's name: the key of its value in the cached item's `fields`.
        field_name: String,
        /// `None` clears the field.
        target: Option<OptionValue>,
        /// The field's value when the change was made; `None` when it was empty.
        base: Option<String>,
        /// Who picked the value: the user, or auto-add for an issue it adds.
        #[serde(default, skip_serializing_if = "Picked::is_user")]
        picked: Picked,
    },
    /// Sets an issue's title or body.
    SetIssueText {
        issue_id: String,
        field: TextField,
        target: String,
        base: String,
    },
    /// Closes or reopens an issue.
    SetIssueState {
        issue_id: String,
        target: IssueState,
        base: IssueState,
    },
    /// Sets or clears an issue's status, priority, effort or milestone (`send::planning`).
    SetIssuePlanning(planning::Write),
    /// Adds labels to an issue without touching its other labels.
    AddIssueLabels {
        issue_id: String,
        repo: RepoRef,
        labels: Vec<Label>,
    },
    /// Removes labels from an issue without touching its other labels.
    RemoveIssueLabels {
        issue_id: String,
        repo: RepoRef,
        labels: Vec<String>,
    },
    /// Adds assignees to an issue without touching its other assignees.
    AddIssueAssignees {
        issue_id: String,
        repo: RepoRef,
        assignees: Vec<Assignee>,
    },
    /// Removes assignees from an issue without touching its other assignees.
    RemoveIssueAssignees {
        issue_id: String,
        repo: RepoRef,
        assignees: Vec<String>,
    },
    /// Creates an issue. `issue_id` is the temporary id it is shown with until GitHub answers.
    CreateIssue {
        issue_id: String,
        repo: RepoRef,
        title: String,
        body: String,
        /// When it was last sent, in ms, written before sending: the lookup of an `unknown`
        /// create looks for issues created since then. `None` until sent.
        #[serde(default)]
        sent_at: Option<i64>,
        /// Lookups already made since that send that did not find it.
        #[serde(default)]
        lookups: u32,
        /// What the form picked besides the text: status, priority, effort, milestone, labels.
        #[serde(default)]
        picks: Box<planning::NewPicks>,
    },
    /// Adds an issue to a Project. `item_id` is the temporary id the item is shown with until
    /// GitHub answers; `issue_id` may be a temporary id until the create before it is confirmed.
    AddToProject {
        project_id: String,
        item_id: String,
        issue_id: String,
    },
    /// Posts a comment on an issue (`send::comments`).
    PostComment(comments::Post),
    /// Replaces the body of one of the viewer's comments.
    EditComment(comments::Edit),
    /// Deletes one of the viewer's comments.
    DeleteComment(comments::Delete),
    /// Creates pard's default Project (`send::projects`).
    CreateProject(projects::Create),
    /// Replaces a single-select field's options.
    SetFieldOptions(projects::SetOptions),
    /// Adds a field to a Project.
    CreateField(projects::NewField),
    /// Links a repository to a Project.
    LinkRepository(projects::Link),
    /// Replaces a Project's readme.
    SetProjectReadme(projects::SetReadme),
    /// Marks a GitHub notification thread read (`PATCH /notifications/threads/{id}`).
    MarkThreadRead {
        key: String,
        thread_id: String,
        observed_revision: String,
    },
    /// Marks a GitHub notification thread done (`DELETE /notifications/threads/{id}`).
    MarkThreadDone {
        key: String,
        thread_id: String,
        observed_revision: String,
    },
    /// Creates a remote release draft (`draft=true`, M10).
    CreateReleaseDraft(releases::CreateDraft),
    /// Edits changed fields of a release draft (M10).
    EditReleaseDraft(releases::EditDraft),
    /// Explicitly publishes a release draft (`draft=false`, M10).
    PublishRelease(releases::PublishDraft),
    /// Actions control command (dispatch, re-run, cancel).
    Actions(crate::actions::send::ActionsMutation),
    /// Posts a comment on a pull request (`send::prs`).
    PostPrComment(prs::PostPrComment),
    /// Submits an approve or request-changes review on a pull request (`send::prs`).
    SubmitPrReview(prs::SubmitPrReview),
    /// Converts a PR to draft or marks it ready for review (`send::prs`).
    SetPrDraft(prs::SetPrDraft),
    /// Retries failed jobs of an Actions run or re-requests a check suite (`send::prs`).
    RetryFailedCheck(prs::RetryFailedCheck),
    /// Merges a pull request with expected head OID precondition (`send::prs`).
    MergePr(prs::MergePr),
    /// Deletes a merged PR's head branch (`send::prs`).
    DeletePrBranch(prs::DeletePrBranch),
    /// Requests a review from one user on a pull request (`send::prs`).
    RequestPrReviewer(prs::RequestPrReviewer),
}

impl Mutation {
    /// The Project item it changes or adds.
    pub(crate) fn item_id(&self) -> Option<&str> {
        match self {
            Mutation::SetItemOption { item_id, .. } | Mutation::AddToProject { item_id, .. } => {
                Some(item_id)
            }
            _ => None,
        }
    }

    /// The issue it changes or creates.
    pub(crate) fn issue_id(&self) -> Option<&str> {
        match self {
            Mutation::SetIssueText { issue_id, .. }
            | Mutation::SetIssueState { issue_id, .. }
            | Mutation::AddIssueLabels { issue_id, .. }
            | Mutation::RemoveIssueLabels { issue_id, .. }
            | Mutation::AddIssueAssignees { issue_id, .. }
            | Mutation::RemoveIssueAssignees { issue_id, .. }
            | Mutation::CreateIssue { issue_id, .. } => Some(issue_id),
            Mutation::SetIssuePlanning(write) => Some(&write.issue_id),
            _ => None,
        }
    }

    /// The release it creates, edits or publishes (M10).
    pub(crate) fn release_id(&self) -> Option<&str> {
        match self {
            Mutation::CreateReleaseDraft(c) => Some(&c.temporary_id),
            Mutation::EditReleaseDraft(e) => Some(&e.release_id),
            Mutation::PublishRelease(p) => Some(&p.release_id),
            _ => None,
        }
    }

    /// The pull request it changes, if any.
    pub(crate) fn pr_id(&self) -> Option<&str> {
        match self {
            Mutation::PostPrComment(m) => Some(&m.pr_id),
            Mutation::SubmitPrReview(m) => Some(&m.pr_id),
            Mutation::SetPrDraft(m) => Some(&m.pr_id),
            Mutation::RetryFailedCheck(m) => Some(&m.pr_id),
            Mutation::MergePr(m) => Some(&m.pr_id),
            Mutation::DeletePrBranch(m) => Some(&m.pr_id),
            Mutation::RequestPrReviewer(m) => Some(&m.pr_id),
            _ => None,
        }
    }

    /// Applies the change to an item's fields, as the overlay shows it.
    pub(crate) fn apply(&self, fields: &mut BTreeMap<String, String>) {
        if let Mutation::SetItemOption {
            field_name, target, ..
        } = self
        {
            match target {
                Some(option) => {
                    fields.insert(field_name.clone(), option.name.clone());
                }
                None => {
                    fields.remove(field_name);
                }
            }
        }
    }

    /// Whether it is pard's default status for an item whose `fields` (GitHub's, as last read)
    /// already hold a value for its field: it leaves the queue without a call when sent
    /// (`give_way`), and the overlay does not show it.
    pub(crate) fn gives_way_to(&self, fields: &BTreeMap<String, String>) -> bool {
        matches!(
            self,
            Mutation::SetItemOption { field_name, picked: Picked::AutoAdd, .. }
                if fields.contains_key(field_name)
        )
    }

    /// Applies the change to an issue, as the overlay shows it.
    pub(crate) fn apply_issue(&self, issue: &mut Issue) {
        match self {
            Mutation::SetIssueText { field, target, .. } => match field {
                TextField::Title => issue.title.clone_from(target),
                TextField::Body => issue.body.clone_from(target),
            },
            Mutation::SetIssueState { target, .. } => issue.state = *target,
            Mutation::SetIssuePlanning(write) => write.apply_issue(issue),
            Mutation::AddIssueLabels { labels, .. } => {
                for label in labels {
                    if !issue
                        .labels
                        .iter()
                        .any(|l| l.name.eq_ignore_ascii_case(&label.name))
                    {
                        issue.labels.push(label.clone());
                    }
                }
            }
            Mutation::RemoveIssueLabels { labels, .. } => {
                issue
                    .labels
                    .retain(|l| !labels.iter().any(|r| l.name.eq_ignore_ascii_case(r)));
            }
            Mutation::AddIssueAssignees { assignees, .. } => {
                for assignee in assignees {
                    if !issue
                        .assignees
                        .iter()
                        .any(|a| a.login.eq_ignore_ascii_case(&assignee.login))
                    {
                        issue.assignees.push(assignee.clone());
                    }
                }
            }
            Mutation::RemoveIssueAssignees { assignees, .. } => {
                issue
                    .assignees
                    .retain(|a| !assignees.iter().any(|r| a.login.eq_ignore_ascii_case(r)));
            }
            _ => {}
        }
    }

    /// Whether sending it twice does no harm: true for every mutation that sets a value, for an
    /// add (GitHub answers the item already there) and for a delete (a second one finds
    /// nothing). An entry left `sending` by a crash is then simply sent again. A create or a
    /// post is not: GitHub would make a second issue or comment, so a lost one is looked up
    /// first (`look_up`, `comments::look_up`).
    pub(crate) fn is_idempotent(&self) -> bool {
        !matches!(
            self,
            Mutation::CreateIssue { .. }
                | Mutation::PostComment(_)
                | Mutation::CreateProject(_)
                | Mutation::CreateField(_)
                | Mutation::CreateReleaseDraft(_)
                | Mutation::PublishRelease(_)
                | Mutation::PostPrComment(_)
                | Mutation::SubmitPrReview(_)
                | Mutation::RetryFailedCheck(_)
                | Mutation::MergePr(_)
                | Mutation::Actions(
                    crate::actions::send::ActionsMutation::DispatchWorkflow { .. }
                        | crate::actions::send::ActionsMutation::RerunWorkflowRun { .. }
                )
        )
    }

    /// The field it sets, as (object, field), for chains of changes to one field.
    fn field_key(&self) -> Option<(&str, &str)> {
        match self {
            Mutation::SetItemOption {
                item_id, field_id, ..
            } => Some((item_id, field_id)),
            Mutation::SetIssueText {
                issue_id, field, ..
            } => Some((
                issue_id,
                match field {
                    TextField::Title => "title",
                    TextField::Body => "body",
                },
            )),
            Mutation::SetIssueState { issue_id, .. } => Some((issue_id, "state")),
            Mutation::SetIssuePlanning(write) => Some(write.field_key()),
            _ => None,
        }
    }

    /// The value it sets, as text.
    fn target_text(&self) -> Option<String> {
        match self {
            Mutation::SetItemOption { target, .. } => target.as_ref().map(|t| t.name.clone()),
            Mutation::SetIssueText { target, .. } => Some(target.clone()),
            Mutation::SetIssueState { target, .. } => Some(target.as_str().to_string()),
            Mutation::SetIssuePlanning(write) => write.target_text(),
            _ => None,
        }
    }

    /// The base value, as text.
    fn base_text(&self) -> Option<String> {
        match self {
            Mutation::SetItemOption { base, .. } => base.clone(),
            Mutation::SetIssueText { base, .. } => Some(base.clone()),
            Mutation::SetIssueState { base, .. } => Some(base.as_str().to_string()),
            Mutation::SetIssuePlanning(write) => write.base_text(),
            _ => None,
        }
    }

    /// The same change made on top of `base` (text from [`Mutation::base_text`] of another
    /// change to the same field).
    fn with_base(&self, base: Option<String>) -> Mutation {
        let mut changed = self.clone();
        match &mut changed {
            Mutation::SetItemOption { base: b, .. } => *b = base,
            Mutation::SetIssueText { base: b, .. } => *b = base.unwrap_or_default(),
            Mutation::SetIssueState { base: b, .. } => {
                *b = if base.as_deref() == Some("closed") {
                    IssueState::Closed
                } else {
                    IssueState::Open
                }
            }
            Mutation::SetIssuePlanning(write) => *write = write.with_base(base),
            _ => {}
        }
        changed
    }

    /// The issue or item that must exist on GitHub before it is sent. A create's own id, and an
    /// add's item id, are what GitHub will make.
    fn needs(&self) -> Option<&str> {
        match self {
            Mutation::CreateIssue { .. } => None,
            Mutation::AddToProject { issue_id, .. } => Some(issue_id),
            other => other.item_id().or(other.issue_id()),
        }
    }

    /// The issue or item it makes on GitHub, by the temporary id it has until GitHub answers.
    fn makes(&self) -> Option<&str> {
        match self {
            Mutation::CreateIssue { issue_id, .. } => Some(issue_id),
            Mutation::AddToProject { item_id, .. } => Some(item_id),
            _ => None,
        }
    }

    /// Every id of an issue or item it names.
    fn ids(&self) -> Vec<&str> {
        match self {
            Mutation::AddToProject {
                item_id, issue_id, ..
            } => vec![item_id, issue_id],
            other => other
                .item_id()
                .into_iter()
                .chain(other.issue_id())
                .collect(),
        }
    }

    /// The same mutation naming `to` wherever it named `from`; `None` when it never did.
    fn renamed(&self, from: &str, to: &str) -> Option<Mutation> {
        if !self.ids().contains(&from) {
            return None;
        }
        let swap = |id: &mut String| {
            if id == from {
                *id = to.to_string();
            }
        };
        let mut renamed = self.clone();
        match &mut renamed {
            Mutation::SetItemOption { item_id, .. } => swap(item_id),
            Mutation::SetIssueText { issue_id, .. }
            | Mutation::SetIssueState { issue_id, .. }
            | Mutation::AddIssueLabels { issue_id, .. }
            | Mutation::RemoveIssueLabels { issue_id, .. }
            | Mutation::AddIssueAssignees { issue_id, .. }
            | Mutation::RemoveIssueAssignees { issue_id, .. }
            | Mutation::CreateIssue { issue_id, .. } => swap(issue_id),
            Mutation::SetIssuePlanning(write) => swap(&mut write.issue_id),
            Mutation::AddToProject {
                item_id, issue_id, ..
            } => {
                swap(item_id);
                swap(issue_id);
            }
            Mutation::PostComment(_)
            | Mutation::EditComment(_)
            | Mutation::DeleteComment(_)
            | Mutation::CreateProject(_)
            | Mutation::SetFieldOptions(_)
            | Mutation::CreateField(_)
            | Mutation::LinkRepository(_)
            | Mutation::SetProjectReadme(_)
            | Mutation::MarkThreadRead { .. }
            | Mutation::MarkThreadDone { .. }
            | Mutation::CreateReleaseDraft(_)
            | Mutation::EditReleaseDraft(_)
            | Mutation::PublishRelease(_)
            | Mutation::Actions(_)
            | Mutation::PostPrComment(_)
            | Mutation::SubmitPrReview(_)
            | Mutation::SetPrDraft(_)
            | Mutation::RetryFailedCheck(_)
            | Mutation::MergePr(_)
            | Mutation::DeletePrBranch(_)
            | Mutation::RequestPrReviewer(_) => {}
        }
        Some(renamed)
    }

    /// What the UI must fetch again when its entry moves.
    fn changed(&self) -> Changed {
        Changed {
            issues: self.issue_id().into_iter().map(str::to_string).collect(),
            project_items: self.item_id().into_iter().map(str::to_string).collect(),
            ..Changed::default()
        }
    }

    pub(crate) fn parse(payload: &str) -> Option<Mutation> {
        serde_json::from_str(payload).ok()
    }
}

/// Which of pard's fields an action changes, through the Project's mapping (ADR-0011 decision 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldRole {
    Status,
    Priority,
}

impl FieldRole {
    fn name(self) -> &'static str {
        match self {
            FieldRole::Status => "status",
            FieldRole::Priority => "priority",
        }
    }
}

/// The Project a new issue goes into, with its status and priority as option ids of the fields
/// the Project maps to them (`None` leaves a field empty).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewIssueProject {
    pub project_id: String,
    pub status: Option<String>,
    pub priority: Option<String>,
}

/// A new issue GitHub refused, as it was made: what the new-issue form needs to show it again
/// (decision log 2026-12-11, a refused create).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedCreate {
    pub repo: RepoRef,
    pub title: String,
    pub body: String,
    /// The Project it was going into, with the status and priority picked. A pick on a field the
    /// Project no longer maps to that role comes back empty.
    pub project: Option<NewIssueProject>,
    /// The status, priority, effort and milestone picked, by name.
    pub planning: NewIssuePlanning,
    /// The labels picked.
    pub labels: Vec<String>,
    /// GitHub's reason.
    pub reason: String,
}

/// A change the user makes, for [`crate::Engine::execute`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Sets an issue's status or priority in one of the chosen Projects to an option of the
    /// field the Project maps to that role, or clears it (`option_id: None`). Only for an issue
    /// that already has an item in that Project.
    SetField {
        issue_id: String,
        project_id: String,
        role: FieldRole,
        option_id: Option<String>,
    },
    /// Changes an issue's title, body or both; `None` leaves one as it is. Each changed text is
    /// its own write, so a conflict on one keeps the other.
    EditIssue {
        issue_id: String,
        title: Option<String>,
        body: Option<String>,
    },
    /// Closes or reopens an issue.
    SetIssueState { issue_id: String, state: IssueState },
    /// Sets or clears an issue's status, priority, effort or milestone on one or many issues,
    /// by option name or milestone title (ADR-0012). All or nothing: when a repository lacks
    /// the status, field, option or milestone, nothing is queued and the error names it.
    SetIssuePlanning {
        issue_ids: Vec<String>,
        change: PlanningChange,
    },
    /// Adds and/or removes labels on one or many issues without touching their other labels.
    ChangeIssueLabels {
        issue_ids: Vec<String>,
        add: Vec<String>,
        remove: Vec<String>,
    },
    /// Adds and/or removes assignees (by login) on one or many issues without touching their
    /// other assignees.
    ChangeIssueAssignees {
        issue_ids: Vec<String>,
        add: Vec<String>,
        remove: Vec<String>,
    },
    /// Creates an issue in `repo`, and puts it into `project` when given (ADR-0011 decision 5).
    /// `temporary_id` names it until GitHub answers: the UI chooses it, so the issue it shows
    /// at once is the one the engine shows; it starts with `new-`.
    /// `replaces` names a refused new issue this one is made again from: it leaves the queue in
    /// the same step.
    CreateIssue {
        temporary_id: String,
        repo: RepoRef,
        title: String,
        body: String,
        /// What the form picked besides the text, by name; sent in the same call.
        planning: NewIssuePlanning,
        labels: Vec<String>,
        project: Option<NewIssueProject>,
        replaces: Option<String>,
    },
    /// Discards a new issue GitHub refused, with its text and the steps that depended on it.
    DiscardCreate { issue_id: String },
    /// Posts a comment on an issue of the chosen sources. `local_id` is the id the comment
    /// carries until GitHub gives it one, chosen by the UI so its own copy and the engine's are
    /// the same comment; it must start with `pending:`. Clears the issue's comment draft.
    PostComment {
        issue_id: String,
        local_id: String,
        body: String,
    },
    /// Replaces the body of one of the viewer's comments.
    EditComment { comment_id: String, body: String },
    /// Deletes one of the viewer's comments.
    DeleteComment { comment_id: String },
    /// Creates pard's default Project for `repos` (ADR-0011 decision 2), linked to all of them,
    /// and makes it a chosen source at once, with its mapping set. `temporary_id` names it until
    /// GitHub answers: the UI chooses it (`new-…`). The open issues of `repos` pard holds go
    /// into it too (auto-add, always on).
    CreateProject {
        temporary_id: String,
        title: String,
        repos: Vec<RepoRef>,
    },
    /// Replaces a chosen Project's readme; an empty one clears it.
    SetProjectReadme { project_id: String, readme: String },
    /// Links a repository to a chosen Project.
    LinkRepository { project_id: String, repo: RepoRef },
    /// Adds a field a chosen Project lacks, with pard's options, and maps it at once (ADR-0011
    /// decision 4).
    AddProjectField {
        project_id: String,
        field: projects::MissingField,
    },
    /// Marks an inbox row read: queues `PATCH /notifications/threads/{id}` for a GitHub thread,
    /// or stores the observed read revision in `state.db` for a local-only alert.
    MarkInboxRead {
        key: String,
        observed_revision: String,
    },
    /// Marks an inbox row done: queues `DELETE /notifications/threads/{id}` for a GitHub thread,
    /// or stores the observed done revision in `state.db` for a local-only alert. The row leaves
    /// the Inbox at once.
    MarkInboxDone {
        key: String,
        observed_revision: String,
    },
    /// Snoozes a thread or local subject/reason `state_key` until a future UTC deadline (`until_ms`).
    SnoozeInbox { state_key: String, until_ms: i64 },
    /// Clears a snooze on `state_key` (undo snooze).
    UnsnoozeInbox { state_key: String },
    /// Mutes a thread or local subject/reason `state_key` until unmuted, hiding future occurrences.
    MuteInbox { state_key: String },
    /// Unmutes a previously muted `state_key`.
    UnmuteInbox { state_key: String },
    /// Creates a remote release draft (`draft=true`, M10).
    CreateReleaseDraft {
        temporary_id: String,
        repo: RepoRef,
        tag_name: String,
        target_commitish: String,
        name: String,
        body: String,
        prerelease: bool,
    },
    /// Patches only changed fields of a release draft (M10).
    EditReleaseDraft {
        release_id: String,
        tag_name: Option<String>,
        target_commitish: Option<String>,
        name: Option<String>,
        body: Option<String>,
        prerelease: Option<bool>,
    },
    /// Explicitly publishes a saved release draft (`draft=false`, M10).
    PublishRelease {
        release_id: String,
        reviewed_revision: String,
        expected_target_oid: Option<String>,
    },
    /// Discards a local/refused release draft and its unsent state (M10).
    DiscardReleaseDraft { repo: RepoRef, release_id: String },
    /// Posts a conversation comment on a pull request.
    PostPrComment {
        pr_id: String,
        local_id: String,
        body: String,
    },
    /// Submits an approve or request-changes review on a pull request.
    SubmitPrReview {
        pr_id: String,
        local_id: String,
        head_oid: String,
        event: crate::prs::ReviewEvent,
        body: String,
    },
    /// Converts a pull request to draft or marks it ready for review.
    SetPrDraft { pr_id: String, is_draft: bool },
    /// Retries a supported failed check (Actions run failed jobs or check suite re-request).
    RetryFailedCheck {
        pr_id: String,
        head_oid: String,
        target: crate::prs::RetryCheckTarget,
    },
    /// Merges a pull request with expected head OID precondition and optional merge method.
    MergePr {
        pr_id: String,
        expected_head_oid: String,
        method: Option<crate::prs::MergeMethod>,
    },
    /// Deletes a merged PR's head branch on a separate request.
    DeletePrBranch {
        pr_id: String,
        head_repo: RepoRef,
        head_ref_id: String,
        head_ref_name: String,
        expected_head_oid: String,
    },
    /// Requests a review from one GitHub user on an open pull request.
    RequestPrReviewer {
        pr_id: String,
        reviewer_login: String,
    },
}

/// Why an action was not taken. Nothing was queued.
#[derive(Debug, thiserror::Error)]
pub enum ActionError {
    #[error("the Project {0} is not among the chosen sources")]
    ProjectNotChosen(String),
    #[error("the issue is not in this Project; adding it comes later")]
    NotInProject {
        issue_id: String,
        project_id: String,
    },
    #[error("no field plays {} in this Project", .0.name())]
    NoField(FieldRole),
    #[error("{option_id} is not an option of the field {field}")]
    UnknownOption { option_id: String, field: String },
    #[error("the issue {0} is not in the local copy")]
    UnknownIssue(String),
    #[error("the issue is not created on GitHub yet; try again once it has its number")]
    NotCreatedYet(String),
    #[error("{0} is not a new issue GitHub refused")]
    NotRefused(String),
    #[error("an issue needs a title")]
    EmptyTitle,
    #[error("{0} cannot name a new issue: it must start with new- and be unused")]
    BadTemporaryId(String),
    #[error("the comment {0} is not in the local copy, or is not posted yet")]
    UnknownComment(String),
    #[error("a comment needs some text")]
    EmptyComment,
    #[error("only your own comments can be changed here")]
    NotYourComment,
    #[error("pard does not know yet who you are on GitHub; try again after the next sync")]
    ViewerUnknown,
    #[error("{0} is not an id pard can give a new comment")]
    BadLocalId(String),
    #[error("a Project needs a title")]
    EmptyProjectTitle,
    #[error("choose at least one repository for the Project")]
    NoRepository,
    #[error("this Project already has a {0} field")]
    FieldExists(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{repo} has no {missing}")]
    NoPlanning { repo: String, missing: String },
    #[error("the Project is not created on GitHub yet; try again once it is")]
    ProjectNotCreatedYet(String),
    #[error("{0} cannot be both added and removed in the same action")]
    ConflictingChange(String),
    #[error("the release {0} is not in the local copy")]
    UnknownRelease(String),
    #[error("{0}")]
    InvalidRelease(String),
    #[error("{0}")]
    NotFound(String),
    #[error(transparent)]
    Db(#[from] DbError),
}

/// The option `option_id` of the field `project` maps to `role`.
fn mapped_option(
    project: &ProjectInfo,
    role: FieldRole,
    option_id: Option<String>,
) -> Result<(&crate::model::ProjectField, Option<OptionValue>), ActionError> {
    let field_id = match role {
        FieldRole::Status => project.mapping.status_field_id.as_ref(),
        FieldRole::Priority => project.mapping.priority_field_id.as_ref(),
    };
    let field = field_id
        .and_then(|id| project.fields.iter().find(|f| &f.id == id))
        .filter(|f| f.data_type == ProjectFieldType::SingleSelect)
        .ok_or(ActionError::NoField(role))?;
    let target = match option_id {
        None => None,
        Some(option_id) => Some(
            field
                .options
                .iter()
                .find(|o| o.id == option_id)
                .map(|o| OptionValue {
                    id: o.id.clone(),
                    name: o.name.clone(),
                })
                .ok_or_else(|| ActionError::UnknownOption {
                    option_id,
                    field: field.name.clone(),
                })?,
        ),
    };
    Ok((field, target))
}

/// Queues `action` (a [`Action::SetField`]) against `project` (a chosen Project, with its fields
/// and mapping) and says which item now shows something else. A change to the value already
/// shown queues nothing. Worked out again when the add of its item left the queue meanwhile
/// ([`commit`]).
pub(crate) fn propose(
    storage: &Storage,
    project: &ProjectInfo,
    issue_id: String,
    role: FieldRole,
    option_id: Option<String>,
) -> Result<Changed, ActionError> {
    // Twice is enough: once the add left the queue, its item is in the cache, or it is gone.
    for _ in 0..3 {
        let Some(planned) = plan(storage, project, issue_id.clone(), role, option_id.clone())?
        else {
            return Ok(Changed::default());
        };
        if let Some(changed) = commit(storage, planned)? {
            return Ok(changed);
        }
    }
    Err(ActionError::NotInProject {
        issue_id,
        project_id: project.id.clone(),
    })
}

/// A change worked out against the queue and the cache as they were, for [`commit`].
pub(crate) struct Planned {
    mutation: Mutation,
    promoted: Vec<MutationId>,
    /// The entry that makes the temporary item the change names, when it does.
    maker: Option<(MutationId, String)>,
    project_id: String,
    /// The issue whose watch a status change ends (`auto_add::unwatch`).
    unwatch: Option<String>,
}

/// Works out [`propose`]'s change; `None` when it would change nothing.
pub(crate) fn plan(
    storage: &Storage,
    project: &ProjectInfo,
    issue_id: String,
    role: FieldRole,
    option_id: Option<String>,
) -> Result<Option<Planned>, ActionError> {
    let (field, target) = mapped_option(project, role, option_id)?;
    // The queue first, then the cache: an entry settled in between shows up in the cache.
    let entries = write_queue::entries(&storage.state)?;
    let item = storage.cache_reader.call(|c| {
        let Some(item_id) = replica::item_of_issue(c, &project.id, &issue_id)? else {
            return Ok(None);
        };
        replica::read_item(c, &item_id)
    })?;
    let parsed = overlay::parse(&entries);
    // An issue of GitHub's whose add is still queued (auto-add) shows in the Project already: the
    // change names the add's item, and goes after it (`promoted`).
    let item = item.or_else(|| {
        overlay::added_items(&parsed).into_iter().find(|i| {
            i.project_id == project.id
                && i.content_id.as_deref() == Some(issue_id.as_str())
                && !issue_id.starts_with(NEW_ISSUE_PREFIX)
        })
    });
    let Some(mut item) = item else {
        return Err(ActionError::NotInProject {
            issue_id,
            project_id: project.id.clone(),
        });
    };
    overlay::apply(std::slice::from_mut(&mut item), &parsed);
    let base = item.fields.get(&field.name).cloned();
    if base.as_deref() == target.as_ref().map(|t| t.name.as_str()) {
        return Ok(None);
    }
    forget_refusals_of(storage, &parsed, &item.node_id)?;
    let maker = parsed.iter().find_map(|(entry, m)| {
        (m.makes() == Some(item.node_id.as_str())).then(|| (entry.id, item.node_id.clone()))
    });
    let mutation = Mutation::SetItemOption {
        project_id: project.id.clone(),
        item_id: item.node_id.clone(),
        field_id: field.id.clone(),
        field_name: field.name.clone(),
        target,
        base,
        picked: Picked::User,
    };
    let promoted = depended_on(storage, &parsed, std::slice::from_ref(&mutation))?;
    Ok(Some(Planned {
        mutation,
        promoted,
        maker,
        project_id: project.id.clone(),
        unwatch: (role == FieldRole::Status)
            .then_some(item.content_id)
            .flatten(),
    }))
}

/// Queues a [`plan`]ned change, checking in the same transaction that the add of its item is
/// still queued, or taking GitHub's item id when it was just confirmed. `None`: the add left the
/// queue since the plan, so nothing was queued and the change must be worked out again.
pub(crate) fn commit(storage: &Storage, planned: Planned) -> Result<Option<Changed>, DbError> {
    let Planned {
        mutation,
        promoted,
        maker,
        project_id,
        unwatch,
    } = planned;
    let rename = |payload: &str, from: &str, to: &str| {
        let renamed = Mutation::parse(payload)?.renamed(from, to)?;
        to_payload(&renamed).ok()
    };
    let queued = write_queue::enqueue_checked(
        &storage.state,
        vec![to_payload(&mutation)?],
        promoted,
        maker.into_iter().collect(),
        rename,
    )?;
    let Some(ids) = queued else {
        return Ok(None);
    };
    if let Some(issue) = unwatch {
        // What the item shows next is the user's, not GitHub's workflow's.
        let project = project_id.clone();
        storage
            .state
            .call(move |c| crate::auto_add::unwatch(c, &project, &issue))?;
    }
    // The item as it was queued: GitHub's id when the add was confirmed meanwhile.
    let entries = write_queue::entries(&storage.state)?;
    let item = entries
        .iter()
        .filter(|e| ids.contains(&e.id))
        .find_map(|e| Mutation::parse(&e.payload)?.item_id().map(str::to_string));
    let mut project_items: Vec<String> =
        mutation.item_id().map(str::to_string).into_iter().collect();
    project_items.extend(item);
    let mut changed = Changed {
        project_items,
        ..Changed::default()
    };
    changed.dedup();
    Ok(Some(changed))
}

/// The background entries the user's `changes` depend on, which must take the user's priority so
/// the changes never go before them (decision log, 2026-12-11): the entry that makes what a
/// change needs (the add of its item), an earlier change of the same object (the change's base is
/// that one's target), and, in turn, what those need.
fn depended_on(
    storage: &Storage,
    parsed: &[(write_queue::Entry, Mutation)],
    changes: &[Mutation],
) -> Result<Vec<MutationId>, DbError> {
    let background: BTreeSet<i64> = write_queue::background(&storage.state)?
        .into_iter()
        .map(|id| id.0)
        .collect();
    if background.is_empty() {
        return Ok(Vec::new());
    }
    let mut needed: BTreeSet<&str> = changes.iter().filter_map(Mutation::needs).collect();
    let mut promoted: Vec<MutationId> = Vec::new();
    // Each pass can only add what an entry promoted in the last one needs.
    loop {
        let before = promoted.len();
        for (entry, mutation) in parsed {
            if !background.contains(&entry.id.0) || promoted.contains(&entry.id) {
                continue;
            }
            let makes = mutation.makes().is_some_and(|id| needed.contains(id));
            let same_object = mutation
                .field_key()
                .is_some_and(|(object, _)| needed.contains(object));
            if makes || same_object {
                promoted.push(entry.id);
                needed.extend(mutation.needs());
            }
        }
        if promoted.len() == before {
            return Ok(promoted);
        }
    }
}

/// A new change replaces the last refusal shown for the object.
fn forget_refusals_of(
    storage: &Storage,
    parsed: &[(write_queue::Entry, Mutation)],
    object: &str,
) -> Result<(), DbError> {
    for (entry, mutation) in parsed {
        let of_it = mutation.item_id() == Some(object) || mutation.issue_id() == Some(object);
        if entry.state == write_queue::EntryState::Rejected && of_it {
            write_queue::remove(&storage.state, entry.id)?;
        }
    }
    Ok(())
}

/// The issue as the UI sees it now: the cache's copy with the queue applied. A new issue not
/// confirmed yet is refused: GitHub does not know it.
fn shown_issue(
    storage: &Storage,
    issue_id: &str,
) -> Result<(Issue, Vec<(write_queue::Entry, Mutation)>), ActionError> {
    if issue_id.starts_with(NEW_ISSUE_PREFIX) {
        return Err(ActionError::NotCreatedYet(issue_id.to_string()));
    }
    let entries = write_queue::entries(&storage.state)?;
    let remote = storage
        .cache_reader
        .call(|c| replica::read_issue(c, issue_id))?
        .ok_or_else(|| ActionError::UnknownIssue(issue_id.to_string()))?;
    let mut issue = Issue {
        node_id: remote.node_id,
        repo: remote.repo,
        number: remote.number,
        title: remote.title,
        body: remote.body,
        state: remote.state,
        labels: remote.labels,
        assignees: remote.assignees,
        updated_at: remote.updated_at,
        planning: remote.planning,
        sub_issues: vec![],
        blocked_by: vec![],
        write: None,
    };
    let parsed = overlay::parse(&entries);
    overlay::apply_issues(std::slice::from_mut(&mut issue), &parsed);
    Ok((issue, parsed))
}

/// Queues a change of an issue's title, body or both, one entry per text that differs from what
/// is shown. Nothing differs: nothing is queued.
pub(crate) fn propose_edit(
    storage: &Storage,
    issue_id: &str,
    title: Option<String>,
    body: Option<String>,
) -> Result<Changed, ActionError> {
    if title.as_deref().is_some_and(|t| t.trim().is_empty()) {
        return Err(ActionError::EmptyTitle);
    }
    let (issue, parsed) = shown_issue(storage, issue_id)?;
    let changes: Vec<Mutation> = [
        (TextField::Title, title, &issue.title),
        (TextField::Body, body, &issue.body),
    ]
    .into_iter()
    .filter_map(|(field, target, shown)| {
        let target = target?;
        (&target != shown).then(|| Mutation::SetIssueText {
            issue_id: issue.node_id.clone(),
            field,
            target,
            base: shown.clone(),
        })
    })
    .collect();
    queue_issue_changes(storage, &parsed, &issue.node_id, changes)
}

/// Queues closing or reopening an issue. Already in that state: nothing is queued.
pub(crate) fn propose_state(
    storage: &Storage,
    issue_id: &str,
    state: IssueState,
) -> Result<Changed, ActionError> {
    let (issue, parsed) = shown_issue(storage, issue_id)?;
    let changes = if issue.state == state {
        vec![]
    } else if let Some(write) = planning::state_as_status(storage, &issue, state)? {
        // The repository's statuses are known: closing is Done, reopening is Backlog.
        vec![Mutation::SetIssuePlanning(write)]
    } else {
        vec![Mutation::SetIssueState {
            issue_id: issue.node_id.clone(),
            target: state,
            base: issue.state,
        }]
    };
    queue_issue_changes(storage, &parsed, &issue.node_id, changes)
}

/// Trims, drops empties, deduplicates case-insensitively (preserving first-seen casing), and
/// rejects any value present in both `add` and `remove`.
fn normalize_delta(
    add: Vec<String>,
    remove: Vec<String>,
) -> Result<(Vec<String>, Vec<String>), ActionError> {
    let dedup = |values: Vec<String>| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for value in values {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !out
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(trimmed))
            {
                out.push(trimmed.to_string());
            }
        }
        out
    };
    let add = dedup(add);
    let remove = dedup(remove);
    for value in &add {
        if remove.iter().any(|r| r.eq_ignore_ascii_case(value)) {
            return Err(ActionError::ConflictingChange(value.clone()));
        }
    }
    Ok((add, remove))
}

type ParsedQueue = Vec<(write_queue::Entry, Mutation)>;

/// Loads all `issue_ids` (deduplicated, preserving order) with the write-queue overlay applied.
/// Fails up front if any issue is temporary (`new-...`) or missing from the cache.
fn load_shown_issues(
    storage: &Storage,
    issue_ids: Vec<String>,
) -> Result<(Vec<Issue>, ParsedQueue), ActionError> {
    let mut unique_ids = Vec::with_capacity(issue_ids.len());
    let mut seen = BTreeSet::new();
    for id in issue_ids {
        if id.starts_with(NEW_ISSUE_PREFIX) {
            return Err(ActionError::NotCreatedYet(id));
        }
        if seen.insert(id.clone()) {
            unique_ids.push(id);
        }
    }
    if unique_ids.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let entries = write_queue::entries(&storage.state)?;
    let remotes = storage.cache_reader.call(|c| {
        let mut found = Vec::with_capacity(unique_ids.len());
        for id in &unique_ids {
            found.push((id.clone(), replica::read_issue(c, id)?));
        }
        Ok(found)
    })?;
    let mut issues = Vec::with_capacity(remotes.len());
    for (id, remote) in remotes {
        let remote = remote.ok_or(ActionError::UnknownIssue(id))?;
        issues.push(Issue {
            node_id: remote.node_id,
            repo: remote.repo,
            number: remote.number,
            title: remote.title,
            body: remote.body,
            state: remote.state,
            labels: remote.labels,
            assignees: remote.assignees,
            updated_at: remote.updated_at,
            planning: remote.planning,
            sub_issues: vec![],
            blocked_by: vec![],
            write: None,
        });
    }
    let parsed = overlay::parse(&entries);
    overlay::apply_issues(&mut issues, &parsed);
    Ok((issues, parsed))
}

/// Queues label additions and/or removals across one or many issues in a single transaction,
/// without touching any other labels. No-op issues are skipped.
pub(crate) fn propose_labels(
    storage: &Storage,
    issue_ids: Vec<String>,
    add: Vec<String>,
    remove: Vec<String>,
) -> Result<Changed, ActionError> {
    let (add, remove) = normalize_delta(add, remove)?;
    if issue_ids.is_empty() || (add.is_empty() && remove.is_empty()) {
        return Ok(Changed::default());
    }
    let (issues, parsed) = load_shown_issues(storage, issue_ids)?;
    let repos: BTreeSet<RepoRef> = issues.iter().map(|i| i.repo.clone()).collect();
    let colors: BTreeMap<(RepoRef, String), String> = if add.is_empty() {
        BTreeMap::new()
    } else {
        storage.cache_reader.call(|c| {
            let mut map = BTreeMap::new();
            for repo in &repos {
                for name in &add {
                    let color = replica::label_color_of(c, repo, name)?;
                    map.insert((repo.clone(), name.to_lowercase()), color);
                }
            }
            Ok(map)
        })?
    };

    let (mut adds, mut removes) = (Vec::new(), Vec::new());
    let mut affected = Vec::new();
    for issue in issues {
        let to_add: Vec<Label> = add
            .iter()
            .filter(|name| {
                !issue
                    .labels
                    .iter()
                    .any(|l| l.name.eq_ignore_ascii_case(name))
            })
            .map(|name| Label {
                name: name.clone(),
                color: colors
                    .get(&(issue.repo.clone(), name.to_lowercase()))
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect();
        let to_remove: Vec<String> = remove
            .iter()
            .filter(|name| {
                issue
                    .labels
                    .iter()
                    .any(|l| l.name.eq_ignore_ascii_case(name))
            })
            .cloned()
            .collect();
        if !to_add.is_empty() || !to_remove.is_empty() {
            affected.push(issue.node_id.clone());
        }
        if !to_add.is_empty() {
            adds.push(Mutation::AddIssueLabels {
                issue_id: issue.node_id.clone(),
                repo: issue.repo.clone(),
                labels: to_add,
            });
        }
        if !to_remove.is_empty() {
            removes.push(Mutation::RemoveIssueLabels {
                issue_id: issue.node_id.clone(),
                repo: issue.repo.clone(),
                labels: to_remove,
            });
        }
    }
    queue_multi_issue_changes(storage, &parsed, affected, adds, removes)
}

/// Queues assignee additions and/or removals across one or many issues in a single transaction,
/// without touching any other assignees. No-op issues are skipped.
pub(crate) fn propose_assignees(
    storage: &Storage,
    issue_ids: Vec<String>,
    add: Vec<String>,
    remove: Vec<String>,
) -> Result<Changed, ActionError> {
    let (add, remove) = normalize_delta(add, remove)?;
    if issue_ids.is_empty() || (add.is_empty() && remove.is_empty()) {
        return Ok(Changed::default());
    }
    let (issues, parsed) = load_shown_issues(storage, issue_ids)?;
    let avatars: BTreeMap<String, String> = if add.is_empty() {
        BTreeMap::new()
    } else {
        storage.cache_reader.call(|c| {
            let mut map = BTreeMap::new();
            for login in &add {
                let avatar = replica::assignee_avatar_of(c, login)?;
                map.insert(login.to_lowercase(), avatar);
            }
            Ok(map)
        })?
    };

    let (mut adds, mut removes) = (Vec::new(), Vec::new());
    let mut affected = Vec::new();
    for issue in issues {
        let to_add: Vec<Assignee> = add
            .iter()
            .filter(|login| {
                !issue
                    .assignees
                    .iter()
                    .any(|a| a.login.eq_ignore_ascii_case(login))
            })
            .map(|login| Assignee {
                login: login.clone(),
                avatar_url: avatars
                    .get(&login.to_lowercase())
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect();
        let to_remove: Vec<String> = remove
            .iter()
            .filter(|login| {
                issue
                    .assignees
                    .iter()
                    .any(|a| a.login.eq_ignore_ascii_case(login))
            })
            .cloned()
            .collect();
        if !to_add.is_empty() || !to_remove.is_empty() {
            affected.push(issue.node_id.clone());
        }
        if !to_add.is_empty() {
            adds.push(Mutation::AddIssueAssignees {
                issue_id: issue.node_id.clone(),
                repo: issue.repo.clone(),
                assignees: to_add,
            });
        }
        if !to_remove.is_empty() {
            removes.push(Mutation::RemoveIssueAssignees {
                issue_id: issue.node_id.clone(),
                repo: issue.repo.clone(),
                assignees: to_remove,
            });
        }
    }
    queue_multi_issue_changes(storage, &parsed, affected, adds, removes)
}

/// Queues every add before the removes: a batch takes one change per issue
/// ([`batch::send_issue_batch`]), so an issue's two changes side by side would end each batch.
/// The two never name the same value ([`normalize_delta`]), so their order changes nothing else.
fn queue_multi_issue_changes(
    storage: &Storage,
    parsed: &[(write_queue::Entry, Mutation)],
    affected: Vec<String>,
    mut changes: Vec<Mutation>,
    removes: Vec<Mutation>,
) -> Result<Changed, ActionError> {
    changes.extend(removes);
    if changes.is_empty() {
        return Ok(Changed::default());
    }
    for issue_id in &affected {
        forget_refusals_of(storage, parsed, issue_id)?;
    }
    let payloads = changes.iter().map(to_payload).collect::<Result<_, _>>()?;
    let promoted = depended_on(storage, parsed, &changes)?;
    write_queue::enqueue_all_promoting(&storage.state, payloads, promoted)?;
    Ok(Changed {
        issues: affected,
        ..Changed::default()
    })
}

fn queue_issue_changes(
    storage: &Storage,
    parsed: &[(write_queue::Entry, Mutation)],
    issue_id: &str,
    changes: Vec<Mutation>,
) -> Result<Changed, ActionError> {
    if changes.is_empty() {
        return Ok(Changed::default());
    }
    forget_refusals_of(storage, parsed, issue_id)?;
    let payloads = changes.iter().map(to_payload).collect::<Result<_, _>>()?;
    let promoted = depended_on(storage, parsed, &changes)?;
    write_queue::enqueue_all_promoting(&storage.state, payloads, promoted)?;
    Ok(Changed {
        issues: vec![issue_id.to_string()],
        ..Changed::default()
    })
}

/// The longest temporary id pard takes from the UI.
const MAX_TEMPORARY_ID: usize = 80;

/// Queues the creation of an issue, and when `project` is given (a chosen Project with its
/// fields and mapping, and the options picked) the add to that Project and its status and
/// priority, all in one transaction (ADR-0011 decision 5). The new issue shows at once with its
/// temporary id and number 0.
#[expect(
    clippy::too_many_arguments,
    reason = "one argument per field of the action"
)]
pub(crate) fn propose_create(
    storage: &Storage,
    temporary_id: String,
    repo: RepoRef,
    title: String,
    body: String,
    picks: planning::NewPicks,
    project: Option<(&ProjectInfo, Option<String>, Option<String>)>,
    replaces: Option<String>,
) -> Result<Changed, ActionError> {
    if title.trim().is_empty() {
        return Err(ActionError::EmptyTitle);
    }
    let well_formed = temporary_id.starts_with(NEW_ISSUE_PREFIX)
        && temporary_id.len() > NEW_ISSUE_PREFIX.len()
        && temporary_id.len() <= MAX_TEMPORARY_ID
        && temporary_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let entries = write_queue::entries(&storage.state)?;
    let parsed = overlay::parse(&entries);
    let used = parsed
        .iter()
        .any(|(_, m)| m.ids().contains(&temporary_id.as_str()));
    if !well_formed || used {
        return Err(ActionError::BadTemporaryId(temporary_id));
    }
    let replaced = replaces
        .map(|old| match refused_chain(&parsed, &old) {
            Some(chain) => Ok((old, chain)),
            None => Err(ActionError::NotRefused(old)),
        })
        .transpose()?;
    let mut chain = vec![Mutation::CreateIssue {
        issue_id: temporary_id.clone(),
        repo,
        title,
        body,
        sent_at: None,
        lookups: 0,
        picks: Box::new(picks),
    }];
    let mut changed = Changed {
        issues: vec![temporary_id.clone()],
        ..Changed::default()
    };
    if let Some((project, status, priority)) = project {
        let item_id = new_item_id(&temporary_id);
        chain.push(Mutation::AddToProject {
            project_id: project.id.clone(),
            item_id: item_id.clone(),
            issue_id: temporary_id.clone(),
        });
        for (role, option) in [(FieldRole::Status, status), (FieldRole::Priority, priority)] {
            if option.is_none() {
                continue;
            }
            let (field, target) = mapped_option(project, role, option)?;
            chain.push(Mutation::SetItemOption {
                project_id: project.id.clone(),
                item_id: item_id.clone(),
                field_id: field.id.clone(),
                field_name: field.name.clone(),
                target,
                base: None,
                picked: Picked::NewIssue,
            });
        }
        changed.project_items.push(item_id);
    }
    let payloads = chain.iter().map(to_payload).collect::<Result<_, _>>()?;
    let removed = match replaced {
        Some((old, refused)) => {
            let gone = refused.changed(&old);
            changed.issues.extend(gone.issues);
            changed.project_items.extend(gone.project_items);
            refused.ids
        }
        None => Vec::new(),
    };
    write_queue::enqueue_all_and_remove(&storage.state, payloads, removed)?;
    Ok(changed)
}

/// The entries of a create GitHub refused: the create and the steps that depended on it.
struct RefusedChain {
    ids: Vec<MutationId>,
    /// Whether it was going into a Project: its item shows nothing more once it leaves.
    has_item: bool,
}

impl RefusedChain {
    /// What its leaving changes for the UI: the issue `issue_id`, and its item.
    fn changed(&self, issue_id: &str) -> Changed {
        Changed {
            issues: vec![issue_id.to_string()],
            project_items: if self.has_item {
                vec![new_item_id(issue_id)]
            } else {
                Vec::new()
            },
            ..Changed::default()
        }
    }
}

/// The create of `issue_id` GitHub refused, with its chain; `None` when that create is not
/// refused (still queued or sent), or `issue_id` is not a new issue at all.
fn refused_chain(
    parsed: &[(write_queue::Entry, Mutation)],
    issue_id: &str,
) -> Option<RefusedChain> {
    let refused = parsed.iter().any(|(entry, mutation)| {
        entry.state == write_queue::EntryState::Rejected
            && matches!(mutation, Mutation::CreateIssue { issue_id: id, .. } if id == issue_id)
    });
    if !refused {
        return None;
    }
    let item = new_item_id(issue_id);
    let mut chain = RefusedChain {
        ids: Vec::new(),
        has_item: false,
    };
    for (entry, mutation) in parsed {
        let ids = mutation.ids();
        if ids.contains(&issue_id) || ids.contains(&item.as_str()) {
            chain.ids.push(entry.id);
            chain.has_item |= mutation.item_id() == Some(item.as_str());
        }
    }
    Some(chain)
}

/// Every entry of a refused create's chain: kept across a restart, so the text typed is never
/// lost (decision log 2026-12-11, a refused create). The other refusals are forgotten on open.
pub(crate) fn refused_creates(parsed: &[(write_queue::Entry, Mutation)]) -> Vec<MutationId> {
    parsed
        .iter()
        .filter(|(entry, _)| entry.state == write_queue::EntryState::Rejected)
        .filter_map(|(_, mutation)| match mutation {
            Mutation::CreateIssue { issue_id, .. } => refused_chain(parsed, issue_id),
            _ => None,
        })
        .flat_map(|chain| chain.ids)
        .collect()
}

/// Discards the refused new issue `issue_id` with its chain (Delete on it).
pub(crate) fn discard_create(storage: &Storage, issue_id: &str) -> Result<Changed, ActionError> {
    let entries = write_queue::entries(&storage.state)?;
    let chain = refused_chain(&overlay::parse(&entries), issue_id)
        .ok_or_else(|| ActionError::NotRefused(issue_id.to_string()))?;
    write_queue::enqueue_all_and_remove(&storage.state, Vec::new(), chain.ids.clone())?;
    Ok(chain.changed(issue_id))
}

/// The refused new issue `issue_id` as it was made, for the form; `None` unless GitHub refused
/// its create. `role_of(project_id, field_id)` says which role a Project's field plays now
/// (`None`: none, or the Project is no longer chosen).
pub(crate) fn refused_create(
    storage: &Storage,
    issue_id: &str,
    role_of: impl Fn(&str, &str) -> Option<FieldRole>,
) -> Result<Option<RefusedCreate>, DbError> {
    let entries = write_queue::entries(&storage.state)?;
    let parsed = overlay::parse(&entries);
    if refused_chain(&parsed, issue_id).is_none() {
        return Ok(None);
    }
    let item = new_item_id(issue_id);
    let mut made = None;
    let mut project: Option<NewIssueProject> = None;
    for (entry, mutation) in &parsed {
        match mutation {
            Mutation::CreateIssue {
                issue_id: id,
                repo,
                title,
                body,
                picks,
                ..
            } if id == issue_id => {
                let (planning, labels) = picks.names();
                made = Some(RefusedCreate {
                    repo: repo.clone(),
                    title: title.clone(),
                    body: body.clone(),
                    planning,
                    labels,
                    project: None,
                    reason: entry.error.clone().unwrap_or_default(),
                });
            }
            Mutation::AddToProject {
                project_id,
                item_id,
                ..
            } if *item_id == item => {
                project = Some(NewIssueProject {
                    project_id: project_id.clone(),
                    status: None,
                    priority: None,
                });
            }
            Mutation::SetItemOption {
                project_id,
                item_id,
                field_id,
                target,
                ..
            } if *item_id == item => {
                let Some(project) = project.as_mut() else {
                    continue;
                };
                let option = target.as_ref().map(|t| t.id.clone());
                match role_of(project_id, field_id) {
                    Some(FieldRole::Status) => project.status = option,
                    Some(FieldRole::Priority) => project.priority = option,
                    None => {}
                }
            }
            _ => {}
        }
    }
    Ok(made.map(|made| RefusedCreate { project, ..made }))
}

/// Sends again every entry a crash or a database error left `unknown` whose mutation is
/// idempotent, in its place in the queue. Runs on open, after `write_queue::recover`, and at the
/// start of every send. An `unknown` create stays: it is looked up first. An `unknown` Actions
/// command is never sent again: it leaves the queue with an unknown outcome
/// (`actions::send::settle_lost`), and the commands whose status changed are returned. Any
/// other write that is not idempotent stays `unknown` for `send_each`, which refuses it with an
/// unknown outcome instead of sending it again.
pub(crate) fn resume(storage: &Storage, now: Option<Timestamp>) -> Result<Changed, DbError> {
    let entries = write_queue::entries(&storage.state)?;
    let mut ids = Vec::new();
    let mut changed = Changed::default();
    for entry in entries {
        if entry.state != write_queue::EntryState::Unknown {
            continue;
        }
        match Mutation::parse(&entry.payload) {
            Some(Mutation::Actions(_)) => {
                // Actions commands whose response was lost on crash are never auto-replayed.
                changed.extend(crate::actions::send::settle_lost(storage, entry.id, now)?);
            }
            Some(m) if m.is_idempotent() => ids.push(entry.id),
            _ => {}
        }
    }
    write_queue::resend(&storage.state, ids)?;
    Ok(changed)
}

/// What one [`send_due`] did.
#[derive(Debug, Default)]
pub(crate) struct Sent {
    /// Objects whose visible value or write state changed.
    pub(crate) changed: Changed,
    pub(crate) spent: Usage,
    /// When an entry waiting for its backoff, its lookup or the Budget may go.
    pub(crate) next_wake: Option<Timestamp>,
    /// Sends that will be tried again (the network, a refused token, no answer), and storage
    /// failures.
    pub(crate) failed: Vec<SyncError>,
    /// The rate-limit readings that said something new, taken after each write.
    pub(crate) readings: Vec<RateReading>,
}

/// The first wait after a failed send; each next one doubles, up to [`MAX_BACKOFF_MS`].
pub(crate) const FIRST_BACKOFF_MS: i64 = 2_000;
pub(crate) const MAX_BACKOFF_MS: i64 = 5 * 60_000;

/// How long after sending a create with no answer it is first looked up, and looked up again:
/// GitHub's list showed a new issue about 4 s after its create (api-proof.md › Issue writes).
pub(crate) const FIRST_LOOKUP_MS: i64 = 5_000;
pub(crate) const SECOND_LOOKUP_MS: i64 = 30_000;

/// The lookup takes issues created up to this long before the send: GitHub's `created_at` comes
/// from its clock, the send time from this computer's, and a clock ahead must not hide the issue
/// (and send it twice). The exact title, body, author and repository still have to match.
pub(crate) const LOOKUP_CLOCK_MARGIN_MS: i64 = 60_000;

/// What the UI says while a create is looked up, and when it is sent again.
pub(crate) const LOOKING_UP: &str = "GitHub did not answer; checking whether it created the issue";
pub(crate) const SENDING_AGAIN: &str =
    "GitHub did not show the issue 30 s after it was sent; sending it again";

/// How long to wait after the `attempts`-th failed send in a row.
pub(crate) fn backoff(attempts: u32) -> i64 {
    let doublings = attempts.saturating_sub(1).min(16);
    (FIRST_BACKOFF_MS << doublings).min(MAX_BACKOFF_MS)
}

/// What GitHub's answer means for the entry.
pub(crate) enum Outcome {
    Retry {
        not_before: Timestamp,
        attempts: u32,
    },
    Rejected(String),
}

/// A failed send: tried again later, or refused for good.
pub(crate) fn classify(error: &GithubError, now: Timestamp, attempts: u32) -> Outcome {
    match error {
        GithubError::Network(_) | GithubError::Unauthorized => {
            let attempts = attempts.saturating_add(1);
            Outcome::Retry {
                not_before: Timestamp(now.0 + backoff(attempts)),
                attempts,
            }
        }
        GithubError::RateLimited {
            retry_after_secs,
            reset_at,
        } => Outcome::Retry {
            not_before: retry_after_secs
                .map(|secs| Timestamp(now.0 + secs.max(0) * 1000))
                .or(reset_at.filter(|reset| *reset > now))
                .unwrap_or(Timestamp(now.0 + 60_000)),
            attempts,
        },
        GithubError::Unexpected(message) => Outcome::Rejected(message.clone()),
        other => Outcome::Rejected(other.to_string()),
    }
}

/// Sends every due entry, in order, while the Budget allows (ADR-0004). Stops at the first
/// entry that must wait, so the queue keeps its order.
pub(crate) async fn send_due(
    github: &dyn Github,
    storage: &Storage,
    now: Timestamp,
    budget: &mut Budget,
) -> Sent {
    let mut sent = Sent::default();
    if let Err(error) = send_each(github, storage, now, budget, &mut sent).await {
        // The entry it cut short is finished at the next send (`write_queue::finish_halfway`):
        // soon, not at the readers' next wake.
        let soon = Timestamp(now.0 + FIRST_BACKOFF_MS);
        sent.next_wake = Some(sent.next_wake.map_or(soon, |wake| wake.min(soon)));
        sent.failed.push(SyncError::Db(error));
    }
    sent.changed.dedup();
    sent
}

/// GitHub's answer to one mutation: the object it wrote, to confirm.
pub(super) enum Answer {
    Issue(Metered<crate::model::RemoteIssue>),
    Item(Metered<crate::model::RemoteProjectItem>),
}

impl Answer {
    pub(super) fn usage(&self) -> Usage {
        match self {
            Answer::Issue(m) => m.usage,
            Answer::Item(m) => m.usage,
        }
    }

    pub(super) fn into_response(self) -> Response {
        match self {
            Answer::Issue(m) => Response::Issue(m.value),
            Answer::Item(m) => Response::ProjectItem(m.value),
        }
    }
}

/// Sends one mutation to GitHub.
pub(super) async fn call(github: &dyn Github, mutation: &Mutation) -> Result<Answer, GithubError> {
    match mutation.clone() {
        Mutation::SetItemOption {
            project_id,
            item_id,
            field_id,
            target,
            ..
        } => github
            .set_item_field(ItemFieldChange {
                project_id,
                item_id,
                field_id,
                option_id: target.map(|t| t.id),
            })
            .await
            .map(Answer::Item),
        Mutation::SetIssueText {
            issue_id,
            field,
            target,
            ..
        } => github
            .edit_issue(IssueEdit {
                issue_id,
                title: (field == TextField::Title).then(|| target.clone()),
                body: (field == TextField::Body).then_some(target),
            })
            .await
            .map(Answer::Issue),
        Mutation::SetIssueState {
            issue_id, target, ..
        } => github
            .set_issue_state(issue_id, target)
            .await
            .map(Answer::Issue),
        Mutation::SetIssuePlanning(write) => github
            .set_issue_planning(write.change())
            .await
            .map(Answer::Issue),
        Mutation::AddIssueLabels {
            issue_id,
            repo,
            labels,
        } => github
            .add_issue_labels(IssueLabelChange {
                issue_id,
                repo,
                labels: labels.into_iter().map(|l| l.name).collect(),
            })
            .await
            .map(Answer::Issue),
        Mutation::RemoveIssueLabels {
            issue_id,
            repo,
            labels,
        } => github
            .remove_issue_labels(IssueLabelChange {
                issue_id,
                repo,
                labels,
            })
            .await
            .map(Answer::Issue),
        Mutation::AddIssueAssignees {
            issue_id,
            repo,
            assignees,
        } => github
            .add_issue_assignees(IssueAssigneeChange {
                issue_id,
                repo,
                assignees: assignees.into_iter().map(|a| a.login).collect(),
            })
            .await
            .map(Answer::Issue),
        Mutation::RemoveIssueAssignees {
            issue_id,
            repo,
            assignees,
        } => github
            .remove_issue_assignees(IssueAssigneeChange {
                issue_id,
                repo,
                assignees,
            })
            .await
            .map(Answer::Issue),
        Mutation::CreateIssue {
            repo,
            title,
            body,
            picks,
            ..
        } => github
            .create_issue(NewIssue {
                repo,
                title,
                body,
                picks: picks.to_github(),
            })
            .await
            .map(Answer::Issue),
        Mutation::AddToProject {
            project_id,
            issue_id,
            ..
        } => github
            .add_to_project(ProjectAdd {
                project_id,
                content_id: issue_id,
            })
            .await
            .map(Answer::Item),
        // `send_each` hands these to `send::comments` and `send::projects`.
        Mutation::PostComment(_) | Mutation::EditComment(_) | Mutation::DeleteComment(_) => Err(
            GithubError::Unexpected("a comment write is sent by send::comments".into()),
        ),
        Mutation::CreateProject(_)
        | Mutation::SetFieldOptions(_)
        | Mutation::CreateField(_)
        | Mutation::LinkRepository(_)
        | Mutation::SetProjectReadme(_) => Err(GithubError::Unexpected(
            "a Project write is sent by send::projects".into(),
        )),
        Mutation::MarkThreadRead { .. } | Mutation::MarkThreadDone { .. } => Err(
            GithubError::Unexpected("a notification write is sent by send::notifications".into()),
        ),
        Mutation::CreateReleaseDraft(_)
        | Mutation::EditReleaseDraft(_)
        | Mutation::PublishRelease(_) => Err(GithubError::Unexpected(
            "a release write is sent by send::releases".into(),
        )),
        Mutation::Actions(_) => Err(GithubError::Unexpected(
            "an Actions command is sent by actions::send".into(),
        )),
        Mutation::PostPrComment(_)
        | Mutation::SubmitPrReview(_)
        | Mutation::SetPrDraft(_)
        | Mutation::RetryFailedCheck(_)
        | Mutation::MergePr(_)
        | Mutation::DeletePrBranch(_)
        | Mutation::RequestPrReviewer(_) => Err(GithubError::Unexpected(
            "a PR write is sent by send::prs".into(),
        )),
    }
}

async fn send_each(
    github: &dyn Github,
    storage: &Storage,
    now: Timestamp,
    budget: &mut Budget,
    sent: &mut Sent,
) -> Result<(), DbError> {
    // What a database error left halfway in this run goes first, in its place in the queue.
    let (finished, _) = write_queue::finish_halfway(storage)?;
    for response in finished {
        sent.changed.extend(response.changed());
    }
    sent.changed.extend(resume(storage, Some(now))?);
    loop {
        if let Some(until) = budget.write_held_until(now) {
            sent.next_wake = Some(until);
            return Ok(());
        }
        let background_held = budget.background_write_held_until(now);
        let (id, payload, attempts, unknown) =
            match write_queue::take_next_holding(&storage.state, now, background_held)? {
                Next::Empty => return Ok(()),
                Next::Wait(until) => {
                    sent.next_wake = Some(until);
                    return Ok(());
                }
                Next::Unknown {
                    id,
                    payload,
                    attempts,
                } => (id, payload, attempts, true),
                Next::Due {
                    id,
                    payload,
                    attempts,
                } => (id, payload, attempts, false),
            };
        let Some(mutation) = Mutation::parse(&payload) else {
            write_queue::reject(&storage.state, id, "pard cannot read this change".into())?;
            continue;
        };
        if unknown {
            let flow = match mutation {
                Mutation::PostComment(post) => {
                    let entry = Sending { id, attempts, now };
                    comments::look_up(github, storage, budget, sent, entry, post).await?
                }
                Mutation::PostPrComment(post) => {
                    let entry = Sending { id, attempts, now };
                    prs::look_up(github, storage, budget, sent, entry, post).await?
                }
                project @ (Mutation::CreateProject(_) | Mutation::CreateField(_)) => {
                    let entry = Sending { id, attempts, now };
                    projects::look_up(github, storage, budget, sent, entry, project).await?
                }
                rel @ (Mutation::CreateReleaseDraft(_) | Mutation::PublishRelease(_)) => {
                    let entry = Sending { id, attempts, now };
                    releases::look_up(github, storage, budget, sent, entry, rel).await?
                }
                Mutation::CreateIssue { .. } => {
                    if look_up(github, storage, now, budget, sent, id, &payload, attempts).await? {
                        Flow::Next
                    } else {
                        Flow::Stop
                    }
                }
                // An Actions command is never sent again: a dispatch or a re-run that reached
                // GitHub would start a second run. Its outcome is shown as unknown.
                Mutation::Actions(_) => {
                    let changed = crate::actions::send::settle_lost(storage, id, Some(now))?;
                    sent.changed.extend(changed);
                    Flow::Next
                }
                // A review, a check retry or a merge that may have reached GitHub is not sent
                // again either: the entry is refused with an unknown outcome, so the user checks
                // the pull request and decides. Refusing it (not parking it) keeps the queue
                // moving.
                Mutation::SubmitPrReview(ref m) => lost_pr_write(storage, sent, id, &m.pr_id)?,
                Mutation::RetryFailedCheck(ref m) => lost_pr_write(storage, sent, id, &m.pr_id)?,
                Mutation::MergePr(ref m) => lost_pr_write(storage, sent, id, &m.pr_id)?,
                // Only a create or a post stays `unknown` (`resume`); anything else is safe to
                // send again.
                _ => {
                    write_queue::resend(&storage.state, vec![id])?;
                    Flow::Next
                }
            };
            if flow == Flow::Stop {
                return Ok(());
            }
            continue;
        }
        let entry = Sending { id, attempts, now };
        let flow = match mutation {
            Mutation::PostComment(post) => {
                comments::post(github, storage, budget, sent, entry, post).await?
            }
            Mutation::EditComment(edit) => {
                comments::edit(github, storage, budget, sent, entry, edit).await?
            }
            Mutation::DeleteComment(delete) => {
                comments::delete(github, storage, budget, sent, entry, delete).await?
            }
            project @ (Mutation::CreateProject(_)
            | Mutation::SetFieldOptions(_)
            | Mutation::CreateField(_)
            | Mutation::LinkRepository(_)
            | Mutation::SetProjectReadme(_)) => {
                projects::send(github, storage, budget, sent, entry, project).await?
            }
            Mutation::MarkThreadRead {
                key,
                thread_id,
                observed_revision,
            } => {
                let mark = notifications::MarkRead {
                    key,
                    thread_id,
                    observed_revision,
                };
                notifications::send_mark_read(github, storage, budget, sent, entry, mark).await?
            }
            Mutation::MarkThreadDone {
                key,
                thread_id,
                observed_revision,
            } => {
                let done = notifications::MarkRead {
                    key,
                    thread_id,
                    observed_revision,
                };
                notifications::send_mark_done(github, storage, budget, sent, entry, done).await?
            }
            rel @ (Mutation::CreateReleaseDraft(_)
            | Mutation::EditReleaseDraft(_)
            | Mutation::PublishRelease(_)) => {
                releases::send(github, storage, budget, sent, entry, rel).await?
            }
            Mutation::Actions(actions_mut) => {
                match crate::actions::send::send_actions_mutation(
                    github,
                    storage,
                    entry.id,
                    &actions_mut,
                    entry.now,
                )
                .await?
                {
                    crate::actions::send::ActionsSendOutcome::Accepted { usage, changed } => {
                        after_write(github, budget, entry.now, sent);
                        spend(budget, entry.now, sent, usage);
                        sent.changed.extend(changed);
                        Flow::Next
                    }
                    crate::actions::send::ActionsSendOutcome::Rejected { usage, changed } => {
                        if usage != Usage::NONE {
                            after_write(github, budget, entry.now, sent);
                            spend(budget, entry.now, sent, usage);
                        }
                        sent.changed.extend(changed);
                        Flow::Next
                    }
                    crate::actions::send::ActionsSendOutcome::Unknown { changed } => {
                        sent.changed.extend(changed);
                        Flow::Next
                    }
                    crate::actions::send::ActionsSendOutcome::Retry { err } => {
                        after_write(github, budget, entry.now, sent);
                        match classify_idempotent(&err, entry.now, entry.attempts) {
                            Outcome::Rejected(reason) => {
                                crate::actions::storage::settle_command(
                                    &storage.state,
                                    entry.id,
                                    crate::actions::storage::QueueSettle::Reject,
                                    crate::actions::model::ActionsCommandState::Rejected { reason },
                                    Some(entry.now),
                                )?;
                                sent.changed.actions_commands.push(entry.id.0.to_string());
                                Flow::Next
                            }
                            Outcome::Retry {
                                not_before,
                                attempts,
                            } => retry(storage, sent, entry, err, not_before, attempts)?,
                        }
                    }
                }
            }
            pr @ (Mutation::PostPrComment(_)
            | Mutation::SubmitPrReview(_)
            | Mutation::SetPrDraft(_)
            | Mutation::RetryFailedCheck(_)
            | Mutation::MergePr(_)
            | Mutation::DeletePrBranch(_)
            | Mutation::RequestPrReviewer(_)) => {
                prs::send(github, storage, budget, sent, entry, pr).await?
            }
            other if batch::is_batchable(&other) => {
                batch::send_batch(github, storage, budget, sent, entry, other).await?
            }
            other if batch::is_issue_batchable(&other) => {
                batch::send_issue_batch(github, storage, budget, sent, entry, other).await?
            }
            other => send_one(github, storage, budget, sent, entry, other).await?,
        };
        if flow == Flow::Stop {
            return Ok(());
        }
    }
}

/// The reason a non-idempotent PR write found `unknown` is refused with.
pub(crate) const LOST_PR_WRITE_REASON: &str = "The app stopped while sending this change; it may have reached GitHub. Check the pull request before trying again.";

/// A PR write that must not be sent twice was found `unknown`: it is refused with an unknown
/// outcome instead of being sent again, and its pull request is told to show it.
fn lost_pr_write(
    storage: &Storage,
    sent: &mut Sent,
    id: MutationId,
    pr_id: &str,
) -> Result<Flow, DbError> {
    write_queue::reject(&storage.state, id, LOST_PR_WRITE_REASON.into())?;
    sent.changed.pull_requests.push(pr_id.to_string());
    Ok(Flow::Next)
}

/// The entry being sent: its id, how many sends failed before, and the time of this `advance`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sending {
    pub(crate) id: MutationId,
    pub(crate) attempts: u32,
    pub(crate) now: Timestamp,
}

/// Whether the Sender goes on with the next entry or stops for now (the entry waits, and the
/// ones after it too).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Next,
    Stop,
}

/// After every write call: counts it for the secondary limits and reads the headers its answer
/// brought, so a limit emptied by this write holds the next one (`write_held_until`) instead of
/// sending it into a rate limit.
pub(crate) fn after_write(
    github: &dyn Github,
    budget: &mut Budget,
    now: Timestamp,
    sent: &mut Sent,
) {
    budget.record_write(now);
    spend(budget, now, sent, github.take_unreported_usage());
    for reading in github.rate_limits() {
        if budget.observe(reading) {
            sent.readings.push(reading);
        }
    }
}

/// Counts what a call that answered spent.
pub(crate) fn spend(budget: &mut Budget, now: Timestamp, sent: &mut Sent, usage: Usage) {
    budget.record(now, usage);
    sent.spent = sent.spent.plus(usage);
}

/// A failed send that may work later: the entry waits and is sent again; the queue stops.
pub(crate) fn retry(
    storage: &Storage,
    sent: &mut Sent,
    entry: Sending,
    error: GithubError,
    not_before: Timestamp,
    attempts: u32,
) -> Result<Flow, DbError> {
    write_queue::retry_later(
        &storage.state,
        entry.id,
        attempts,
        error.to_string(),
        not_before,
    )?;
    sent.next_wake = Some(not_before);
    sent.failed.push(SyncError::Github(error));
    Ok(Flow::Stop)
}

/// What GitHub's error means for an entry that is safe to send again: a lost answer is treated
/// like the network.
pub(crate) fn classify_idempotent(error: &GithubError, now: Timestamp, attempts: u32) -> Outcome {
    match error {
        GithubError::NoAnswer(message) => {
            classify(&GithubError::Network(message.clone()), now, attempts)
        }
        other => classify(other, now, attempts),
    }
}

/// Sends an issue or Project item change: settled from the cache when it can be, else sent,
/// then confirmed, refused, tried again later or, for a create with no answer, looked up.
async fn send_one(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mut mutation: Mutation,
) -> Result<Flow, DbError> {
    let Sending { id, attempts, now } = entry;
    sent.changed.extend(mutation.changed());
    if mutation
        .needs()
        .is_some_and(|id| id.starts_with(NEW_ISSUE_PREFIX))
        || mutation.project_id().is_some_and(projects::is_temporary)
    {
        // Its issue was never created: nothing on GitHub to change.
        reject(storage, id, &mutation, "its issue was not created".into())?;
        return Ok(Flow::Next);
    }
    if settled_without_sending(storage, id, &mutation, sent)? {
        return Ok(Flow::Next);
    }
    if let Mutation::CreateIssue {
        sent_at, lookups, ..
    } = &mut mutation
    {
        // Written before sending: after a crash, the lookup knows since when to look.
        *sent_at = Some(now.0);
        *lookups = 0;
        write_queue::rewrite(&storage.state, id, to_payload(&mutation)?)?;
    }
    let answer = call(github, &mutation).await;
    after_write(github, budget, now, sent);
    let error = match answer {
        Ok(answer) => {
            spend(budget, now, sent, answer.usage());
            confirm_answer(storage, id, &mutation, answer.into_response(), sent)?;
            return Ok(Flow::Next);
        }
        Err(error) => error,
    };
    if matches!(error, GithubError::NoAnswer(_)) && !mutation.is_idempotent() {
        // GitHub may have created it: looked up before it is sent again.
        let look_at = Timestamp(now.0 + FIRST_LOOKUP_MS);
        write_queue::look_up_later(
            &storage.state,
            id,
            to_payload(&mutation)?,
            attempts,
            LOOKING_UP.into(),
            look_at,
        )?;
        sent.next_wake = Some(look_at);
        sent.failed.push(SyncError::Github(error));
        return Ok(Flow::Stop);
    }
    match classify_idempotent(&error, now, attempts) {
        Outcome::Rejected(reason) => {
            reject(storage, id, &mutation, reason)?;
            Ok(Flow::Next)
        }
        Outcome::Retry {
            not_before,
            attempts,
        } => retry(storage, sent, entry, error, not_before, attempts),
    }
}

/// Looks up an `unknown` create (decision log, 2026-12-11): about 5 s after its send, then at
/// about 30 s. Found: confirmed with what GitHub shows. Not found twice: sent again. True when
/// the Sender may go on to the next entry.
#[expect(
    clippy::too_many_arguments,
    reason = "one step of send_each, which owns these"
)]
async fn look_up(
    github: &dyn Github,
    storage: &Storage,
    now: Timestamp,
    budget: &mut Budget,
    sent: &mut Sent,
    id: MutationId,
    payload: &str,
    attempts: u32,
) -> Result<bool, DbError> {
    let Some(mutation) = Mutation::parse(payload) else {
        write_queue::reject(&storage.state, id, "pard cannot read this change".into())?;
        return Ok(true);
    };
    let Mutation::CreateIssue {
        issue_id,
        repo,
        title,
        body,
        sent_at,
        lookups,
        ..
    } = &mutation
    else {
        // Only a create stays `unknown` (`resume` sends the rest again).
        write_queue::resend(&storage.state, vec![id])?;
        return Ok(true);
    };
    sent.changed.issues.push(issue_id.clone());
    let Some(sent_at) = *sent_at else {
        // It never left: `sent_at` is written before every send.
        write_queue::send_again(
            &storage.state,
            id,
            payload.to_string(),
            SENDING_AGAIN.into(),
        )?;
        return Ok(true);
    };
    let due = Timestamp(
        sent_at
            + if *lookups == 0 {
                FIRST_LOOKUP_MS
            } else {
                SECOND_LOOKUP_MS
            },
    );
    if now < due {
        write_queue::look_up_later(
            &storage.state,
            id,
            payload.to_string(),
            attempts,
            LOOKING_UP.into(),
            due,
        )?;
        sent.next_wake = Some(due);
        return Ok(false);
    }
    let found = github
        .find_created_issue(CreatedIssueQuery {
            repo: repo.clone(),
            created_since: Timestamp(sent_at - LOOKUP_CLOCK_MARGIN_MS).to_iso(),
            title: title.clone(),
            body: body.clone(),
        })
        .await;
    for reading in github.rate_limits() {
        if budget.observe(reading) {
            sent.readings.push(reading);
        }
    }
    match found {
        Ok(found) => {
            budget.record(now, found.usage);
            sent.spent = sent.spent.plus(found.usage);
            match found.value {
                Some(issue) => {
                    confirm(storage, id, &mutation, Response::Issue(issue), sent)?;
                    Ok(true)
                }
                None if *lookups == 0 => {
                    let mut again = mutation.clone();
                    if let Mutation::CreateIssue { lookups, .. } = &mut again {
                        *lookups = 1;
                    }
                    let at = Timestamp(sent_at + SECOND_LOOKUP_MS);
                    write_queue::look_up_later(
                        &storage.state,
                        id,
                        to_payload(&again)?,
                        attempts,
                        LOOKING_UP.into(),
                        at,
                    )?;
                    sent.next_wake = Some(at);
                    Ok(false)
                }
                None => {
                    let mut again = mutation.clone();
                    if let Mutation::CreateIssue {
                        sent_at, lookups, ..
                    } = &mut again
                    {
                        *sent_at = None;
                        *lookups = 0;
                    }
                    write_queue::send_again(
                        &storage.state,
                        id,
                        to_payload(&again)?,
                        SENDING_AGAIN.into(),
                    )?;
                    Ok(true)
                }
            }
        }
        Err(error) => {
            // The lookup itself failed: look again later, still before anything after it.
            let attempts = attempts.saturating_add(1);
            let at = Timestamp(now.0 + backoff(attempts));
            write_queue::look_up_later(
                &storage.state,
                id,
                payload.to_string(),
                attempts,
                LOOKING_UP.into(),
                at,
            )?;
            sent.next_wake = Some(at);
            sent.failed.push(SyncError::Github(error));
            Ok(false)
        }
    }
}

/// GitHub confirmed `mutation` (entry `id`) with `response`: the three confirmation steps. A
/// created issue or added item hands GitHub's id to every later entry that named its temporary
/// one, in step 1.
pub(super) fn confirm(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
    response: Response,
    sent: &mut Sent,
) -> Result<(), DbError> {
    let renames: Vec<(String, String)> = match (mutation, &response) {
        (Mutation::CreateIssue { issue_id, .. }, Response::Issue(issue)) => {
            sent.changed.created.push(Created {
                temporary_id: issue_id.clone(),
                node_id: issue.node_id.clone(),
            });
            vec![(issue_id.clone(), issue.node_id.clone())]
        }
        (Mutation::AddToProject { item_id, .. }, Response::ProjectItem(item)) => {
            vec![(item_id.clone(), item.node_id.clone())]
        }
        _ => vec![],
    };
    // Only the later entries whose payload holds a renamed id are read and parsed: confirming
    // hundreds of auto-adds must not read the whole queue for each one.
    let from: Vec<&str> = renames.iter().map(|(from, _)| from.as_str()).collect();
    let mut rewrites = Vec::new();
    for entry in entries_naming(storage, id, &from)? {
        let Some(mut later) = Mutation::parse(&entry.payload) else {
            continue;
        };
        let mut touched = false;
        for (from, to) in &renames {
            if let Some(renamed) = later.renamed(from, to) {
                // The old id's object moves: the UI fetches it again, and finds it gone.
                sent.changed.extend(later.changed());
                later = renamed;
                touched = true;
            }
        }
        if touched {
            rewrites.push((entry.id, to_payload(&later)?));
        }
    }
    match &response {
        Response::Issue(issue) => sent.changed.issues.push(issue.node_id.clone()),
        Response::ProjectItem(item) => {
            sent.changed.project_items.push(item.node_id.clone());
            // A new item may bring its issue into the chosen sources.
            sent.changed.issues.extend(item.content_id.clone());
        }
        other => sent.changed.extend(other.changed()),
    }
    write_queue::confirm_and_rewrite(storage, id, response, rewrites)?;
    forget_older_refusals(storage, id, mutation)
}

/// [`confirm`] for an answer GitHub gave to this very send (not an item found in the cache): an
/// add whose status pard leaves to GitHub's "Item added to project" is watched, so its first
/// read teaches pard the status that workflow puts (`auto_add::watch`).
pub(super) fn confirm_answer(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
    response: Response,
    sent: &mut Sent,
) -> Result<(), DbError> {
    if let Some(reason) = not_assigned(mutation, &response) {
        // The answer is still what GitHub holds: cached, so nothing is read again, while the
        // change leaves the overlay with the reason.
        write_queue::apply_response(&storage.cache, response)?;
        return reject(storage, id, mutation, reason);
    }
    let watch = crate::auto_add::left_to_github(storage, id, mutation)?;
    confirm(storage, id, mutation, response, sent)?;
    if let Some((project_id, issue_id)) = watch {
        storage
            .state
            .call(move |c| crate::auto_add::watch(c, &project_id, &issue_id))?;
    }
    Ok(())
}

/// GitHub leaves whom it cannot assign out of an add and answers no error: the reason to show
/// when the answer to one lacks someone it named.
fn not_assigned(mutation: &Mutation, response: &Response) -> Option<String> {
    let (Mutation::AddIssueAssignees { assignees, .. }, Response::Issue(issue)) =
        (mutation, response)
    else {
        return None;
    };
    let missing: Vec<&str> = assignees
        .iter()
        .filter(|wanted| {
            !issue
                .assignees
                .iter()
                .any(|a| a.login.eq_ignore_ascii_case(&wanted.login))
        })
        .map(|wanted| wanted.login.as_str())
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "GitHub did not assign {}: no access to the repository, or the issue has no room \
             for more assignees",
            missing.join(", ")
        )
    })
}

/// The entries after `id` whose payload holds one of `ids`, in queue order: only those are read
/// and parsed, so settling one entry never reads the whole queue (hundreds of auto-adds).
fn entries_naming(
    storage: &Storage,
    id: MutationId,
    ids: &[&str],
) -> Result<Vec<write_queue::Entry>, DbError> {
    let mut found = BTreeMap::new();
    for named in ids {
        let text = serde_json::to_string(named)
            .map_err(|e| DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))?;
        // The id as it shows inside the JSON, without its quotes.
        let text = text.trim_matches('"').to_string();
        for entry in write_queue::entries_holding(&storage.state, id, text)? {
            found.insert(entry.id.0, entry);
        }
    }
    Ok(found.into_values().collect())
}

/// Compares GitHub's value, as last read, with the entry (architecture.md › Conflicts). True
/// when the entry is settled without a call: removed because GitHub already holds the target,
/// or rejected because GitHub changed the field since the base value. False: send it.
pub(super) fn settled_without_sending(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
    sent: &mut Sent,
) -> Result<bool, DbError> {
    let remote: Option<String> = match mutation {
        Mutation::SetItemOption {
            item_id,
            field_name,
            ..
        } => {
            let Some(item) = storage
                .cache_reader
                .call(|c| replica::read_item(c, item_id))?
            else {
                // Not read yet: GitHub decides.
                return Ok(false);
            };
            item.fields.get(field_name).cloned()
        }
        Mutation::SetIssueText {
            issue_id, field, ..
        } => {
            let Some(issue) = storage
                .cache_reader
                .call(|c| replica::read_issue(c, issue_id))?
            else {
                return Ok(false);
            };
            Some(match field {
                TextField::Title => issue.title,
                TextField::Body => issue.body,
            })
        }
        Mutation::SetIssueState { issue_id, .. } => {
            let Some(issue) = storage
                .cache_reader
                .call(|c| replica::read_issue(c, issue_id))?
            else {
                return Ok(false);
            };
            Some(issue.state.as_str().to_string())
        }
        Mutation::SetIssuePlanning(write) => {
            let Some(issue) = storage
                .cache_reader
                .call(|c| replica::read_issue(c, &write.issue_id))?
            else {
                return Ok(false);
            };
            write.remote_text(&issue)
        }
        Mutation::AddIssueLabels {
            issue_id, labels, ..
        } => {
            let Some(issue) = storage
                .cache_reader
                .call(|c| replica::read_issue(c, issue_id))?
            else {
                return Ok(false);
            };
            if labels.iter().all(|wanted| {
                issue
                    .labels
                    .iter()
                    .any(|l| l.name.eq_ignore_ascii_case(&wanted.name))
            }) {
                write_queue::remove(&storage.state, id)?;
                return Ok(true);
            }
            return Ok(false);
        }
        Mutation::RemoveIssueLabels {
            issue_id, labels, ..
        } => {
            let Some(issue) = storage
                .cache_reader
                .call(|c| replica::read_issue(c, issue_id))?
            else {
                return Ok(false);
            };
            if !labels.iter().any(|gone| {
                issue
                    .labels
                    .iter()
                    .any(|l| l.name.eq_ignore_ascii_case(gone))
            }) {
                write_queue::remove(&storage.state, id)?;
                return Ok(true);
            }
            return Ok(false);
        }
        Mutation::AddIssueAssignees {
            issue_id,
            assignees,
            ..
        } => {
            let Some(issue) = storage
                .cache_reader
                .call(|c| replica::read_issue(c, issue_id))?
            else {
                return Ok(false);
            };
            if assignees.iter().all(|wanted| {
                issue
                    .assignees
                    .iter()
                    .any(|a| a.login.eq_ignore_ascii_case(&wanted.login))
            }) {
                write_queue::remove(&storage.state, id)?;
                return Ok(true);
            }
            return Ok(false);
        }
        Mutation::RemoveIssueAssignees {
            issue_id,
            assignees,
            ..
        } => {
            let Some(issue) = storage
                .cache_reader
                .call(|c| replica::read_issue(c, issue_id))?
            else {
                return Ok(false);
            };
            if !assignees.iter().any(|gone| {
                issue
                    .assignees
                    .iter()
                    .any(|a| a.login.eq_ignore_ascii_case(gone))
            }) {
                write_queue::remove(&storage.state, id)?;
                return Ok(true);
            }
            return Ok(false);
        }
        Mutation::AddToProject {
            project_id,
            item_id,
            issue_id,
        } => {
            if crate::auto_add::is_auto_item(item_id) {
                let open = storage
                    .cache_reader
                    .call(|c| replica::read_issue(c, issue_id))?
                    .is_some_and(|issue| issue.state == IssueState::Open);
                if !open {
                    // Closed (or gone) since auto-add queued it: nothing to add.
                    drop_with_dependents(storage, id, item_id)?;
                    return Ok(true);
                }
            }
            // Already in the Project (GitHub's own auto-add, say): confirmed with the cached
            // item, so the steps after it get its id.
            let Some(remote) = cached_item(storage, project_id, issue_id)? else {
                return Ok(false);
            };
            confirm(storage, id, mutation, Response::ProjectItem(remote), sent)?;
            return Ok(true);
        }
        Mutation::CreateIssue { .. }
        | Mutation::PostComment(_)
        | Mutation::EditComment(_)
        | Mutation::DeleteComment(_)
        | Mutation::CreateProject(_)
        | Mutation::SetFieldOptions(_)
        | Mutation::CreateField(_)
        | Mutation::LinkRepository(_)
        | Mutation::SetProjectReadme(_)
        | Mutation::MarkThreadRead { .. }
        | Mutation::MarkThreadDone { .. }
        | Mutation::CreateReleaseDraft(_)
        | Mutation::EditReleaseDraft(_)
        | Mutation::PublishRelease(_)
        | Mutation::Actions(_)
        | Mutation::PostPrComment(_)
        | Mutation::SubmitPrReview(_)
        | Mutation::SetPrDraft(_)
        | Mutation::RetryFailedCheck(_)
        | Mutation::MergePr(_)
        | Mutation::DeletePrBranch(_)
        | Mutation::RequestPrReviewer(_) => return Ok(false),
    };
    if remote == mutation.target_text() {
        write_queue::remove(&storage.state, id)?;
        return Ok(true);
    }
    if let (
        Mutation::SetItemOption {
            picked: Picked::AutoAdd,
            ..
        },
        Some(held),
    ) = (mutation, &remote)
    {
        // pard never rewrites a status already set (owner, 2026-12-11); a change made on top
        // of auto-add's status is made on top of GitHub's value instead.
        give_way(storage, id, mutation, held.clone())?;
        return Ok(true);
    }
    let new_issue = matches!(
        mutation,
        Mutation::SetItemOption {
            picked: Picked::NewIssue,
            ..
        } | Mutation::SetIssuePlanning(planning::Write {
            on_new_issue: true,
            ..
        })
    );
    if remote != mutation.base_text() && !new_issue {
        let name = match mutation {
            Mutation::SetItemOption { field_name, .. } => field_name.clone(),
            Mutation::SetIssueText { field, .. } => field.name().to_string(),
            Mutation::SetIssuePlanning(write) => write.part_name().to_string(),
            _ => "State".to_string(),
        };
        let reason = match (mutation, remote) {
            (Mutation::SetIssueText { .. }, _) => format!("{name} was changed on GitHub first"),
            (_, Some(value)) => format!("{name} was changed on GitHub to {value} first"),
            (_, None) => format!("{name} was cleared on GitHub first"),
        };
        reject(storage, id, mutation, reason)?;
        return Ok(true);
    }
    Ok(false)
}

/// The item the cache holds for issue `issue_id` in Project `project_id`, as GitHub gave it.
fn cached_item(
    storage: &Storage,
    project_id: &str,
    issue_id: &str,
) -> Result<Option<crate::model::RemoteProjectItem>, DbError> {
    let item = storage.cache_reader.call(|c| {
        let Some(item_id) = replica::item_of_issue(c, project_id, issue_id)? else {
            return Ok(None);
        };
        replica::read_item(c, &item_id)
    })?;
    Ok(item.map(|item| crate::model::RemoteProjectItem {
        node_id: item.node_id,
        project_id: item.project_id,
        content_id: item.content_id,
        fields: item.fields,
        updated_at: item.updated_at,
    }))
}

/// Settles, with no call, every queued add whose issue a Project items read just found in the
/// Project (GitHub's own auto-add, an agent): confirmed with that item, so the entries after it
/// name it and the issue shows once, with the changes queued on it, as a lost post is settled by
/// the comments read (`comments::settle_read`). Returns what the UI must fetch again: the add's
/// temporary item and GitHub's.
pub(crate) fn settle_read_adds(storage: &Storage) -> Result<Changed, DbError> {
    let mut sent = Sent::default();
    for entry in write_queue::entries(&storage.state)? {
        if entry.state != write_queue::EntryState::Pending {
            continue;
        }
        let Some(add @ Mutation::AddToProject { .. }) = Mutation::parse(&entry.payload) else {
            continue;
        };
        let Mutation::AddToProject {
            project_id,
            issue_id,
            ..
        } = &add
        else {
            continue;
        };
        if issue_id.starts_with(NEW_ISSUE_PREFIX) || projects::is_temporary(project_id) {
            continue;
        }
        let Some(remote) = cached_item(storage, project_id, issue_id)? else {
            continue;
        };
        sent.changed.extend(add.changed());
        confirm(
            storage,
            entry.id,
            &add,
            Response::ProjectItem(remote),
            &mut sent,
        )?;
    }
    sent.changed.dedup();
    Ok(sent.changed)
}

/// Takes the entry `id` out of the queue with every later entry that names `item_id`, the item it
/// would have made, without a call or a refusal.
fn drop_with_dependents(storage: &Storage, id: MutationId, item_id: &str) -> Result<(), DbError> {
    let mut gone = vec![id];
    for entry in entries_naming(storage, id, &[item_id])? {
        if Mutation::parse(&entry.payload).is_some_and(|later| later.ids().contains(&item_id)) {
            gone.push(entry.id);
        }
    }
    write_queue::enqueue_all_and_remove(&storage.state, Vec::new(), gone)?;
    Ok(())
}

/// Takes pard's default ([`Picked::AutoAdd`]) out of the queue because GitHub holds `held`: the later
/// changes to the same field made on top of it take `held` as their base.
fn give_way(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
    held: String,
) -> Result<(), DbError> {
    let key = mutation.field_key();
    let on_top = mutation.target_text();
    let object: Vec<&str> = key.map(|(object, _)| object).into_iter().collect();
    for entry in entries_naming(storage, id, &object)? {
        if entry.state == write_queue::EntryState::Rejected {
            continue;
        }
        let Some(later) = Mutation::parse(&entry.payload) else {
            continue;
        };
        if later.field_key() == key && later.base_text() == on_top {
            let rebased = later.with_base(Some(held.clone()));
            write_queue::rewrite(&storage.state, entry.id, to_payload(&rebased)?)?;
        }
    }
    write_queue::remove(&storage.state, id)
}

/// A change to a field went through: a refusal of an earlier change to the same field no longer
/// explains what the object shows, so it leaves the queue.
fn forget_older_refusals(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
) -> Result<(), DbError> {
    let Some(key) = mutation.field_key() else {
        return Ok(());
    };
    for entry in write_queue::rejected_before(&storage.state, id)? {
        if Mutation::parse(&entry.payload).is_some_and(|m| m.field_key() == Some(key)) {
            write_queue::remove(&storage.state, entry.id)?;
        }
    }
    Ok(())
}

/// Rejects the entry `id` (its `mutation`) with `reason`. The later changes to the same field
/// that were made on top of it (their base is its target) take its base instead, so they are
/// compared with what GitHub held before it, not with a value GitHub never had
/// (architecture.md › Conflicts). A refused create or add refuses the later entries that name
/// what it would have made: there is nothing on GitHub for them to change.
pub(super) fn reject(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
    reason: String,
) -> Result<(), DbError> {
    let key = mutation.field_key();
    let on_top = mutation.target_text();
    let made: BTreeSet<String> = match mutation {
        Mutation::CreateIssue { issue_id, .. } => [issue_id.clone()].into(),
        Mutation::AddToProject { item_id, .. } => [item_id.clone()].into(),
        _ => BTreeSet::new(),
    };
    let not_sent = match mutation {
        Mutation::AddToProject { .. } => "not sent: the issue was not added to the Project",
        _ => "not sent: its issue was not created",
    };
    // Only the entries that name what is refused are read: what it would have made, the object
    // of its field, and, in turn, the items of the entries refused with it.
    let mut asked: BTreeSet<String> = made.clone();
    asked.extend(key.map(|(object, _)| object.to_string()));
    let mut later = BTreeMap::new();
    let mut read: BTreeSet<String> = BTreeSet::new();
    loop {
        let new: Vec<&str> = asked
            .iter()
            .filter(|i| !read.contains(*i))
            .map(String::as_str)
            .collect();
        if new.is_empty() {
            break;
        }
        for entry in entries_naming(storage, id, &new)? {
            later.insert(entry.id.0, entry);
        }
        read.extend(new.iter().map(|i| i.to_string()));
        // What the entries refused so far would have made names more entries.
        let mut gone = made.clone();
        for entry in later.values() {
            if entry.state == write_queue::EntryState::Rejected {
                continue;
            }
            let Some(m) = Mutation::parse(&entry.payload) else {
                continue;
            };
            if m.ids().iter().any(|i| gone.contains(*i))
                && let Some(item) = m.item_id()
            {
                gone.insert(item.to_string());
            }
        }
        asked.extend(gone);
    }
    let mut gone = made;
    let mut rejected = vec![(id, reason)];
    let mut rewrites = Vec::new();
    for entry in later.into_values() {
        if entry.state == write_queue::EntryState::Rejected {
            continue;
        }
        let Some(later) = Mutation::parse(&entry.payload) else {
            continue;
        };
        if later.ids().iter().any(|i| gone.contains(*i)) {
            if let Some(item) = later.item_id() {
                gone.insert(item.to_string());
            }
            rejected.push((entry.id, not_sent.to_string()));
            continue;
        }
        if key.is_some() && later.field_key() == key && later.base_text() == on_top {
            rewrites.push((
                entry.id,
                to_payload(&later.with_base(mutation.base_text()))?,
            ));
        }
    }
    write_queue::reject_all_and_rewrite(&storage.state, rejected, rewrites)
}

/// A mutation as the write queue keeps it.
pub(crate) fn to_payload(mutation: &Mutation) -> Result<String, DbError> {
    serde_json::to_string(mutation)
        .map_err(|e| DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))
}

#[cfg(test)]
mod field_tests;
#[cfg(test)]
mod issue_tests;
#[cfg(test)]
mod planning_tests;
#[cfg(test)]
mod priority_tests;
#[cfg(test)]
mod tests;
