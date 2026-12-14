//! SQLite storage for Actions workflows, runs, attempt-scoped jobs, transitions and command status.
//!
//! Remote data lives in `cache.db` (disposable, rebuilt from GitHub).
//! Command acceptance status lives in `state.db` (separate from run state).

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};

use super::model::{
    ActionsCommandKind, ActionsCommandState, ActionsCommandStatus, JobStep, RunConclusion,
    RunStatus, RunTransition, RunTransitionKind, STUCK_RUN_THRESHOLD_MS, Workflow, WorkflowJob,
    WorkflowRun, WorkflowState,
};
use crate::clock::Timestamp;
use crate::db::{DbError, Reader, Writer};
use crate::model::RepoRef;
use crate::replica::write_queue::{self, MutationId};

/// Upserts workflows for a repository in `cache.db`, returning the changed store keys (`repo:id`).
pub(crate) fn upsert_workflows(
    cache: &Writer,
    workflows: Vec<Workflow>,
) -> Result<Vec<String>, DbError> {
    if workflows.is_empty() {
        return Ok(Vec::new());
    }
    cache.call(move |conn| {
        let tx = conn.transaction()?;
        let mut changed = Vec::new();
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO actions_workflow
                     (repo, id, node_id, name, path, state, dispatchable, html_url, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT (repo, id) DO UPDATE SET
                     node_id = excluded.node_id,
                     name = excluded.name,
                     path = excluded.path,
                     state = excluded.state,
                     dispatchable = excluded.dispatchable,
                     html_url = excluded.html_url,
                     updated_at = excluded.updated_at
                 WHERE excluded.updated_at > actions_workflow.updated_at
                    OR excluded.name != actions_workflow.name
                    OR excluded.state != actions_workflow.state
                    OR excluded.dispatchable != actions_workflow.dispatchable",
            )?;
            for w in workflows {
                let repo_str = w.repo.full_name();
                let id_i64 = i64::try_from(w.id).unwrap_or(i64::MAX);
                let rows = stmt.execute(params![
                    repo_str,
                    id_i64,
                    w.node_id,
                    w.name,
                    w.path,
                    w.state.as_str(),
                    i64::from(w.dispatchable),
                    w.html_url,
                    w.updated_at,
                ])?;
                if rows > 0 {
                    changed.push(format!("{repo_str}:{}", w.id));
                }
            }
        }
        tx.commit()?;
        Ok(changed)
    })
}

/// Marks a workflow's `dispatchable` flag in `cache.db` after inspecting its YAML.
pub(crate) fn set_workflow_dispatchable(
    cache: &Writer,
    repo: RepoRef,
    workflow_id: u64,
    dispatchable: bool,
) -> Result<bool, DbError> {
    cache.call(move |conn| {
        let rows = conn.execute(
            "UPDATE actions_workflow
             SET dispatchable = ?1
             WHERE repo = ?2 AND id = ?3 AND dispatchable != ?1",
            params![
                i64::from(dispatchable),
                repo.full_name(),
                i64::try_from(workflow_id).unwrap_or(i64::MAX),
            ],
        )?;
        Ok(rows > 0)
    })
}

/// Applies workflow runs to `cache.db`, comparing `attempt` first and then `updated_at` within
/// an attempt. Updates `last_transition_at`, `last_active_observed_at`, and emits or clears
/// `actions_run_transition` rows for M8 Inbox.
///
/// `observed_at` is the injected clock time of this fresh read. A run in `stuck_deferred` is
/// not called stuck on this read: its jobs were not read, so step progress is unknown.
pub(crate) fn upsert_runs(
    cache: &Writer,
    runs: Vec<WorkflowRun>,
    observed_at: Timestamp,
    stuck_deferred: HashSet<u64>,
) -> Result<(Vec<String>, Vec<String>), DbError> {
    if runs.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    cache.call(move |conn| {
        let tx = conn.transaction()?;
        let mut changed_runs = Vec::new();
        let mut changed_transitions = Vec::new();

        for mut incoming in runs {
            let repo_str = incoming.repo.full_name();
            let id_i64 = i64::try_from(incoming.id).unwrap_or(i64::MAX);
            let existing = load_run_tx(&tx, &repo_str, id_i64)?;

            let mut should_write = false;
            let mut transitioned = false;
            // Only `last_active_observed_at` moves: an unchanged active run seen again.
            let mut observed_only = false;

            match existing {
                None => {
                    should_write = true;
                    transitioned = true;
                    if incoming.last_transition_at == 0 {
                        incoming.last_transition_at = observed_at.0;
                    }
                    incoming.last_active_observed_at =
                        incoming.status.is_active().then_some(observed_at.0);
                }
                Some(prev) => {
                    // Compare attempt first, then freshness within an attempt.
                    if incoming.attempt < prev.attempt {
                        continue;
                    }
                    if incoming.attempt > prev.attempt {
                        should_write = true;
                        transitioned = true;
                        incoming.last_transition_at = observed_at.0;
                        incoming.last_active_observed_at =
                            incoming.status.is_active().then_some(observed_at.0);
                    } else {
                        // Same attempt: reject strictly older snapshots.
                        if !prev.updated_at.is_empty()
                            && !incoming.updated_at.is_empty()
                            && incoming.updated_at < prev.updated_at
                        {
                            continue;
                        }
                        let status_changed = incoming.status != prev.status
                            || incoming.conclusion != prev.conclusion;
                        let metadata_changed = incoming.updated_at > prev.updated_at
                            || incoming.name != prev.name
                            || incoming.workflow_name != prev.workflow_name
                            || incoming.head_sha != prev.head_sha
                            || incoming.head_branch != prev.head_branch;

                        if status_changed {
                            transitioned = true;
                            incoming.last_transition_at = observed_at.0;
                        } else {
                            incoming.last_transition_at = prev.last_transition_at;
                        }

                        if incoming.status.is_active() {
                            incoming.last_active_observed_at = Some(observed_at.0);
                        } else {
                            incoming.last_active_observed_at = prev.last_active_observed_at;
                        }

                        if status_changed || metadata_changed {
                            should_write = true;
                        } else if incoming.status.is_active() {
                            observed_only = true;
                        }
                    }
                }
            }

            if observed_only {
                // Nothing the UI shows changed: keep the fresh observation for the stuck check
                // without reporting the run, so a steady active run costs no IPC fetch.
                tx.execute(
                    "UPDATE actions_run SET last_active_observed_at = ?1
                     WHERE repo = ?2 AND id = ?3",
                    params![incoming.last_active_observed_at, repo_str, id_i64],
                )?;
                evaluate_run_transitions_tx(
                    &tx,
                    &incoming,
                    observed_at,
                    transitioned,
                    stuck_deferred.contains(&incoming.id),
                    &mut changed_transitions,
                )?;
                continue;
            }
            if !should_write {
                continue;
            }

            tx.execute(
                "INSERT INTO actions_run
                     (repo, id, node_id, workflow_id, workflow_name, name, run_number, attempt,
                      status, conclusion, head_sha, head_branch, event, actor_login,
                      actor_avatar_url, html_url, created_at, started_at, updated_at,
                      completed_at, last_transition_at, last_active_observed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                         ?17, ?18, ?19, ?20, ?21, ?22)
                 ON CONFLICT (repo, id) DO UPDATE SET
                     node_id = excluded.node_id,
                     workflow_id = excluded.workflow_id,
                     workflow_name = excluded.workflow_name,
                     name = excluded.name,
                     run_number = excluded.run_number,
                     attempt = excluded.attempt,
                     status = excluded.status,
                     conclusion = excluded.conclusion,
                     head_sha = excluded.head_sha,
                     head_branch = excluded.head_branch,
                     event = excluded.event,
                     actor_login = excluded.actor_login,
                     actor_avatar_url = excluded.actor_avatar_url,
                     html_url = excluded.html_url,
                     created_at = excluded.created_at,
                     started_at = excluded.started_at,
                     updated_at = excluded.updated_at,
                     completed_at = excluded.completed_at,
                     last_transition_at = excluded.last_transition_at,
                     last_active_observed_at = excluded.last_active_observed_at",
                params![
                    repo_str,
                    id_i64,
                    incoming.node_id,
                    i64::try_from(incoming.workflow_id).unwrap_or(i64::MAX),
                    incoming.workflow_name,
                    incoming.name,
                    i64::try_from(incoming.run_number).unwrap_or(i64::MAX),
                    i64::from(incoming.attempt),
                    incoming.status.as_str(),
                    incoming.conclusion.map(RunConclusion::as_str),
                    incoming.head_sha,
                    incoming.head_branch,
                    incoming.event,
                    incoming.actor_login,
                    incoming.actor_avatar_url,
                    incoming.html_url,
                    incoming.created_at,
                    incoming.started_at,
                    incoming.updated_at,
                    incoming.completed_at,
                    incoming.last_transition_at,
                    incoming.last_active_observed_at,
                ],
            )?;
            changed_runs.push(incoming.key());

            // Evaluate failed and stuck transitions on this fresh observation.
            evaluate_run_transitions_tx(
                &tx,
                &incoming,
                observed_at,
                transitioned,
                stuck_deferred.contains(&incoming.id),
                &mut changed_transitions,
            )?;
        }

        tx.commit()?;
        Ok((changed_runs, changed_transitions))
    })
}

/// Evaluates failure and stuck transitions for a run on a fresh observation.
///
/// - Failure: emitted once per `(run_id, attempt)` when conclusion is a failure.
/// - Stuck: requires a fresh active observation (`last_active_observed_at == Some(observed_at.0)`)
///   and `observed_at.0 - last_transition_at >= STUCK_RUN_THRESHOLD_MS`.
/// - Not stuck while `stuck_deferred`: the jobs were not read, so step progress is unknown.
/// - Cleared on progress (`transitioned`) or completion (`!status.is_active()`).
fn evaluate_run_transitions_tx(
    tx: &Connection,
    run: &WorkflowRun,
    observed_at: Timestamp,
    transitioned: bool,
    stuck_deferred: bool,
    changed_transitions: &mut Vec<String>,
) -> Result<(), rusqlite::Error> {
    let stuck_key =
        RunTransition::key_for(&run.repo, run.id, run.attempt, RunTransitionKind::Stuck);

    if run.status.is_completed() {
        // Clear any stuck transition for this run (including earlier attempts), and report
        // each one cleared by its own key: an attempt-1 stuck alert retires when attempt 2
        // completes.
        let mut stmt = tx.prepare(
            "UPDATE actions_run_transition
             SET active = 0
             WHERE repo = ?1 AND run_id = ?2 AND kind = 'stuck' AND active != 0
             RETURNING key",
        )?;
        let cleared = stmt
            .query_map(
                params![
                    run.repo.full_name(),
                    i64::try_from(run.id).unwrap_or(i64::MAX),
                ],
                |r| r.get::<_, String>(0),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        changed_transitions.extend(cleared);

        if run.conclusion.is_some_and(RunConclusion::is_failure) {
            // A run is failed when GitHub finished it, not when pard first saw it: a fresh
            // cache reads weeks of old failures at once, and stamping them with `observed_at`
            // would bring each one to the top of the Inbox as "just now".
            let failed_at = run
                .completed_at
                .as_deref()
                .and_then(Timestamp::from_iso)
                .or_else(|| Timestamp::from_iso(&run.updated_at))
                .map_or(observed_at.0, |at| at.0);
            let failed_key =
                RunTransition::key_for(&run.repo, run.id, run.attempt, RunTransitionKind::Failed);
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO actions_run_transition
                     (key, repo, run_id, workflow_id, workflow_name, run_name, attempt, kind,
                      occurred_at, active, head_sha, head_branch)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'failed', ?8, 1, ?9, ?10)",
                params![
                    failed_key,
                    run.repo.full_name(),
                    i64::try_from(run.id).unwrap_or(i64::MAX),
                    i64::try_from(run.workflow_id).unwrap_or(i64::MAX),
                    run.workflow_name,
                    run.name,
                    i64::from(run.attempt),
                    failed_at,
                    run.head_sha,
                    run.head_branch,
                ],
            )?;
            if inserted > 0 {
                changed_transitions.push(failed_key);
            }
        }
        return Ok(());
    }

    if run.status.is_active() {
        if transitioned {
            let cleared = tx.execute(
                "UPDATE actions_run_transition
                 SET active = 0
                 WHERE key = ?1 AND active != 0",
                params![stuck_key],
            )?;
            if cleared > 0 {
                changed_transitions.push(stuck_key.clone());
            }
        }

        let fresh_active = run.last_active_observed_at == Some(observed_at.0);
        let elapsed_since_transition = observed_at.0.saturating_sub(run.last_transition_at);
        if fresh_active && !stuck_deferred && elapsed_since_transition >= STUCK_RUN_THRESHOLD_MS {
            let rows = tx.execute(
                "INSERT INTO actions_run_transition
                     (key, repo, run_id, workflow_id, workflow_name, run_name, attempt, kind,
                      occurred_at, active, head_sha, head_branch)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'stuck', ?8, 1, ?9, ?10)
                 ON CONFLICT (key) DO UPDATE SET
                     active = 1,
                     occurred_at = excluded.occurred_at
                 WHERE actions_run_transition.active = 0",
                params![
                    stuck_key,
                    run.repo.full_name(),
                    i64::try_from(run.id).unwrap_or(i64::MAX),
                    i64::try_from(run.workflow_id).unwrap_or(i64::MAX),
                    run.workflow_name,
                    run.name,
                    i64::from(run.attempt),
                    observed_at.0,
                    run.head_sha,
                    run.head_branch,
                ],
            )?;
            if rows > 0 {
                changed_transitions.push(stuck_key);
            }
        }
    }

    Ok(())
}

/// Upserts attempt-scoped jobs for a run. Late jobs for an earlier attempt remain attached to
/// that attempt and never overwrite the current attempt's jobs.
///
/// A job or step status change against the cached jobs of the current active attempt is a
/// transition at `observed_at`. A job or step that started or finished after the run's last
/// transition is one at that time (never later than `observed_at`), which covers jobs read for
/// the first time. Either advances the run's `last_transition_at` and clears an active stuck
/// condition. Records `jobs_read_at` for the run's current attempt, even with no jobs.
pub(crate) fn upsert_jobs(
    cache: &Writer,
    repo: RepoRef,
    run_id: u64,
    attempt: u32,
    jobs: Vec<WorkflowJob>,
    observed_at: Timestamp,
) -> Result<(bool, Vec<String>), DbError> {
    cache.call(move |conn| {
        let tx = conn.transaction()?;
        let repo_str = repo.full_name();
        let run_id_i64 = i64::try_from(run_id).unwrap_or(i64::MAX);
        let attempt_i64 = i64::from(attempt);
        let mut any_changed = false;
        let mut step_or_job_progressed = false;
        let latest_step_at = jobs
            .iter()
            .filter(|job| job.run_attempt == attempt)
            .flat_map(|job| {
                let job_times = [&job.started_at, &job.completed_at];
                let step_times = job
                    .steps
                    .iter()
                    .flat_map(|step| [&step.started_at, &step.completed_at]);
                job_times.into_iter().chain(step_times)
            })
            .filter_map(|at| at.as_deref().and_then(Timestamp::from_iso))
            .map(|at| at.0.min(observed_at.0))
            .max();

        for job in jobs {
            let job_id_i64 = i64::try_from(job.id).unwrap_or(i64::MAX);
            let job_attempt = i64::from(job.run_attempt);
            let steps_json = serde_json::to_string(&job.steps)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;

            let prev: Option<(String, Option<String>, String)> = tx
                .query_row(
                    "SELECT status, conclusion, steps FROM actions_job
                     WHERE repo = ?1 AND run_id = ?2 AND run_attempt = ?3 AND id = ?4",
                    params![repo_str, run_id_i64, job_attempt, job_id_i64],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;

            let changed = match &prev {
                None => true,
                Some((s, c, st)) => {
                    s != job.status.as_str()
                        || c.as_deref() != job.conclusion.map(RunConclusion::as_str)
                        || st != &steps_json
                }
            };
            if changed {
                any_changed = true;
                if prev.is_some() && job_attempt == attempt_i64 {
                    step_or_job_progressed = true;
                }
                tx.execute(
                    "INSERT INTO actions_job
                         (repo, run_id, run_attempt, id, name, status, conclusion,
                          started_at, completed_at, html_url, steps)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT (repo, run_id, run_attempt, id) DO UPDATE SET
                         name = excluded.name,
                         status = excluded.status,
                         conclusion = excluded.conclusion,
                         started_at = excluded.started_at,
                         completed_at = excluded.completed_at,
                         html_url = excluded.html_url,
                         steps = excluded.steps",
                    params![
                        repo_str,
                        run_id_i64,
                        job_attempt,
                        job_id_i64,
                        job.name,
                        job.status.as_str(),
                        job.conclusion.map(RunConclusion::as_str),
                        job.started_at,
                        job.completed_at,
                        job.html_url,
                        steps_json,
                    ],
                )?;
            }
        }

        let mut changed_transitions = Vec::new();
        tx.execute(
            "UPDATE actions_run SET jobs_read_at = ?1
             WHERE repo = ?2 AND id = ?3 AND attempt = ?4",
            params![observed_at.0, repo_str, run_id_i64, attempt_i64],
        )?;
        let progressed_at = if step_or_job_progressed {
            Some(observed_at.0)
        } else {
            latest_step_at
        };
        if let Some(progressed_at) = progressed_at
            && let Some(run) = load_run_tx(&tx, &repo_str, run_id_i64)?
            && run.attempt == attempt
            && run.status.is_active()
            && progressed_at > run.last_transition_at
        {
            tx.execute(
                "UPDATE actions_run
                 SET last_transition_at = ?1
                 WHERE repo = ?2 AND id = ?3 AND attempt = ?4",
                params![progressed_at, repo_str, run_id_i64, attempt_i64],
            )?;
            let stuck_key =
                RunTransition::key_for(&repo, run_id, attempt, RunTransitionKind::Stuck);
            let cleared = tx.execute(
                "UPDATE actions_run_transition
                 SET active = 0
                 WHERE key = ?1 AND active != 0",
                params![stuck_key],
            )?;
            if cleared > 0 {
                changed_transitions.push(stuck_key);
            }
        }

        tx.commit()?;
        Ok((any_changed, changed_transitions))
    })
}

/// Lists all cached workflows for the chosen repositories.
pub(crate) fn read_workflows(
    cache_reader: &Reader,
    repos: &[RepoRef],
) -> Result<Vec<Workflow>, DbError> {
    if repos.is_empty() {
        return Ok(Vec::new());
    }
    let repo_names: Vec<String> = repos.iter().map(RepoRef::full_name).collect();
    cache_reader.call(move |conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT repo, id, node_id, name, path, state, dispatchable, html_url, updated_at
             FROM actions_workflow
             ORDER BY repo ASC, name ASC, id ASC",
        )?;
        let rows = stmt.query_map([], row_to_workflow)?;
        let mut out = Vec::new();
        for row in rows {
            let wf = row?;
            if repo_names.contains(&wf.repo.full_name()) {
                out.push(wf);
            }
        }
        Ok(out)
    })
}

/// Reads a single cached workflow by `(repo, workflow_id)`.
pub(crate) fn read_workflow(
    cache_reader: &Reader,
    repo: &RepoRef,
    workflow_id: u64,
) -> Result<Option<Workflow>, DbError> {
    let repo_str = repo.full_name();
    let id_i64 = i64::try_from(workflow_id).unwrap_or(i64::MAX);
    cache_reader.call(move |conn| {
        conn.query_row(
            "SELECT repo, id, node_id, name, path, state, dispatchable, html_url, updated_at
             FROM actions_workflow
             WHERE repo = ?1 AND id = ?2",
            params![repo_str, id_i64],
            row_to_workflow,
        )
        .optional()
    })
}

/// Lists cached runs for the chosen repositories (newest first).
pub(crate) fn read_runs(
    cache_reader: &Reader,
    repos: &[RepoRef],
) -> Result<Vec<WorkflowRun>, DbError> {
    if repos.is_empty() {
        return Ok(Vec::new());
    }
    let repo_names: Vec<String> = repos.iter().map(RepoRef::full_name).collect();
    cache_reader.call(move |conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT repo, id, node_id, workflow_id, workflow_name, name, run_number, attempt,
                    status, conclusion, head_sha, head_branch, event, actor_login,
                    actor_avatar_url, html_url, created_at, started_at, updated_at,
                    completed_at, last_transition_at, last_active_observed_at
             FROM actions_run
             ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], row_to_run)?;
        let mut out = Vec::new();
        for row in rows {
            let run = row?;
            if repo_names.contains(&run.repo.full_name()) {
                out.push(run);
            }
        }
        Ok(out)
    })
}

/// Reads a single cached run by `(repo, run_id)`.
pub(crate) fn read_run(
    cache_reader: &Reader,
    repo: &RepoRef,
    run_id: u64,
) -> Result<Option<WorkflowRun>, DbError> {
    let repo_str = repo.full_name();
    let id_i64 = i64::try_from(run_id).unwrap_or(i64::MAX);
    cache_reader.call(move |conn| load_run_tx(conn, &repo_str, id_i64))
}

/// Returns IDs of all cached runs currently considered active for `repo`.
pub(crate) fn read_active_run_ids(
    cache_reader: &Reader,
    repo: &RepoRef,
) -> Result<Vec<u64>, DbError> {
    let repo_str = repo.full_name();
    cache_reader.call(move |conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT id FROM actions_run
             WHERE repo = ?1 AND status IN ('queued', 'in_progress', 'waiting', 'requested', 'pending')",
        )?;
        let rows = stmt.query_map(params![repo_str], |r| r.get::<_, i64>(0))?;
        let mut out = Vec::new();
        for row in rows {
            if let Ok(id) = u64::try_from(row?) {
                out.push(id);
            }
        }
        Ok(out)
    })
}

/// What the Runs Reader needs to decide whether a cached active run's jobs are read for step
/// progress before it can be called stuck.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StuckWatch {
    pub run_id: u64,
    pub attempt: u32,
    pub status: RunStatus,
    pub last_transition_at: i64,
    pub jobs_read_at: Option<i64>,
    pub stuck_active: bool,
}

/// The cached active runs of `repo` with their stuck bookkeeping.
pub(crate) fn read_stuck_watch(
    cache_reader: &Reader,
    repo: &RepoRef,
) -> Result<Vec<StuckWatch>, DbError> {
    let repo_str = repo.full_name();
    cache_reader.call(move |conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT r.id, r.attempt, r.status, r.last_transition_at, r.jobs_read_at,
                    EXISTS (SELECT 1 FROM actions_run_transition t
                            WHERE t.repo = r.repo AND t.run_id = r.id AND t.attempt = r.attempt
                              AND t.kind = 'stuck' AND t.active != 0)
             FROM actions_run r
             WHERE r.repo = ?1
               AND r.status IN ('queued', 'in_progress', 'waiting', 'requested', 'pending')",
        )?;
        let rows = stmt.query_map(params![repo_str], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, bool>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, attempt, status, last_transition_at, jobs_read_at, stuck_active) = row?;
            let (Ok(run_id), Ok(attempt)) = (u64::try_from(id), u32::try_from(attempt)) else {
                continue;
            };
            out.push(StuckWatch {
                run_id,
                attempt,
                status: RunStatus::parse(&status),
                last_transition_at,
                jobs_read_at,
                stuck_active,
            });
        }
        Ok(out)
    })
}

/// Reads cached jobs for a specific `(repo, run_id, attempt)` ordered by job ID.
pub(crate) fn read_jobs(
    cache_reader: &Reader,
    repo: &RepoRef,
    run_id: u64,
    attempt: u32,
) -> Result<Vec<WorkflowJob>, DbError> {
    let repo_str = repo.full_name();
    let run_id_i64 = i64::try_from(run_id).unwrap_or(i64::MAX);
    let attempt_i64 = i64::from(attempt);
    cache_reader.call(move |conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT repo, run_id, run_attempt, id, name, status, conclusion,
                    started_at, completed_at, html_url, steps
             FROM actions_job
             WHERE repo = ?1 AND run_id = ?2 AND run_attempt = ?3
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![repo_str, run_id_i64, attempt_i64], row_to_job)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    })
}

/// Reads a single cached job by `(repo, run_id, attempt, job_id)`.
pub(crate) fn read_job(
    cache_reader: &Reader,
    repo: &RepoRef,
    run_id: u64,
    attempt: u32,
    job_id: u64,
) -> Result<Option<WorkflowJob>, DbError> {
    let repo_str = repo.full_name();
    let run_id_i64 = i64::try_from(run_id).unwrap_or(i64::MAX);
    let attempt_i64 = i64::from(attempt);
    let job_id_i64 = i64::try_from(job_id).unwrap_or(i64::MAX);
    cache_reader.call(move |conn| {
        conn.query_row(
            "SELECT repo, run_id, run_attempt, id, name, status, conclusion,
                    started_at, completed_at, html_url, steps
             FROM actions_job
             WHERE repo = ?1 AND run_id = ?2 AND run_attempt = ?3 AND id = ?4",
            params![repo_str, run_id_i64, attempt_i64, job_id_i64],
            row_to_job,
        )
        .optional()
    })
}

/// Finds a cached job by its own identity, whatever attempt it belongs to. GitHub gives each
/// attempt's jobs new IDs, so the job ID names its attempt: M7 knows a check's run and job but
/// not the attempt (`M7ActionsBridge::lookup_job`).
pub(crate) fn find_job(
    conn: &Connection,
    repo: &RepoRef,
    run_id: u64,
    job_id: u64,
) -> Result<Option<WorkflowJob>, rusqlite::Error> {
    conn.query_row(
        "SELECT repo, run_id, run_attempt, id, name, status, conclusion,
                started_at, completed_at, html_url, steps
         FROM actions_job
         WHERE repo = ?1 AND run_id = ?2 AND id = ?3
         ORDER BY run_attempt DESC LIMIT 1",
        params![
            repo.full_name(),
            i64::try_from(run_id).unwrap_or(i64::MAX),
            i64::try_from(job_id).unwrap_or(i64::MAX)
        ],
        row_to_job,
    )
    .optional()
}

/// Reads all run transitions (failed / stuck) for the chosen repositories, newest first.
pub(crate) fn read_run_transitions(
    cache_reader: &Reader,
    repos: &[RepoRef],
) -> Result<Vec<RunTransition>, DbError> {
    if repos.is_empty() {
        return Ok(Vec::new());
    }
    let repo_names: Vec<String> = repos.iter().map(RepoRef::full_name).collect();
    cache_reader.call(move |conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT key, repo, run_id, workflow_id, workflow_name, run_name, attempt,
                    kind, occurred_at, active, head_sha, head_branch
             FROM actions_run_transition
             ORDER BY occurred_at DESC, key ASC",
        )?;
        let rows = stmt.query_map([], row_to_transition)?;
        let mut out = Vec::new();
        for row in rows {
            let t = row?;
            if repo_names.contains(&t.repo.full_name()) {
                out.push(t);
            }
        }
        Ok(out)
    })
}

fn command_state_sql(state: &ActionsCommandState) -> (&'static str, Option<String>) {
    match state {
        ActionsCommandState::Pending => ("pending", None),
        ActionsCommandState::Accepted => ("accepted", None),
        ActionsCommandState::Rejected { reason } => ("rejected", Some(reason.clone())),
        ActionsCommandState::Unknown { reason } => ("unknown", Some(reason.clone())),
    }
}

fn insert_command_status_tx(
    conn: &Connection,
    status: &ActionsCommandStatus,
) -> Result<(), rusqlite::Error> {
    let (state_str, reason) = command_state_sql(&status.state);
    conn.execute(
        "INSERT INTO actions_command_status
             (action_id, repo, workflow_id, run_id, attempt, kind, state, reason, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (action_id) DO UPDATE SET
             state = excluded.state,
             reason = excluded.reason,
             updated_at = excluded.updated_at",
        params![
            status.action_id,
            status.repo.full_name(),
            status
                .workflow_id
                .map(|v| i64::try_from(v).unwrap_or(i64::MAX)),
            status.run_id.map(|v| i64::try_from(v).unwrap_or(i64::MAX)),
            status.attempt.map(i64::from),
            status.kind.as_str(),
            state_str,
            reason,
            status.updated_at,
        ],
    )?;
    Ok(())
}

fn update_command_state_tx(
    conn: &Connection,
    action_id: i64,
    new_state: &ActionsCommandState,
    updated_at: Option<Timestamp>,
) -> Result<(), rusqlite::Error> {
    let (state_str, reason) = command_state_sql(new_state);
    conn.execute(
        "UPDATE actions_command_status
         SET state = ?1, reason = ?2, updated_at = COALESCE(?3, updated_at)
         WHERE action_id = ?4",
        params![state_str, reason, updated_at.map(|t| t.0), action_id],
    )?;
    Ok(())
}

/// Queues an Actions command and records its `pending` status in one `state.db` transaction, so
/// a crash never leaves a queued command without a status or a status without its command.
/// `status.action_id` is replaced by the new queue entry's id.
pub(crate) fn enqueue_command(
    state: &Writer,
    payload: String,
    mut status: ActionsCommandStatus,
) -> Result<MutationId, DbError> {
    write_queue::enqueue_and(state, payload, move |tx| {
        status.action_id = tx.last_insert_rowid();
        insert_command_status_tx(tx, &status)
    })
}

/// What happens to a command's `write_queue` entry when its outcome is settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QueueSettle {
    /// The entry leaves the queue (accepted, or its outcome is unknown and never replayed).
    Remove,
    /// The entry stays as `rejected` with the reason, for the UI.
    Reject,
}

/// Settles an Actions command: its `write_queue` entry and its `actions_command_status` change
/// in one `state.db` transaction, so the two never disagree after a crash. `updated_at` of
/// `None` keeps the status's time (a crash found on open, before the clock is at hand).
pub(crate) fn settle_command(
    state: &Writer,
    id: MutationId,
    queue: QueueSettle,
    new_state: ActionsCommandState,
    updated_at: Option<Timestamp>,
) -> Result<(), DbError> {
    state.call(move |conn| {
        let tx = conn.transaction()?;
        match queue {
            // The queue's own `remove`, inside this transaction.
            QueueSettle::Remove => {
                tx.execute("DELETE FROM write_queue WHERE id = ?1", [id.0])?;
            }
            QueueSettle::Reject => {
                let reason = match &new_state {
                    ActionsCommandState::Rejected { reason }
                    | ActionsCommandState::Unknown { reason } => reason.clone(),
                    ActionsCommandState::Pending | ActionsCommandState::Accepted => String::new(),
                };
                tx.execute(
                    "UPDATE write_queue SET state = 'rejected', error = ?2 WHERE id = ?1",
                    params![id.0, reason],
                )?;
            }
        }
        update_command_state_tx(&tx, id.0, &new_state, updated_at)?;
        tx.commit()
    })
}

/// Lists persisted Actions command statuses from `state.db`, newest first.
pub(crate) fn read_command_statuses(state: &Writer) -> Result<Vec<ActionsCommandStatus>, DbError> {
    state.call(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT action_id, repo, workflow_id, run_id, attempt, kind, state, reason, updated_at
             FROM actions_command_status
             ORDER BY updated_at DESC, action_id DESC
             LIMIT 100",
        )?;
        let rows = stmt.query_map([], |r| {
            let repo_str: String = r.get(1)?;
            let repo = parse_repo(&repo_str).ok_or_else(|| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    format!("invalid repo '{repo_str}'").into(),
                )
            })?;
            let state_str: String = r.get(6)?;
            let reason: Option<String> = r.get(7)?;
            let state = match state_str.as_str() {
                "accepted" => ActionsCommandState::Accepted,
                "rejected" => ActionsCommandState::Rejected {
                    reason: reason.unwrap_or_default(),
                },
                "unknown" => ActionsCommandState::Unknown {
                    reason: reason.unwrap_or_default(),
                },
                _ => ActionsCommandState::Pending,
            };
            Ok(ActionsCommandStatus {
                action_id: r.get(0)?,
                repo,
                workflow_id: r
                    .get::<_, Option<i64>>(2)?
                    .and_then(|v| u64::try_from(v).ok()),
                run_id: r
                    .get::<_, Option<i64>>(3)?
                    .and_then(|v| u64::try_from(v).ok()),
                attempt: r
                    .get::<_, Option<i64>>(4)?
                    .and_then(|v| u32::try_from(v).ok()),
                kind: ActionsCommandKind::parse(&r.get::<_, String>(5)?),
                state,
                updated_at: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    })
}

fn parse_repo(full_name: &str) -> Option<RepoRef> {
    let (owner, name) = full_name.split_once('/')?;
    if owner.is_empty() || name.is_empty() {
        return None;
    }
    Some(RepoRef::new(owner, name))
}

fn load_run_tx(
    conn: &Connection,
    repo: &str,
    run_id: i64,
) -> Result<Option<WorkflowRun>, rusqlite::Error> {
    conn.query_row(
        "SELECT repo, id, node_id, workflow_id, workflow_name, name, run_number, attempt,
                status, conclusion, head_sha, head_branch, event, actor_login,
                actor_avatar_url, html_url, created_at, started_at, updated_at,
                completed_at, last_transition_at, last_active_observed_at
         FROM actions_run
         WHERE repo = ?1 AND id = ?2",
        params![repo, run_id],
        row_to_run,
    )
    .optional()
}

fn row_to_workflow(r: &rusqlite::Row<'_>) -> Result<Workflow, rusqlite::Error> {
    let repo_str: String = r.get(0)?;
    let repo = parse_repo(&repo_str).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("invalid repo '{repo_str}'").into(),
        )
    })?;
    Ok(Workflow {
        repo,
        id: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
        node_id: r.get(2)?,
        name: r.get(3)?,
        path: r.get(4)?,
        state: WorkflowState::parse(&r.get::<_, String>(5)?),
        dispatchable: r.get::<_, i64>(6)? != 0,
        html_url: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

fn row_to_run(r: &rusqlite::Row<'_>) -> Result<WorkflowRun, rusqlite::Error> {
    let repo_str: String = r.get(0)?;
    let repo = parse_repo(&repo_str).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("invalid repo '{repo_str}'").into(),
        )
    })?;
    let conclusion_str: Option<String> = r.get(9)?;
    Ok(WorkflowRun {
        repo,
        id: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
        node_id: r.get(2)?,
        workflow_id: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
        workflow_name: r.get(4)?,
        name: r.get(5)?,
        run_number: u64::try_from(r.get::<_, i64>(6)?).unwrap_or(0),
        attempt: u32::try_from(r.get::<_, i64>(7)?).unwrap_or(1),
        status: RunStatus::parse(&r.get::<_, String>(8)?),
        conclusion: conclusion_str.as_deref().map(RunConclusion::parse),
        head_sha: r.get(10)?,
        head_branch: r.get(11)?,
        event: r.get(12)?,
        actor_login: r.get(13)?,
        actor_avatar_url: r.get(14)?,
        html_url: r.get(15)?,
        created_at: r.get(16)?,
        started_at: r.get(17)?,
        updated_at: r.get(18)?,
        completed_at: r.get(19)?,
        last_transition_at: r.get(20)?,
        last_active_observed_at: r.get(21)?,
    })
}

fn row_to_job(r: &rusqlite::Row<'_>) -> Result<WorkflowJob, rusqlite::Error> {
    let repo_str: String = r.get(0)?;
    let repo = parse_repo(&repo_str).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("invalid repo '{repo_str}'").into(),
        )
    })?;
    let conclusion_str: Option<String> = r.get(6)?;
    let steps_json: String = r.get(10)?;
    let steps: Vec<JobStep> = serde_json::from_str(&steps_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(10, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(WorkflowJob {
        repo,
        run_id: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
        run_attempt: u32::try_from(r.get::<_, i64>(2)?).unwrap_or(1),
        id: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
        name: r.get(4)?,
        status: RunStatus::parse(&r.get::<_, String>(5)?),
        conclusion: conclusion_str.as_deref().map(RunConclusion::parse),
        started_at: r.get(7)?,
        completed_at: r.get(8)?,
        html_url: r.get(9)?,
        steps,
    })
}

fn row_to_transition(r: &rusqlite::Row<'_>) -> Result<RunTransition, rusqlite::Error> {
    let repo_str: String = r.get(1)?;
    let repo = parse_repo(&repo_str).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            1,
            rusqlite::types::Type::Text,
            format!("invalid repo '{repo_str}'").into(),
        )
    })?;
    Ok(RunTransition {
        key: r.get(0)?,
        repo,
        run_id: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
        workflow_id: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
        workflow_name: r.get(4)?,
        run_name: r.get(5)?,
        attempt: u32::try_from(r.get::<_, i64>(6)?).unwrap_or(1),
        kind: RunTransitionKind::parse(&r.get::<_, String>(7)?),
        occurred_at: r.get(8)?,
        active: r.get::<_, i64>(9)? != 0,
        head_sha: r.get(10)?,
        head_branch: r.get(11)?,
    })
}
