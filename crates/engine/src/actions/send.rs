//! Actions control commands (`workflow_dispatch`, re-run all / failed jobs, cancel).
//!
//! Validation runs before queueing so invalid inputs or stale attempts queue nothing.
//! Acceptance (`204`, `201`, `202`) is recorded separately from actual run state; the next
//! scheduled Actions read supplies actual runs and conclusions.
//! Lost responses (`NoAnswer`) become `Unknown` and are never automatically replayed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::dispatch::resolve_and_validate_inputs;
use super::model::{
    ActionsCommandKind, ActionsCommandState, ActionsCommandStatus, RerunMode, RunConclusion,
    WorkflowDispatchSchema,
};
use super::storage::{self, QueueSettle};
use crate::clock::Timestamp;
use crate::db::{DbError, Storage};
use crate::github::{Github, GithubError, RerunWorkflowCall, Usage, WorkflowDispatchCall};
use crate::model::RepoRef;
use crate::replica::Changed;
use crate::replica::write_queue::{self, MutationId};
use crate::send::{ActionError, Mutation};

/// Actions mutations queued in `state.db` (`write_queue`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "actions_kind", rename_all = "snake_case")]
pub(crate) enum ActionsMutation {
    DispatchWorkflow {
        repo: RepoRef,
        workflow_id: u64,
        git_ref: String,
        inputs: BTreeMap<String, String>,
    },
    RerunWorkflowRun {
        repo: RepoRef,
        run_id: u64,
        observed_attempt: u32,
        mode: RerunMode,
    },
    CancelWorkflowRun {
        repo: RepoRef,
        run_id: u64,
        observed_attempt: u32,
    },
}

/// Whether a live (pending, sending or unknown) write already retries `run_id` of `repo`, from
/// the Actions screen (`RerunWorkflowRun`) or from a PR check (`RetryFailedCheck`). A shared run
/// gets one retry, whichever screen asks first.
pub(crate) fn run_retry_queued(
    storage: &Storage,
    repo: &RepoRef,
    run_id: u64,
) -> Result<bool, DbError> {
    use crate::prs::RetryCheckTarget;
    use crate::replica::write_queue::EntryState;
    Ok(write_queue::entries(&storage.state)?
        .into_iter()
        .any(|entry| {
            matches!(
                entry.state,
                EntryState::Pending | EntryState::Sending | EntryState::Unknown
            ) && match serde_json::from_str::<Mutation>(&entry.payload) {
                Ok(Mutation::Actions(ActionsMutation::RerunWorkflowRun {
                    repo: r,
                    run_id: id,
                    ..
                })) => &r == repo && id == run_id,
                Ok(Mutation::RetryFailedCheck(retry)) => {
                    &retry.repo == repo && retry.target == RetryCheckTarget::ActionsRun { run_id }
                }
                _ => false,
            }
        }))
}

/// Checks a PR check's "retry failed jobs" against what M9 knows of the run, so M7 retries the
/// attempt its check failed on. Returns `Ok(true)` when a retry of the run is already queued
/// (nothing more to queue), `Ok(false)` when M7 may queue it. A run M9 never read passes.
pub(crate) fn validate_check_retry(
    storage: &Storage,
    repo: &RepoRef,
    head_oid: &str,
    run_id: u64,
) -> Result<bool, ActionError> {
    if run_retry_queued(storage, repo, run_id)? {
        return Ok(true);
    }
    let Some(run) = storage::read_run(&storage.cache_reader, repo, run_id)? else {
        return Ok(false);
    };
    if !run.status.is_completed() {
        return Err(ActionError::Invalid(format!(
            "Run {run_id} is already running again (attempt {}).",
            run.attempt
        )));
    }
    // The attempts the failed checks of this head ran in, from their jobs' identity.
    let checks = crate::replica::prs::read_checks_for_head(&storage.cache_reader, repo, head_oid)?;
    let jobs: Vec<u64> = checks
        .iter()
        .filter(|c| c.is_failed())
        .filter_map(|c| c.actions_job.as_ref())
        .filter(|job| job.run_id == run_id)
        .map(|job| job.job_id)
        .collect();
    let job_repo = repo.clone();
    let attempts = storage.cache_reader.call(move |c| {
        jobs.iter()
            .map(|job| storage::find_job(c, &job_repo, run_id, *job))
            .collect::<Result<Vec<_>, _>>()
    })?;
    if let Some(old) = attempts
        .iter()
        .flatten()
        .map(|job| job.run_attempt)
        .find(|attempt| *attempt < run.attempt)
    {
        return Err(ActionError::Invalid(format!(
            "This check failed on attempt {old}; run {run_id} is on attempt {} now.",
            run.attempt
        )));
    }
    if !run.conclusion.is_some_and(RunConclusion::is_failure) {
        return Err(ActionError::Invalid(format!(
            "Run {run_id} attempt {} has no failed jobs to retry.",
            run.attempt
        )));
    }
    Ok(false)
}

/// Validates and queues a `workflow_dispatch` command. Queues nothing on validation failure.
pub(crate) fn propose_dispatch(
    storage: &Storage,
    now: Timestamp,
    repo: RepoRef,
    workflow_id: u64,
    git_ref: String,
    inputs: BTreeMap<String, String>,
    schema: &WorkflowDispatchSchema,
) -> Result<(MutationId, Changed), ActionError> {
    let wf =
        storage::read_workflow(&storage.cache_reader, &repo, workflow_id)?.ok_or_else(|| {
            ActionError::NotFound(format!("workflow {workflow_id} in {}", repo.full_name()))
        })?;
    if !wf.dispatchable && !schema.dispatchable {
        return Err(ActionError::Invalid(format!(
            "workflow '{}' does not support manual dispatch",
            wf.name
        )));
    }
    let validated = resolve_and_validate_inputs(schema, &git_ref, &inputs)
        .map_err(|e| ActionError::Invalid(e.to_string()))?;

    let mutation = Mutation::Actions(ActionsMutation::DispatchWorkflow {
        repo: repo.clone(),
        workflow_id,
        git_ref,
        inputs: validated,
    });
    let payload = serde_json::to_string(&mutation)
        .map_err(|e| ActionError::Invalid(format!("could not serialize dispatch: {e}")))?;
    let id = storage::enqueue_command(
        &storage.state,
        payload,
        ActionsCommandStatus {
            action_id: 0,
            repo,
            workflow_id: Some(workflow_id),
            run_id: None,
            attempt: None,
            kind: ActionsCommandKind::Dispatch,
            state: ActionsCommandState::Pending,
            updated_at: now.0,
        },
    )?;
    let mut changed = Changed::default();
    changed.actions_commands.push(id.0.to_string());
    Ok((id, changed))
}

/// Validates and queues a re-run command (`All` or `FailedJobs`).
/// Requires a completed current attempt, rejects a stale attempt, and requires failures for
/// `FailedJobs` mode.
pub(crate) fn propose_rerun(
    storage: &Storage,
    now: Timestamp,
    repo: RepoRef,
    run_id: u64,
    observed_attempt: u32,
    mode: RerunMode,
) -> Result<(MutationId, Changed), ActionError> {
    validate_rerun_precondition(storage, &repo, run_id, observed_attempt, mode)?;
    if run_retry_queued(storage, &repo, run_id)? {
        return Err(ActionError::Invalid(format!(
            "A retry of run {run_id} is already queued."
        )));
    }

    let kind = match mode {
        RerunMode::All => ActionsCommandKind::RerunAll,
        RerunMode::FailedJobs => ActionsCommandKind::RerunFailedJobs,
    };
    let mutation = Mutation::Actions(ActionsMutation::RerunWorkflowRun {
        repo: repo.clone(),
        run_id,
        observed_attempt,
        mode,
    });
    let payload = serde_json::to_string(&mutation)
        .map_err(|e| ActionError::Invalid(format!("could not serialize rerun: {e}")))?;
    let id = storage::enqueue_command(
        &storage.state,
        payload,
        ActionsCommandStatus {
            action_id: 0,
            repo,
            workflow_id: None,
            run_id: Some(run_id),
            attempt: Some(observed_attempt),
            kind,
            state: ActionsCommandState::Pending,
            updated_at: now.0,
        },
    )?;
    let mut changed = Changed::default();
    changed.actions_commands.push(id.0.to_string());
    Ok((id, changed))
}

/// Validates and queues a cancel command.
/// Requires an active current attempt and rejects a stale attempt.
pub(crate) fn propose_cancel(
    storage: &Storage,
    now: Timestamp,
    repo: RepoRef,
    run_id: u64,
    observed_attempt: u32,
) -> Result<(MutationId, Changed), ActionError> {
    validate_cancel_precondition(storage, &repo, run_id, observed_attempt)?;

    let mutation = Mutation::Actions(ActionsMutation::CancelWorkflowRun {
        repo: repo.clone(),
        run_id,
        observed_attempt,
    });
    let payload = serde_json::to_string(&mutation)
        .map_err(|e| ActionError::Invalid(format!("could not serialize cancel: {e}")))?;
    let id = storage::enqueue_command(
        &storage.state,
        payload,
        ActionsCommandStatus {
            action_id: 0,
            repo,
            workflow_id: None,
            run_id: Some(run_id),
            attempt: Some(observed_attempt),
            kind: ActionsCommandKind::Cancel,
            state: ActionsCommandState::Pending,
            updated_at: now.0,
        },
    )?;
    let mut changed = Changed::default();
    changed.actions_commands.push(id.0.to_string());
    Ok((id, changed))
}

fn validate_rerun_precondition(
    storage: &Storage,
    repo: &RepoRef,
    run_id: u64,
    observed_attempt: u32,
    mode: RerunMode,
) -> Result<(), ActionError> {
    let run = storage::read_run(&storage.cache_reader, repo, run_id)?
        .ok_or_else(|| ActionError::NotFound(format!("run {run_id} in {}", repo.full_name())))?;
    if run.attempt != observed_attempt {
        return Err(ActionError::Invalid(format!(
            "stale attempt {observed_attempt}: current attempt is {}",
            run.attempt
        )));
    }
    if !run.status.is_completed() {
        return Err(ActionError::Invalid(format!(
            "run {run_id} is still active ({}) and cannot be re-run",
            run.status.as_str()
        )));
    }
    if mode == RerunMode::FailedJobs {
        let run_failed = run.conclusion.is_some_and(RunConclusion::is_failure);
        let jobs = storage::read_jobs(&storage.cache_reader, repo, run_id, observed_attempt)?;
        let any_job_failed = jobs
            .iter()
            .any(|j| j.conclusion.is_some_and(RunConclusion::is_failure));
        if !run_failed && !any_job_failed {
            return Err(ActionError::Invalid(format!(
                "run {run_id} attempt {observed_attempt} has no failed jobs to re-run"
            )));
        }
    }
    Ok(())
}

fn validate_cancel_precondition(
    storage: &Storage,
    repo: &RepoRef,
    run_id: u64,
    observed_attempt: u32,
) -> Result<(), ActionError> {
    let run = storage::read_run(&storage.cache_reader, repo, run_id)?
        .ok_or_else(|| ActionError::NotFound(format!("run {run_id} in {}", repo.full_name())))?;
    if run.attempt != observed_attempt {
        return Err(ActionError::Invalid(format!(
            "stale attempt {observed_attempt}: current attempt is {}",
            run.attempt
        )));
    }
    if !run.status.is_active() {
        return Err(ActionError::Invalid(format!(
            "run {run_id} is not active ({}) and cannot be cancelled",
            run.status.as_str()
        )));
    }
    Ok(())
}

/// Outcome of executing one Actions mutation in the Sender.
pub(crate) enum ActionsSendOutcome {
    /// Accepted by GitHub (`204`/`201`/`202`). Entry removed from queue; acceptance recorded.
    Accepted { usage: Usage, changed: Changed },
    /// Rejected before send (stale attempt / precondition) or by GitHub (4xx / conflict).
    Rejected { usage: Usage, changed: Changed },
    /// Lost response (`NoAnswer`): marked `Unknown` and NEVER auto-replayed.
    Unknown { changed: Changed },
    /// Transient failure (network / rate limit / unauthorized): retry with backoff.
    Retry { err: GithubError },
}

/// Sends one Actions mutation, re-checking stale-attempt preconditions before hitting GitHub.
pub(crate) async fn send_actions_mutation(
    github: &dyn Github,
    storage: &Storage,
    id: MutationId,
    mutation: &ActionsMutation,
    now: Timestamp,
) -> Result<ActionsSendOutcome, DbError> {
    // Re-check preconditions right before sending so a stale attempt is rejected before network.
    let precheck = match mutation {
        ActionsMutation::DispatchWorkflow { .. } => Ok(()),
        ActionsMutation::RerunWorkflowRun {
            repo,
            run_id,
            observed_attempt,
            mode,
        } => validate_rerun_precondition(storage, repo, *run_id, *observed_attempt, *mode),
        ActionsMutation::CancelWorkflowRun {
            repo,
            run_id,
            observed_attempt,
        } => validate_cancel_precondition(storage, repo, *run_id, *observed_attempt),
    };

    if let Err(err) = precheck {
        storage::settle_command(
            &storage.state,
            id,
            QueueSettle::Reject,
            ActionsCommandState::Rejected {
                reason: err.to_string(),
            },
            Some(now),
        )?;
        let mut changed = Changed::default();
        changed.actions_commands.push(id.0.to_string());
        return Ok(ActionsSendOutcome::Rejected {
            usage: Usage::NONE,
            changed,
        });
    }

    let result = match mutation {
        ActionsMutation::DispatchWorkflow {
            repo,
            workflow_id,
            git_ref,
            inputs,
        } => {
            github
                .dispatch_workflow(WorkflowDispatchCall {
                    repo: repo.clone(),
                    workflow_id: *workflow_id,
                    git_ref: git_ref.clone(),
                    inputs: inputs.clone(),
                })
                .await
        }
        ActionsMutation::RerunWorkflowRun {
            repo, run_id, mode, ..
        } => {
            github
                .rerun_workflow_run(RerunWorkflowCall {
                    repo: repo.clone(),
                    run_id: *run_id,
                    failed_only: *mode == RerunMode::FailedJobs,
                })
                .await
        }
        ActionsMutation::CancelWorkflowRun { repo, run_id, .. } => {
            github.cancel_workflow_run(repo.clone(), *run_id).await
        }
    };

    match result {
        Ok(metered) => {
            // An empty acknowledgement confirms only the requested operation; never synthesize a run.
            storage::settle_command(
                &storage.state,
                id,
                QueueSettle::Remove,
                ActionsCommandState::Accepted,
                Some(now),
            )?;
            let mut changed = Changed::default();
            changed.actions_commands.push(id.0.to_string());
            Ok(ActionsSendOutcome::Accepted {
                usage: metered.usage,
                changed,
            })
        }
        Err(GithubError::NoAnswer(detail)) => {
            // Never repeat a dispatch/rerun/cancel after a lost response without evidence it failed.
            let reason = format!("No response from GitHub ({detail}); outcome is unknown.");
            storage::settle_command(
                &storage.state,
                id,
                QueueSettle::Remove,
                ActionsCommandState::Unknown { reason },
                Some(now),
            )?;
            let mut changed = Changed::default();
            changed.actions_commands.push(id.0.to_string());
            Ok(ActionsSendOutcome::Unknown { changed })
        }
        Err(
            err @ (GithubError::Network(_)
            | GithubError::RateLimited { .. }
            | GithubError::Unauthorized),
        ) => Ok(ActionsSendOutcome::Retry { err }),
        Err(err) => {
            storage::settle_command(
                &storage.state,
                id,
                QueueSettle::Reject,
                ActionsCommandState::Rejected {
                    reason: err.to_string(),
                },
                Some(now),
            )?;
            let mut changed = Changed::default();
            changed.actions_commands.push(id.0.to_string());
            Ok(ActionsSendOutcome::Rejected {
                usage: Usage::rest(1),
                changed,
            })
        }
    }
}

/// The reason shown for an Actions command the app was sending when it stopped.
pub(crate) const CRASH_UNKNOWN_REASON: &str = "The app stopped while sending this command; its outcome is unknown. Check the runs before trying again.";

/// An Actions command found `unknown` in the queue (the app stopped while sending it): its
/// status becomes `Unknown` and it leaves the queue in one transaction. It is never sent again:
/// a dispatch or a re-run that reached GitHub would start a second run.
pub(crate) fn settle_lost(
    storage: &Storage,
    id: MutationId,
    now: Option<Timestamp>,
) -> Result<Changed, DbError> {
    storage::settle_command(
        &storage.state,
        id,
        QueueSettle::Remove,
        ActionsCommandState::Unknown {
            reason: CRASH_UNKNOWN_REASON.into(),
        },
        now,
    )?;
    let mut changed = Changed::default();
    changed.actions_commands.push(id.0.to_string());
    Ok(changed)
}
