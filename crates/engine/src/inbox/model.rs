//! Domain types for Milestone 8 (Inbox): GitHub notification threads, typed producer inputs
//! (M7 PRs & checks, M9 Actions runs, M10 draft releases), and projected [`InboxItem`] rows.

use serde::{Deserialize, Serialize};

use crate::model::RepoRef;

/// A GitHub notification thread as returned by `GET /notifications?all=true`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteNotification {
    /// GitHub's thread ID (numeric string). Used as the stable remote row key.
    pub thread_id: String,
    pub repo: RepoRef,
    /// Stable GitHub repository ID (numeric or node ID) when available.
    #[serde(default)]
    pub repo_id: Option<String>,
    /// GitHub's notification reason (`mention`, `review_requested`, `ci_activity`, ...).
    pub reason: String,
    /// GitHub's `subject.type` (`Issue`, `PullRequest`, `CheckSuite`, `Release`, ...).
    pub subject_type: String,
    /// GitHub's `subject.title`.
    pub subject_title: String,
    /// GitHub's `subject.url`. `None` for `CheckSuite` notifications (M6 API proof).
    #[serde(default)]
    pub subject_url: Option<String>,
    /// GitHub's `subject.latest_comment_url`. `None` for `CheckSuite` notifications.
    #[serde(default)]
    pub latest_comment_url: Option<String>,
    /// Resolved stable remote subject ID when known from the API or cache.
    #[serde(default)]
    pub subject_id: Option<String>,
    /// Resolved issue or PR number parsed from `subject_url`, when present.
    #[serde(default)]
    pub subject_number: Option<u64>,
    pub unread: bool,
    /// ISO 8601 UTC timestamp of the latest thread update.
    pub updated_at: String,
    /// ISO 8601 UTC timestamp of when the thread was last read on GitHub, if any.
    #[serde(default)]
    pub last_read_at: Option<String>,
}

/// Where an [`InboxItem`] originated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InboxSource {
    GitHubThread,
    PullRequest,
    PullRequestCheck,
    ActionsRun,
    ReleaseDraft,
}

impl InboxSource {
    pub fn as_str(self) -> &'static str {
        match self {
            InboxSource::GitHubThread => "github_thread",
            InboxSource::PullRequest => "pull_request",
            InboxSource::PullRequestCheck => "pull_request_check",
            InboxSource::ActionsRun => "actions_run",
            InboxSource::ReleaseDraft => "release_draft",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "github_thread" => InboxSource::GitHubThread,
            "pull_request" => InboxSource::PullRequest,
            "pull_request_check" => InboxSource::PullRequestCheck,
            "actions_run" => InboxSource::ActionsRun,
            "release_draft" => InboxSource::ReleaseDraft,
            _ => return None,
        })
    }
}

/// Why an [`InboxItem`] needs attention.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InboxReason {
    Mention,
    ReviewRequested,
    ReviewReceived,
    AgentPrOpened,
    CheckFailed,
    RunFailed,
    RunStuck,
    ReleaseDraft,
    Assign,
    Author,
    Comment,
    CiActivity,
    StateChange,
    Subscribed,
    TeamMention,
    Other(String),
}

impl InboxReason {
    /// Parses a GitHub notification `reason` string or internal reason key.
    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "mention" => InboxReason::Mention,
            "review_requested" => InboxReason::ReviewRequested,
            "review_received" => InboxReason::ReviewReceived,
            "agent_pr_opened" => InboxReason::AgentPrOpened,
            "check_failed" => InboxReason::CheckFailed,
            "run_failed" => InboxReason::RunFailed,
            "run_stuck" => InboxReason::RunStuck,
            "release_draft" => InboxReason::ReleaseDraft,
            "assign" => InboxReason::Assign,
            "author" => InboxReason::Author,
            "comment" => InboxReason::Comment,
            "ci_activity" => InboxReason::CiActivity,
            "state_change" => InboxReason::StateChange,
            "subscribed" => InboxReason::Subscribed,
            "team_mention" => InboxReason::TeamMention,
            other => InboxReason::Other(other.to_string()),
        }
    }

    /// Stable lowercase key segment used in local row and state keys.
    pub fn key_segment(&self) -> &str {
        match self {
            InboxReason::Mention => "mention",
            InboxReason::ReviewRequested => "review_requested",
            InboxReason::ReviewReceived => "review_received",
            InboxReason::AgentPrOpened => "agent_pr_opened",
            InboxReason::CheckFailed => "check_failed",
            InboxReason::RunFailed => "run_failed",
            InboxReason::RunStuck => "run_stuck",
            InboxReason::ReleaseDraft => "release_draft",
            InboxReason::Assign => "assign",
            InboxReason::Author => "author",
            InboxReason::Comment => "comment",
            InboxReason::CiActivity => "ci_activity",
            InboxReason::StateChange => "state_change",
            InboxReason::Subscribed => "subscribed",
            InboxReason::TeamMention => "team_mention",
            InboxReason::Other(raw) => raw.as_str(),
        }
    }
}

/// Typed navigation target for an [`InboxItem`]. Missing targets (`None`) leave the row readable
/// with an unavailable open action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InboxTarget {
    Issue {
        repo: RepoRef,
        repo_id: Option<String>,
        issue_id: Option<String>,
        number: u64,
    },
    PullRequest {
        repo: RepoRef,
        repo_id: Option<String>,
        pr_id: Option<String>,
        number: u64,
    },
    PullRequestChecks {
        repo: RepoRef,
        repo_id: Option<String>,
        pr_id: Option<String>,
        number: u64,
        head_oid: String,
        check_id: Option<String>,
        job_id: Option<u64>,
    },
    RunAttempt {
        repo: RepoRef,
        repo_id: Option<String>,
        run_id: String,
        attempt: u32,
    },
    Release {
        repo: RepoRef,
        repo_id: Option<String>,
        release_id: String,
        tag_name: String,
    },
}

/// Local visibility of an [`InboxItem`], derived from `state.db` (`notification_state`) and the
/// injected clock. Mute wins over snooze.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InboxVisibility {
    Visible,
    Snoozed { until_ms: i64 },
    Muted,
}

/// Where a queued remote mark-read or mark-done write for a GitHub thread stands. A pending
/// mark-done hides its row, so only its refusal shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InboxWrite {
    Pending,
    Retrying {
        error: String,
    },
    Rejected {
        reason: String,
    },
    /// GitHub refused to mark the thread done: it is back in the Inbox.
    DoneRejected {
        reason: String,
    },
}

/// A projected row in the Inbox, ready for `Snapshot` and the UI store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxItem {
    /// Stable row key. Remote threads use their thread ID; local alerts combine reason, subject
    /// ID and occurrence.
    pub key: String,
    /// Key used for local snooze and mute in `state.db` (`thread:<id>` or
    /// `local:<reason>:<subject_id>`). Muting this key hides future occurrences too.
    pub state_key: String,
    /// GitHub thread ID when backed by (or combined with) a GitHub notification thread.
    pub thread_id: Option<String>,
    pub source: InboxSource,
    pub repo: RepoRef,
    pub repo_id: Option<String>,
    pub reason: InboxReason,
    pub title: String,
    /// Optional supporting line (failed check/step, reviewer, workflow/branch).
    pub detail: Option<String>,
    /// ISO 8601 UTC timestamp used for newest-first ordering.
    pub event_time: String,
    /// Observed revision passed back to `MarkInboxRead` and `MarkInboxDone` so newer unread
    /// updates arriving in flight are preserved.
    pub revision: String,
    pub unread: bool,
    pub target: Option<InboxTarget>,
    pub visibility: InboxVisibility,
    pub write: Option<InboxWrite>,
}

/// Typed PR event inputs produced by Milestone 7 (or deterministic fixtures).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrAlertInput {
    AgentPrOpened {
        repo: RepoRef,
        repo_id: Option<String>,
        pr_id: String,
        number: u64,
        title: String,
        author_login: String,
        observed_at: String,
    },
    ReviewRequested {
        repo: RepoRef,
        repo_id: Option<String>,
        pr_id: String,
        number: u64,
        title: String,
        event_id: String,
        requester_login: Option<String>,
        observed_at: String,
    },
    ReviewReceived {
        repo: RepoRef,
        repo_id: Option<String>,
        pr_id: String,
        number: u64,
        title: String,
        event_id: String,
        reviewer_login: String,
        review_state: String,
        observed_at: String,
    },
}

/// Aggregate or specific check state observed for a PR head commit by Milestone 7.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckSignalState {
    Passing,
    Pending,
    Failing,
}

/// Specific failing check context that enriches a rollup failure alert once check details arrive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedCheckDetail {
    pub check_id: Option<String>,
    pub attempt_id: Option<String>,
    pub name: String,
    pub failed_step: Option<String>,
    pub job_id: Option<u64>,
}

/// Typed PR check signal produced by Milestone 7 (or deterministic fixtures).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCheckAlertInput {
    pub repo: RepoRef,
    pub repo_id: Option<String>,
    pub pr_id: String,
    pub number: u64,
    pub pr_title: String,
    pub head_oid: String,
    pub state: CheckSignalState,
    pub observed_at: String,
    pub failed_check: Option<FailedCheckDetail>,
}

/// Kind of Actions run alert produced by Milestone 9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunAlertKind {
    Failed,
    Stuck,
}

/// Typed Actions run transition produced by Milestone 9 (or deterministic fixtures).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunAlertInput {
    pub repo: RepoRef,
    pub repo_id: Option<String>,
    pub run_id: String,
    pub attempt: u32,
    pub workflow_name: String,
    pub title: String,
    pub branch: Option<String>,
    pub kind: RunAlertKind,
    pub observed_at: String,
}

/// Typed draft release observation produced by Milestone 10 (or deterministic fixtures).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseDraftAlertInput {
    pub repo: RepoRef,
    pub repo_id: Option<String>,
    pub release_id: String,
    pub tag_name: String,
    pub title: String,
    pub observed_at: String,
}

/// Unified typed producer input of the Inbox projection (`inbox::store::ingest_inputs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InboxInput {
    Pr(PrAlertInput),
    PrCheck(PrCheckAlertInput),
    Run(RunAlertInput),
    ReleaseDraft(ReleaseDraftAlertInput),
}

/// Parses an issue or pull request number from a GitHub API subject URL such as
/// `https://api.github.com/repos/owner/name/issues/42` or `.../pulls/7`.
pub fn parse_subject_number(subject_url: Option<&str>) -> Option<u64> {
    let url = subject_url?;
    let trimmed = url.trim_end_matches('/');
    let last = trimmed.rsplit('/').next()?;
    last.parse::<u64>().ok()
}

/// Builds the local visibility state key for a GitHub thread.
pub fn thread_state_key(thread_id: &str) -> String {
    format!("thread:{thread_id}")
}

/// Builds the local visibility state key for a local alert (`local:<reason>:<subject_id>`).
pub fn local_state_key(reason: &InboxReason, subject_id: &str) -> String {
    format!("local:{}:{subject_id}", reason.key_segment())
}

/// Builds the stable row key for a local alert (`alert:<reason>:<subject_id>:<occurrence>`).
pub fn local_row_key(reason: &InboxReason, subject_id: &str, occurrence: &str) -> String {
    format!("alert:{}:{subject_id}:{occurrence}", reason.key_segment())
}
