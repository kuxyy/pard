//! Typed IPC views and commands for Milestone 9 (Actions).
//!
//! 64-bit GitHub IDs (`workflow_id`, `run_id`, `job_id`, `action_id`) are transmitted as decimal
//! strings to preserve full 64-bit precision across JavaScript IPC without BigInt serialization.

use std::collections::BTreeMap;

use engine::actions::{
    ActionsCommandKind, ActionsCommandState, ActionsCommandStatus, ActionsRunDetail,
    DEFAULT_LOG_TAIL_BYTES, DispatchRequest, JobStep, LogTailScope, LogTailState,
    LogTailUnavailableReason, ReadPhase, RerunMode, RunConclusion, RunStatus, RunTransition,
    RunTransitionKind, Workflow, WorkflowDispatchSchema, WorkflowInputSpec, WorkflowInputType,
    WorkflowJob, WorkflowRun, WorkflowState,
};
use engine::model::RepoRef;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};

use crate::{App, emit_changed};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ActionsWorkflowView {
    pub id: String,
    pub node_id: String,
    pub repo: String,
    pub name: String,
    pub path: String,
    pub state: String,
    pub dispatchable: bool,
    pub html_url: String,
    pub updated_at: String,
}

impl ActionsWorkflowView {
    pub(crate) fn from_engine(w: Workflow) -> Self {
        Self {
            id: w.id.to_string(),
            node_id: w.node_id,
            repo: w.repo.full_name(),
            name: w.name,
            path: w.path,
            state: workflow_state_str(w.state).to_string(),
            dispatchable: w.dispatchable,
            html_url: w.html_url,
            updated_at: w.updated_at,
        }
    }
}

fn workflow_state_str(state: WorkflowState) -> &'static str {
    state.as_str()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ActionsRunView {
    pub id: String,
    pub node_id: String,
    pub repo: String,
    pub workflow_id: String,
    pub workflow_name: String,
    pub name: String,
    pub run_number: f64,
    pub attempt: u32,
    pub status: String,
    pub conclusion: Option<String>,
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
    pub last_transition_at: f64,
    pub last_active_observed_at: Option<f64>,
}

impl ActionsRunView {
    pub(crate) fn from_engine(r: WorkflowRun) -> Self {
        Self {
            id: r.id.to_string(),
            node_id: r.node_id,
            repo: r.repo.full_name(),
            workflow_id: r.workflow_id.to_string(),
            workflow_name: r.workflow_name,
            name: r.name,
            run_number: r.run_number as f64,
            attempt: r.attempt,
            status: r.status.as_str().to_string(),
            conclusion: r.conclusion.map(|c| c.as_str().to_string()),
            head_sha: r.head_sha,
            head_branch: r.head_branch,
            event: r.event,
            actor_login: r.actor_login,
            actor_avatar_url: r.actor_avatar_url,
            html_url: r.html_url,
            created_at: r.created_at,
            started_at: r.started_at,
            updated_at: r.updated_at,
            completed_at: r.completed_at,
            last_transition_at: r.last_transition_at as f64,
            last_active_observed_at: r.last_active_observed_at.map(|v| v as f64),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ActionsJobStepView {
    pub number: u32,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}

impl ActionsJobStepView {
    fn from_engine(s: JobStep) -> Self {
        Self {
            number: s.number,
            name: s.name,
            status: run_status_str(s.status).to_string(),
            conclusion: s.conclusion.map(|c| run_conclusion_str(c).to_string()),
            started_at: s.started_at,
            completed_at: s.completed_at,
        }
    }
}

fn run_status_str(status: RunStatus) -> &'static str {
    status.as_str()
}

fn run_conclusion_str(conclusion: RunConclusion) -> &'static str {
    conclusion.as_str()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ActionsJobView {
    pub id: String,
    pub run_id: String,
    pub run_attempt: u32,
    pub repo: String,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub html_url: String,
    pub steps: Vec<ActionsJobStepView>,
}

impl ActionsJobView {
    fn from_engine(j: WorkflowJob) -> Self {
        Self {
            id: j.id.to_string(),
            run_id: j.run_id.to_string(),
            run_attempt: j.run_attempt,
            repo: j.repo.full_name(),
            name: j.name,
            status: j.status.as_str().to_string(),
            conclusion: j.conclusion.map(|c| c.as_str().to_string()),
            started_at: j.started_at,
            completed_at: j.completed_at,
            html_url: j.html_url,
            steps: j
                .steps
                .into_iter()
                .map(ActionsJobStepView::from_engine)
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogTailScopeView {
    FailedStep { step_name: String },
    JobTail,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LogTailStateView {
    Loading,
    Empty,
    Ready {
        text: String,
        scope: LogTailScopeView,
        byte_start: f64,
        byte_end: f64,
        total_bytes: f64,
        truncated: bool,
    },
    Unavailable {
        reason: String,
        message: String,
    },
}

impl LogTailStateView {
    fn from_engine(state: LogTailState) -> Self {
        match state {
            LogTailState::Loading => LogTailStateView::Loading,
            LogTailState::Empty => LogTailStateView::Empty,
            LogTailState::Ready {
                text,
                scope,
                byte_start,
                byte_end,
                total_bytes,
                truncated,
            } => LogTailStateView::Ready {
                text,
                scope: match scope {
                    LogTailScope::FailedStep { step_name } => {
                        LogTailScopeView::FailedStep { step_name }
                    }
                    LogTailScope::JobTail => LogTailScopeView::JobTail,
                },
                byte_start: byte_start as f64,
                byte_end: byte_end as f64,
                total_bytes: total_bytes as f64,
                truncated,
            },
            LogTailState::Unavailable { reason, message } => LogTailStateView::Unavailable {
                reason: unavailable_reason_str(reason).to_string(),
                message,
            },
        }
    }
}

fn unavailable_reason_str(reason: LogTailUnavailableReason) -> &'static str {
    match reason {
        LogTailUnavailableReason::IgnoredRange => "ignored_range",
        LogTailUnavailableReason::ExpiredUrl => "expired_url",
        LogTailUnavailableReason::MissingLength => "missing_length",
        LogTailUnavailableReason::NotFound => "not_found",
        LogTailUnavailableReason::Network => "network",
        LogTailUnavailableReason::InvalidLimit => "invalid_limit",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ReadPhaseView {
    Idle,
    Loading,
    Partial,
    Complete,
    Failed { message: String },
}

impl ReadPhaseView {
    fn from_engine(phase: ReadPhase) -> Self {
        match phase {
            ReadPhase::Idle => ReadPhaseView::Idle,
            ReadPhase::Loading => ReadPhaseView::Loading,
            ReadPhase::Partial => ReadPhaseView::Partial,
            ReadPhase::Complete => ReadPhaseView::Complete,
            ReadPhase::Failed { message } => ReadPhaseView::Failed { message },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ActionsRunDetailView {
    pub repo: String,
    pub run_id: String,
    pub attempt: u32,
    pub run: Option<ActionsRunView>,
    pub jobs: Vec<ActionsJobView>,
    pub jobs_read: ReadPhaseView,
    pub log_job_id: Option<String>,
    pub log_tail: Option<LogTailStateView>,
}

impl ActionsRunDetailView {
    fn from_engine(d: ActionsRunDetail) -> Self {
        Self {
            repo: d.repo.full_name(),
            run_id: d.run_id.to_string(),
            attempt: d.attempt,
            run: d.run.map(ActionsRunView::from_engine),
            jobs: d
                .jobs
                .into_iter()
                .map(ActionsJobView::from_engine)
                .collect(),
            jobs_read: ReadPhaseView::from_engine(d.jobs_read),
            log_job_id: d.log_job_id.map(|id| id.to_string()),
            log_tail: d.log_tail.map(LogTailStateView::from_engine),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct WorkflowInputSpecView {
    pub name: String,
    pub description: Option<String>,
    pub required: bool,
    pub default: Option<String>,
    pub input_type: String,
    pub options: Vec<String>,
}

impl WorkflowInputSpecView {
    fn from_engine(spec: WorkflowInputSpec) -> Self {
        let (input_type, options) = match spec.input_type {
            WorkflowInputType::String => ("string", Vec::new()),
            WorkflowInputType::Boolean => ("boolean", Vec::new()),
            WorkflowInputType::Number => ("number", Vec::new()),
            WorkflowInputType::Environment => ("environment", Vec::new()),
            WorkflowInputType::Choice { options } => ("choice", options),
        };
        Self {
            name: spec.name,
            description: spec.description,
            required: spec.required,
            default: spec.default,
            input_type: input_type.to_string(),
            options,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct WorkflowDispatchSchemaView {
    pub repo: String,
    pub workflow_id: String,
    pub git_ref: String,
    pub dispatchable: bool,
    pub inputs: Vec<WorkflowInputSpecView>,
}

impl WorkflowDispatchSchemaView {
    fn from_engine(s: WorkflowDispatchSchema) -> Self {
        Self {
            repo: s.repo.full_name(),
            workflow_id: s.workflow_id.to_string(),
            git_ref: s.git_ref,
            dispatchable: s.dispatchable,
            inputs: s
                .inputs
                .into_iter()
                .map(WorkflowInputSpecView::from_engine)
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DispatchSchemaResultView {
    pub phase: ReadPhaseView,
    pub schema: Option<WorkflowDispatchSchemaView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ActionsCommandStatusView {
    pub action_id: String,
    pub repo: String,
    pub workflow_id: Option<String>,
    pub run_id: Option<String>,
    pub attempt: Option<u32>,
    pub kind: String,
    pub state: String,
    pub reason: Option<String>,
    pub updated_at: f64,
}

impl ActionsCommandStatusView {
    pub(crate) fn from_engine(c: ActionsCommandStatus) -> Self {
        let (state, reason) = match c.state {
            ActionsCommandState::Pending => ("pending", None),
            ActionsCommandState::Accepted => ("accepted", None),
            ActionsCommandState::Rejected { reason } => ("rejected", Some(reason)),
            ActionsCommandState::Unknown { reason } => ("unknown", Some(reason)),
        };
        Self {
            action_id: c.action_id.to_string(),
            repo: c.repo.full_name(),
            workflow_id: c.workflow_id.map(|v| v.to_string()),
            run_id: c.run_id.map(|v| v.to_string()),
            attempt: c.attempt,
            kind: command_kind_str(c.kind).to_string(),
            state: state.to_string(),
            reason,
            updated_at: c.updated_at as f64,
        }
    }
}

fn command_kind_str(kind: ActionsCommandKind) -> &'static str {
    kind.as_str()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ActionsRunTransitionView {
    pub key: String,
    pub repo: String,
    pub run_id: String,
    pub workflow_id: String,
    pub workflow_name: String,
    pub run_name: String,
    pub attempt: u32,
    pub kind: String,
    pub occurred_at: f64,
    pub active: bool,
    pub head_sha: String,
    pub head_branch: String,
}

impl ActionsRunTransitionView {
    pub(crate) fn from_engine(t: RunTransition) -> Self {
        Self {
            key: t.key,
            repo: t.repo.full_name(),
            run_id: t.run_id.to_string(),
            workflow_id: t.workflow_id.to_string(),
            workflow_name: t.workflow_name,
            run_name: t.run_name,
            attempt: t.attempt,
            kind: transition_kind_str(t.kind).to_string(),
            occurred_at: t.occurred_at as f64,
            active: t.active,
            head_sha: t.head_sha,
            head_branch: t.head_branch,
        }
    }
}

fn transition_kind_str(kind: RunTransitionKind) -> &'static str {
    kind.as_str()
}

fn parse_repo(full_name: &str) -> Result<RepoRef, String> {
    let (owner, name) = full_name
        .split_once('/')
        .ok_or_else(|| format!("invalid repository '{full_name}'"))?;
    if owner.is_empty() || name.is_empty() {
        return Err(format!("invalid repository '{full_name}'"));
    }
    Ok(RepoRef::new(owner, name))
}

/// An ID the UI sent as text. GitHub's IDs fit in SQLite's signed 64-bit integers; a larger one
/// would collide with every other oversized ID in the cache, so it is refused here.
fn parse_u64(label: &str, text: &str) -> Result<u64, String> {
    text.parse::<u64>()
        .ok()
        .filter(|id| i64::try_from(*id).is_ok())
        .ok_or_else(|| format!("invalid {label} '{text}'"))
}

/// Registers detail demand for `(repo, run_id, attempt)` and wakes `advance`.
#[tauri::command]
pub(crate) async fn actions_request_run_detail(
    state: State<'_, App>,
    repo: String,
    run_id: String,
    attempt: u32,
) -> Result<f64, String> {
    let repo = parse_repo(&repo)?;
    let run_id = parse_u64("run_id", &run_id)?;
    let rev = state.engine.request_run_detail(repo, run_id, attempt);
    state.demand_wake.notify_one();
    Ok(rev as f64)
}

/// Registers bounded log tail demand for a job and wakes `advance`.
#[tauri::command]
pub(crate) async fn actions_request_log_tail(
    state: State<'_, App>,
    repo: String,
    run_id: String,
    attempt: u32,
    job_id: String,
    byte_limit: Option<u32>,
) -> Result<f64, String> {
    let repo = parse_repo(&repo)?;
    let run_id = parse_u64("run_id", &run_id)?;
    let job_id = parse_u64("job_id", &job_id)?;
    let limit = byte_limit.map_or(DEFAULT_LOG_TAIL_BYTES, u64::from);
    let rev = state
        .engine
        .request_log_tail(repo, run_id, attempt, job_id, limit);
    state.demand_wake.notify_one();
    Ok(rev as f64)
}

/// Registers demand to resolve a workflow's `workflow_dispatch` input schema for `git_ref`.
#[tauri::command]
pub(crate) async fn actions_request_dispatch_schema(
    state: State<'_, App>,
    repo: String,
    workflow_id: String,
    git_ref: String,
) -> Result<f64, String> {
    let repo = parse_repo(&repo)?;
    let workflow_id = parse_u64("workflow_id", &workflow_id)?;
    let rev = state
        .engine
        .request_dispatch_schema(repo, workflow_id, git_ref);
    state.demand_wake.notify_one();
    Ok(rev as f64)
}

/// Reads cached run detail, attempt-scoped jobs and optional in-memory log tail.
#[tauri::command]
pub(crate) async fn actions_run_detail(
    state: State<'_, App>,
    repo: String,
    run_id: String,
    attempt: u32,
    log_job_id: Option<String>,
) -> Result<ActionsRunDetailView, String> {
    let repo = parse_repo(&repo)?;
    let run_id = parse_u64("run_id", &run_id)?;
    let log_job_id = match log_job_id {
        Some(id) => Some(parse_u64("log_job_id", &id)?),
        None => None,
    };
    let detail = state
        .engine
        .run_detail(&repo, run_id, attempt, log_job_id)
        .map_err(|e| e.to_string())?;
    Ok(ActionsRunDetailView::from_engine(detail))
}

/// Reads the cached `workflow_dispatch` input schema and read phase.
#[tauri::command]
pub(crate) async fn actions_dispatch_schema(
    state: State<'_, App>,
    repo: String,
    workflow_id: String,
    git_ref: String,
) -> Result<DispatchSchemaResultView, String> {
    let repo = parse_repo(&repo)?;
    let workflow_id = parse_u64("workflow_id", &workflow_id)?;
    let (phase, schema) = state.engine.dispatch_schema(&repo, workflow_id, &git_ref);
    Ok(DispatchSchemaResultView {
        phase: ReadPhaseView::from_engine(phase),
        schema: schema.map(WorkflowDispatchSchemaView::from_engine),
    })
}

/// Validates and queues a `workflow_dispatch` command. Returns the action ID.
#[tauri::command]
pub(crate) async fn actions_dispatch_workflow(
    app: AppHandle,
    state: State<'_, App>,
    repo: String,
    workflow_id: String,
    git_ref: String,
    inputs: BTreeMap<String, String>,
) -> Result<String, String> {
    let repo = parse_repo(&repo)?;
    let workflow_id = parse_u64("workflow_id", &workflow_id)?;
    let (action_id, changed) = state
        .engine
        .dispatch_workflow(DispatchRequest {
            repo,
            workflow_id,
            git_ref,
            inputs,
        })
        .map_err(|e| e.to_string())?;
    emit_changed(&app, &changed);
    state.wake.notify_one();
    Ok(action_id.to_string())
}

/// Validates and queues a re-run (`"all"` or `"failed_jobs"`). Returns the action ID.
#[tauri::command]
pub(crate) async fn actions_rerun_workflow_run(
    app: AppHandle,
    state: State<'_, App>,
    repo: String,
    run_id: String,
    observed_attempt: u32,
    failed_only: bool,
) -> Result<String, String> {
    let repo = parse_repo(&repo)?;
    let run_id = parse_u64("run_id", &run_id)?;
    let mode = if failed_only {
        RerunMode::FailedJobs
    } else {
        RerunMode::All
    };
    let (action_id, changed) = state
        .engine
        .rerun_workflow_run(repo, run_id, observed_attempt, mode)
        .map_err(|e| e.to_string())?;
    emit_changed(&app, &changed);
    state.wake.notify_one();
    Ok(action_id.to_string())
}

/// Validates and queues a cancellation for an active run attempt. Returns the action ID.
#[tauri::command]
pub(crate) async fn actions_cancel_workflow_run(
    app: AppHandle,
    state: State<'_, App>,
    repo: String,
    run_id: String,
    observed_attempt: u32,
) -> Result<String, String> {
    let repo = parse_repo(&repo)?;
    let run_id = parse_u64("run_id", &run_id)?;
    let (action_id, changed) = state
        .engine
        .cancel_workflow_run(repo, run_id, observed_attempt)
        .map_err(|e| e.to_string())?;
    emit_changed(&app, &changed);
    state.wake.notify_one();
    Ok(action_id.to_string())
}

#[cfg(test)]
mod tests {
    use super::parse_u64;

    #[test]
    fn an_id_from_the_ui_parses_up_to_i64_max_and_nothing_else() {
        assert_eq!(parse_u64("run_id", "18000000001"), Ok(18_000_000_001));
        assert_eq!(
            parse_u64("run_id", "9223372036854775807"),
            Ok(9_223_372_036_854_775_807)
        );
        for bad in [
            "9223372036854775808",
            "18446744073709551615",
            "abc",
            "-1",
            "",
            "1.5",
            " 1",
        ] {
            assert_eq!(
                parse_u64("run_id", bad),
                Err(format!("invalid run_id '{bad}'")),
                "{bad}"
            );
        }
    }
}
