//! Domain types for GitHub Actions workflows, runs, jobs, log tails, commands and transitions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::clock::Timestamp;
use crate::model::RepoRef;

/// Threshold without a status or step transition before an active run is considered stuck (30 min).
pub const STUCK_RUN_THRESHOLD_MS: i64 = 30 * 60 * 1_000;

/// State of an Actions workflow file in a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowState {
    Active,
    DisabledManually,
    DisabledInactivity,
    Unknown,
}

impl WorkflowState {
    pub fn as_str(self) -> &'static str {
        match self {
            WorkflowState::Active => "active",
            WorkflowState::DisabledManually => "disabled_manually",
            WorkflowState::DisabledInactivity => "disabled_inactivity",
            WorkflowState::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "active" => WorkflowState::Active,
            "disabled_manually" => WorkflowState::DisabledManually,
            "disabled_inactivity" => WorkflowState::DisabledInactivity,
            _ => WorkflowState::Unknown,
        }
    }
}

/// An Actions workflow file in a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    pub id: u64,
    pub node_id: String,
    pub repo: RepoRef,
    pub name: String,
    pub path: String,
    pub state: WorkflowState,
    /// Whether the workflow supports manual `workflow_dispatch`.
    pub dispatchable: bool,
    pub html_url: String,
    pub updated_at: String,
}

/// Supported input types for `workflow_dispatch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkflowInputType {
    String,
    Boolean,
    Number,
    Environment,
    Choice { options: Vec<String> },
}

/// One named input of a `workflow_dispatch` trigger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowInputSpec {
    pub name: String,
    pub description: Option<String>,
    pub required: bool,
    pub default: Option<String>,
    pub input_type: WorkflowInputType,
}

/// Resolved `workflow_dispatch` schema for a workflow at a specific git ref.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowDispatchSchema {
    pub repo: RepoRef,
    pub workflow_id: u64,
    pub git_ref: String,
    pub dispatchable: bool,
    pub inputs: Vec<WorkflowInputSpec>,
}

/// Execution status of a workflow run, job or step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    InProgress,
    Completed,
    Waiting,
    Requested,
    Pending,
    Unknown,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RunStatus::Queued => "queued",
            RunStatus::InProgress => "in_progress",
            RunStatus::Completed => "completed",
            RunStatus::Waiting => "waiting",
            RunStatus::Requested => "requested",
            RunStatus::Pending => "pending",
            RunStatus::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "queued" => RunStatus::Queued,
            "in_progress" => RunStatus::InProgress,
            "completed" => RunStatus::Completed,
            "waiting" => RunStatus::Waiting,
            "requested" => RunStatus::Requested,
            "pending" => RunStatus::Pending,
            _ => RunStatus::Unknown,
        }
    }

    /// Whether the run or job is still active (not completed).
    pub fn is_active(self) -> bool {
        matches!(
            self,
            RunStatus::Queued
                | RunStatus::InProgress
                | RunStatus::Waiting
                | RunStatus::Requested
                | RunStatus::Pending
        )
    }

    pub fn is_completed(self) -> bool {
        self == RunStatus::Completed
    }
}

/// Terminal conclusion of a workflow run, job or step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunConclusion {
    Success,
    Failure,
    Cancelled,
    TimedOut,
    ActionRequired,
    Neutral,
    Skipped,
    Stale,
    StartupFailure,
    Unknown,
}

impl RunConclusion {
    pub fn as_str(self) -> &'static str {
        match self {
            RunConclusion::Success => "success",
            RunConclusion::Failure => "failure",
            RunConclusion::Cancelled => "cancelled",
            RunConclusion::TimedOut => "timed_out",
            RunConclusion::ActionRequired => "action_required",
            RunConclusion::Neutral => "neutral",
            RunConclusion::Skipped => "skipped",
            RunConclusion::Stale => "stale",
            RunConclusion::StartupFailure => "startup_failure",
            RunConclusion::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "success" => RunConclusion::Success,
            "failure" => RunConclusion::Failure,
            "cancelled" => RunConclusion::Cancelled,
            "timed_out" => RunConclusion::TimedOut,
            "action_required" => RunConclusion::ActionRequired,
            "neutral" => RunConclusion::Neutral,
            "skipped" => RunConclusion::Skipped,
            "stale" => RunConclusion::Stale,
            "startup_failure" => RunConclusion::StartupFailure,
            _ => RunConclusion::Unknown,
        }
    }

    /// Whether this conclusion represents a failure for alerts and failed-job retry.
    pub fn is_failure(self) -> bool {
        matches!(
            self,
            RunConclusion::Failure | RunConclusion::TimedOut | RunConclusion::StartupFailure
        )
    }
}

/// Summary of one Actions workflow run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRun {
    pub id: u64,
    pub node_id: String,
    pub repo: RepoRef,
    pub workflow_id: u64,
    pub workflow_name: String,
    pub name: String,
    pub run_number: u64,
    pub attempt: u32,
    pub status: RunStatus,
    pub conclusion: Option<RunConclusion>,
    pub head_sha: String,
    pub head_branch: String,
    pub event: String,
    pub actor_login: String,
    pub actor_avatar_url: String,
    pub html_url: String,
    pub created_at: String,
    pub started_at: Option<String>,
    pub updated_at: String,
    pub completed_at: Option<String>,
    /// Epoch ms of the last observed status or step transition for this attempt.
    pub last_transition_at: i64,
    /// Epoch ms of the last fresh active observation from a successful read.
    pub last_active_observed_at: Option<i64>,
}

impl WorkflowRun {
    /// Stable entity key used in `Changed` events and UI store maps.
    pub fn store_key(repo: &RepoRef, run_id: u64) -> String {
        format!("{}:{run_id}", repo.full_name())
    }

    pub fn key(&self) -> String {
        Self::store_key(&self.repo, self.id)
    }

    /// Elapsed duration in milliseconds, computed from the injected clock while active.
    pub fn elapsed_ms(&self, now: Timestamp) -> Option<i64> {
        let start = self
            .started_at
            .as_deref()
            .and_then(parse_iso8601_ms)
            .or_else(|| parse_iso8601_ms(&self.created_at))?;
        let end = if self.status.is_active() {
            now.0
        } else {
            self.completed_at
                .as_deref()
                .and_then(parse_iso8601_ms)
                .or_else(|| parse_iso8601_ms(&self.updated_at))?
        };
        Some((end - start).max(0))
    }
}

/// One ordered step inside a workflow job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobStep {
    pub number: u32,
    pub name: String,
    pub status: RunStatus,
    pub conclusion: Option<RunConclusion>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}

/// One job belonging to a specific `(run_id, run_attempt)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowJob {
    pub id: u64,
    pub run_id: u64,
    pub run_attempt: u32,
    pub repo: RepoRef,
    pub name: String,
    pub status: RunStatus,
    pub conclusion: Option<RunConclusion>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub html_url: String,
    pub steps: Vec<JobStep>,
}

impl WorkflowJob {
    /// Returns the names of failed steps in step order.
    pub fn failed_step_names(&self) -> Vec<String> {
        self.steps
            .iter()
            .filter(|s| s.conclusion.is_some_and(RunConclusion::is_failure))
            .map(|s| s.name.clone())
            .collect()
    }
}

/// Whether the log tail could be scoped to a known failed step or represents a general job tail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogTailScope {
    FailedStep { step_name: String },
    JobTail,
}

/// Why a bounded log tail is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogTailUnavailableReason {
    IgnoredRange,
    ExpiredUrl,
    MissingLength,
    NotFound,
    Network,
    InvalidLimit,
}

/// Result of reading the bounded tail of a job's plain-text log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LogTailState {
    Loading,
    Empty,
    Ready {
        text: String,
        scope: LogTailScope,
        byte_start: u64,
        byte_end: u64,
        total_bytes: u64,
        truncated: bool,
    },
    Unavailable {
        reason: LogTailUnavailableReason,
        message: String,
    },
}

/// State of an on-demand read (detail jobs, log tail, dispatch schema).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ReadPhase {
    Idle,
    Loading,
    Partial,
    Complete,
    Failed { message: String },
}

/// Typed run transition emitted for M8 Inbox consumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunTransitionKind {
    Failed,
    Stuck,
}

impl RunTransitionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RunTransitionKind::Failed => "failed",
            RunTransitionKind::Stuck => "stuck",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "stuck" => RunTransitionKind::Stuck,
            _ => RunTransitionKind::Failed,
        }
    }
}

/// A run failure or stuck-run transition keyed once per reason and attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunTransition {
    pub key: String,
    pub repo: RepoRef,
    pub run_id: u64,
    pub workflow_id: u64,
    pub workflow_name: String,
    pub run_name: String,
    pub attempt: u32,
    pub kind: RunTransitionKind,
    pub occurred_at: i64,
    pub active: bool,
    pub head_sha: String,
    pub head_branch: String,
}

impl RunTransition {
    pub fn key_for(repo: &RepoRef, run_id: u64, attempt: u32, kind: RunTransitionKind) -> String {
        format!(
            "actions:{}:{}:{run_id}:attempt:{attempt}",
            kind.as_str(),
            repo.full_name()
        )
    }
}

/// Mode for re-running a completed workflow run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RerunMode {
    All,
    FailedJobs,
}

/// Kind of Actions control command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionsCommandKind {
    Dispatch,
    RerunAll,
    RerunFailedJobs,
    Cancel,
}

impl ActionsCommandKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ActionsCommandKind::Dispatch => "dispatch",
            ActionsCommandKind::RerunAll => "rerun_all",
            ActionsCommandKind::RerunFailedJobs => "rerun_failed_jobs",
            ActionsCommandKind::Cancel => "cancel",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "rerun_all" => ActionsCommandKind::RerunAll,
            "rerun_failed_jobs" => ActionsCommandKind::RerunFailedJobs,
            "cancel" => ActionsCommandKind::Cancel,
            _ => ActionsCommandKind::Dispatch,
        }
    }
}

/// Acceptance state of an Actions command, displayed separately from actual run state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ActionsCommandState {
    Pending,
    Accepted,
    Rejected { reason: String },
    Unknown { reason: String },
}

/// Persisted status of an Actions control command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionsCommandStatus {
    pub action_id: i64,
    pub repo: RepoRef,
    pub workflow_id: Option<u64>,
    pub run_id: Option<u64>,
    pub attempt: Option<u32>,
    pub kind: ActionsCommandKind,
    pub state: ActionsCommandState,
    pub updated_at: i64,
}

/// Detail view of a selected run and attempt, including jobs and optional log tail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionsRunDetail {
    pub repo: RepoRef,
    pub run_id: u64,
    pub attempt: u32,
    pub run: Option<WorkflowRun>,
    pub jobs: Vec<WorkflowJob>,
    pub jobs_read: ReadPhase,
    pub log_job_id: Option<u64>,
    pub log_tail: Option<LogTailState>,
}

/// Demand registered by the UI or M7 for on-demand Actions network work during `advance`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunDetailDemand {
    pub revision: u64,
    pub repo: RepoRef,
    pub run_id: u64,
    pub attempt: u32,
}

/// Demand registered by the UI to fetch a bounded job log tail during `advance`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogTailDemand {
    pub revision: u64,
    pub repo: RepoRef,
    pub run_id: u64,
    pub attempt: u32,
    pub job_id: u64,
    pub byte_limit: u64,
}

/// Demand registered by the UI to resolve a workflow's dispatch input schema for a ref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchSchemaDemand {
    pub revision: u64,
    pub repo: RepoRef,
    pub workflow_id: u64,
    pub git_ref: String,
}

/// Input arguments for dispatching a workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchRequest {
    pub repo: RepoRef,
    pub workflow_id: u64,
    pub git_ref: String,
    pub inputs: BTreeMap<String, String>,
}

/// Parses an RFC 3339 / ISO 8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ` or with fractional seconds)
/// into milliseconds since the Unix epoch.
pub fn parse_iso8601_ms(text: &str) -> Option<i64> {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    let month: i64 = text.get(5..7)?.parse().ok()?;
    let day: i64 = text.get(8..10)?.parse().ok()?;
    let hour: i64 = text.get(11..13)?.parse().ok()?;
    let minute: i64 = text.get(14..16)?.parse().ok()?;
    let second: i64 = text.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }
    let rest = text.get(19..)?;
    if !rest.ends_with('Z') && !rest.ends_with('z') {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3_600 + minute * 60 + second;
    Some(secs * 1_000)
}

/// Howard Hinnant's civil-from-days inverse: days since 1970-01-01.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
