//! Actions Readers and on-demand detail fetcher (milestone 9).
//!
//! - Workflows Reader: `GET /actions/workflows` with `If-None-Match` (ETag).
//! - Runs Reader:
//!   1. Probes `GET /actions/runs` (page 1) with ETag (`304` = 0 cost).
//!   2. Probes `status=in_progress` and `status=queued` across pages with per-status ETags
//!      (`304` = 0 cost when unchanged; catches older re-runs that a creation-time cutoff misses).
//!   3. Follows any previously known active run ID that left the active list via `GET /actions/runs/{id}`
//!      until it reaches a terminal state.
//! - On-demand detail execution (called inside `Engine::advance`):
//!   - Jobs for a selected `(repo, run_id, attempt)`.
//!   - Bounded log tail for a selected `(repo, job_id, byte_limit)` (kept out of `Snapshot`).
//!   - Workflow dispatch YAML schema for a selected `(repo, workflow_id, git_ref)`.

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use super::dispatch::parse_workflow_dispatch_yaml;
use super::log_tail::fetch_job_log_tail;
use super::model::{
    ActionsRunDetail, DispatchSchemaDemand, LogTailDemand, LogTailState, ReadPhase,
    RunDetailDemand, STUCK_RUN_THRESHOLD_MS, WorkflowDispatchSchema, WorkflowJob, WorkflowRun,
};
use super::storage;
use crate::clock::Timestamp;
use crate::db::Storage;
use crate::github::{
    Conditional, Github, GithubError, RateResource, RunJobsQuery, Usage, WorkflowRunsQuery,
    WorkflowsQuery,
};
use crate::model::RepoRef;
use crate::replica::{self, Changed, Cursor};
use crate::sync::budget::{Holds, rate_limit_wait};
use crate::sync::{Fulfilled, OnPage, Read, SoFar, SyncError};

pub(crate) const READER_WORKFLOWS: &str = "actions_workflows";
pub(crate) const READER_RUNS: &str = "actions_runs";
pub(crate) const READER_RUNS_IN_PROGRESS: &str = "actions_runs_in_progress";
/// Every on-demand Actions read is REST: jobs, the log's redirect and the workflow file.
const SPENDS: [RateResource; 1] = [RateResource::Rest];

const READER_RUNS_QUEUED: &str = "actions_runs_queued";
/// One run attempt's jobs, scoped `owner/name:run_id:attempt`: its page-1 ETag.
pub(crate) const READER_RUN_JOBS: &str = "actions_run_jobs";

/// Maximum pages fetched in one runs list sweep.
const MAX_RUNS_PAGES: u32 = 3;

/// Most runs whose jobs one runs read reads to look for step progress. A run left over waits
/// for the next read before it can be called stuck.
pub(crate) const MAX_STUCK_JOB_READS: usize = 2;

/// How long a run already called stuck waits before its jobs are read again, times the
/// Budget's stretch.
pub(crate) const STUCK_JOBS_REREAD_MS: i64 = 5 * 60 * 1_000;

/// Most pages of jobs read for one run while looking for step progress.
const MAX_STUCK_JOB_PAGES: u32 = 3;

/// Reads a repository's Actions workflows with ETag.
pub(crate) async fn read_workflows(
    github: &dyn Github,
    storage: &Storage,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let scope_key = repo.full_name();
    let cursor = replica::load_cursor(&storage.cache, READER_WORKFLOWS, scope_key.clone())?;
    let mut usage = Usage::NONE;
    let mut so_far = SoFar::default();
    let mut page_num = 1u32;
    let mut first_etag: Option<String> = None;
    let mut all_workflows = Vec::new();

    loop {
        let etag = if page_num == 1 {
            cursor.etag.clone()
        } else {
            None
        };
        let answer = github
            .list_workflows(WorkflowsQuery {
                repo: repo.clone(),
                page: page_num,
                etag,
            })
            .await?;
        usage = usage.plus(answer.usage);
        match answer.value {
            Conditional::NotModified => {
                return Ok(Read {
                    changed: Changed::default(),
                    usage,
                });
            }
            Conditional::Modified { value, etag } => {
                if page_num == 1 {
                    first_etag = etag;
                }
                so_far.page(value.workflows.len(), None, value.has_next);
                on_page(so_far);
                all_workflows.extend(value.workflows);
                if !value.has_next {
                    break;
                }
                page_num += 1;
            }
        }
    }

    let changed_wf = storage::upsert_workflows(&storage.cache, all_workflows)?;
    // Keep the ETag only when every workflow fit on page 1 (so a change on page 2 can't hide
    // behind a page-1 304).
    replica::save_cursor(
        &storage.cache,
        READER_WORKFLOWS,
        scope_key,
        Cursor {
            since: None,
            etag: if page_num == 1 { first_etag } else { None },
            etag_page: None,
        },
    )?;

    let changed = Changed {
        actions_workflows: changed_wf,
        ..Changed::default()
    };
    Ok(Read { changed, usage })
}

/// Reads a repository's Actions runs with ETag, tracks active (`in_progress` + `queued`) runs
/// across pages (catching older re-runs), and follows previously known active run IDs to terminal.
pub(crate) async fn read_runs(
    github: &dyn Github,
    storage: &Storage,
    repo: &RepoRef,
    now: Timestamp,
    stretch: i64,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let scope_key = repo.full_name();
    let known_active_ids: HashSet<u64> = storage::read_active_run_ids(&storage.cache_reader, repo)?
        .into_iter()
        .collect();

    let mut usage = Usage::NONE;
    let mut so_far = SoFar::default();
    let mut collected: BTreeMap<u64, WorkflowRun> = BTreeMap::new();
    let mut observed_active_ids: HashSet<u64> = HashSet::new();

    // 1. Probe recent runs list with ETag (page 1, then additional pages up to MAX_RUNS_PAGES).
    let list_cursor = replica::load_cursor(&storage.cache, READER_RUNS, scope_key.clone())?;
    let mut page_num = 1u32;
    let mut first_etag: Option<String> = list_cursor.etag.clone();
    let mut list_modified = false;
    loop {
        let etag = if page_num == 1 {
            list_cursor.etag.clone()
        } else {
            None
        };
        let answer = github
            .list_workflow_runs(WorkflowRunsQuery {
                repo: repo.clone(),
                workflow_id: None,
                status: None,
                page: page_num,
                etag,
            })
            .await
            .map_err(|err| after_spending(err, usage))?;
        usage = usage.plus(answer.usage);
        match answer.value {
            Conditional::NotModified => {
                break;
            }
            Conditional::Modified { value, etag } => {
                list_modified = true;
                if page_num == 1 {
                    first_etag = etag;
                }
                so_far.page(value.runs.len(), None, value.has_next);
                on_page(so_far);
                for run in value.runs {
                    if run.status.is_active() {
                        observed_active_ids.insert(run.id);
                    }
                    merge_run(&mut collected, run);
                }
                if !value.has_next || page_num >= MAX_RUNS_PAGES {
                    break;
                }
                page_num += 1;
            }
        }
    }

    // The cached copies of the known active runs, which a `304` on their status list vouches for.
    let cached_active: Vec<WorkflowRun> = known_active_ids
        .iter()
        .filter_map(|id| {
            storage::read_run(&storage.cache_reader, repo, *id)
                .ok()
                .flatten()
        })
        .collect();

    // 2. Track active runs across pages (`in_progress` and `queued`) with per-status ETags.
    //    This catches older runs that reappeared as attempt 2+ and are beyond page 1.
    for (status, reader_name) in [
        ("in_progress", READER_RUNS_IN_PROGRESS),
        ("queued", READER_RUNS_QUEUED),
    ] {
        let active_cursor = replica::load_cursor(&storage.cache, reader_name, scope_key.clone())?;
        let mut p = 1u32;
        let mut status_etag = active_cursor.etag.clone();
        let mut status_modified = false;
        loop {
            let etag = if p == 1 {
                active_cursor.etag.clone()
            } else {
                None
            };
            let answer = github
                .list_workflow_runs(WorkflowRunsQuery {
                    repo: repo.clone(),
                    workflow_id: None,
                    status: Some(status.to_string()),
                    page: p,
                    etag,
                })
                .await
                .map_err(|err| after_spending(err, usage))?;
            usage = usage.plus(answer.usage);
            match answer.value {
                Conditional::NotModified => {
                    // Unchanged active set: previously known active runs of this status are
                    // still active, so record a fresh active observation for them from the
                    // cache instead of reading each one again.
                    for run in cached_active.iter().filter(|r| r.status.as_str() == status) {
                        if !collected.contains_key(&run.id) {
                            observed_active_ids.insert(run.id);
                            merge_run(&mut collected, run.clone());
                        }
                    }
                    break;
                }
                Conditional::Modified { value, etag } => {
                    status_modified = true;
                    if p == 1 {
                        // The ETag vouches for page 1 only: kept when every active run of
                        // this status is on it, so a run on page 2 never hides behind a 304.
                        status_etag = if value.has_next { None } else { etag };
                    }
                    for run in value.runs {
                        if run.status.is_active() {
                            observed_active_ids.insert(run.id);
                        }
                        merge_run(&mut collected, run);
                    }
                    if !value.has_next {
                        break;
                    }
                    p += 1;
                }
            }
        }
        if status_modified {
            replica::save_cursor(
                &storage.cache,
                reader_name,
                scope_key.clone(),
                Cursor {
                    since: None,
                    etag: status_etag,
                    etag_page: None,
                },
            )?;
        }
    }

    // 3. Follow known active IDs that were not returned in the active lists (or whose status
    //    may have reached terminal or stayed active across a 304).
    for run_id in known_active_ids {
        if !collected.contains_key(&run_id) {
            match github.get_workflow_run(repo.clone(), run_id).await {
                Ok(metered) => {
                    usage = usage.plus(metered.usage);
                    merge_run(&mut collected, metered.value);
                }
                Err(crate::github::GithubError::NotFound(_)) => {
                    // Run disappeared remotely; keep cached row readable.
                }
                Err(err) => return Err(after_spending(err, usage)),
            }
        }
    }

    // 4. A run that would now be stuck has its jobs read first: the run's status and
    //    `updated_at` do not show step progress, and the detail may never have been opened.
    let progress =
        read_jobs_of_stuck_candidates(github, storage, repo, &collected, now, stretch).await?;
    usage = usage.plus(progress.usage);

    let runs_vec: Vec<WorkflowRun> = collected.into_values().collect();
    let (mut changed_runs, mut changed_transitions) =
        storage::upsert_runs(&storage.cache, runs_vec, now, progress.deferred)?;
    changed_runs.extend(progress.changed_runs);
    changed_transitions.extend(progress.changed_transitions);

    if list_modified || list_cursor.etag.is_none() {
        replica::save_cursor(
            &storage.cache,
            READER_RUNS,
            scope_key,
            Cursor {
                since: None,
                etag: first_etag,
                etag_page: None,
            },
        )?;
    }

    let changed = Changed {
        actions_runs: changed_runs,
        actions_transitions: changed_transitions,
        ..Changed::default()
    };
    Ok(Read { changed, usage })
}

/// A request of the runs read failed: when earlier requests of this read already spent, the
/// error carries that spend (`SyncError::Partial`) so the Budget still counts it. Nothing was
/// applied and no cursor moved.
fn after_spending(err: crate::github::GithubError, usage: Usage) -> SyncError {
    if usage == Usage::NONE {
        return SyncError::Github(err);
    }
    SyncError::Partial(Box::new(crate::sync::PartialRead {
        error: SyncError::Github(err),
        read: Read {
            changed: Changed::default(),
            usage,
        },
        poll_interval_secs: None,
    }))
}

/// What reading the jobs of stuck candidates found.
#[derive(Debug, Default)]
struct StuckProgress {
    usage: Usage,
    /// Runs that would be stuck but whose jobs were not read on this read.
    deferred: HashSet<u64>,
    changed_runs: Vec<String>,
    changed_transitions: Vec<String>,
}

/// Reads the jobs of the runs that would be stuck now (30 minutes since their last observed
/// transition, same status and attempt), and of runs already stuck once their re-read is due,
/// so step progress made outside the run detail moves their last transition. At most
/// `MAX_STUCK_JOB_READS` runs per read, the oldest first; a run not yet stuck that is left over,
/// or whose jobs read failed, is deferred and not called stuck on this read.
async fn read_jobs_of_stuck_candidates(
    github: &dyn Github,
    storage: &Storage,
    repo: &RepoRef,
    collected: &BTreeMap<u64, WorkflowRun>,
    now: Timestamp,
    stretch: i64,
) -> Result<StuckProgress, SyncError> {
    let mut out = StuckProgress::default();
    let reread_ms = STUCK_JOBS_REREAD_MS.saturating_mul(stretch.max(1));
    let mut due: Vec<storage::StuckWatch> = storage::read_stuck_watch(&storage.cache_reader, repo)?
        .into_iter()
        .filter(|watch| {
            collected.get(&watch.run_id).is_some_and(|run| {
                run.status.is_active() && run.attempt == watch.attempt && run.status == watch.status
            })
        })
        .filter(|watch| now.0.saturating_sub(watch.last_transition_at) >= STUCK_RUN_THRESHOLD_MS)
        .filter(|watch| {
            !watch.stuck_active
                || watch
                    .jobs_read_at
                    .is_none_or(|at| now.0.saturating_sub(at) >= reread_ms)
        })
        .collect();
    // Runs about to be called stuck first, then the longest without a transition.
    due.sort_by_key(|watch| (watch.stuck_active, watch.last_transition_at, watch.run_id));

    for (index, watch) in due.into_iter().enumerate() {
        if index >= MAX_STUCK_JOB_READS {
            if !watch.stuck_active {
                out.deferred.insert(watch.run_id);
            }
            continue;
        }
        let (spent, read) = read_run_jobs(
            github,
            storage,
            repo,
            watch.run_id,
            watch.attempt,
            Some(MAX_STUCK_JOB_PAGES),
        )
        .await;
        out.usage = out.usage.plus(spent);
        let Ok(read) = read else {
            // A failed read proves nothing: the run waits for a later read.
            if !watch.stuck_active {
                out.deferred.insert(watch.run_id);
            }
            continue;
        };
        // A `304` vouches for the cached jobs: nothing moved, but the check still counts, so a
        // stuck run waits its next re-read instead of probing on every read.
        let (jobs, etag) = match read {
            JobsRead::Unchanged => (Vec::new(), None),
            JobsRead::Read { jobs, etag } => (jobs, Some(etag)),
        };
        let (any_changed, transitions) = storage::upsert_jobs(
            &storage.cache,
            repo.clone(),
            watch.run_id,
            watch.attempt,
            jobs,
            now,
        )?;
        if let Some(etag) = etag {
            save_run_jobs_etag(storage, repo, watch.run_id, watch.attempt, etag)?;
        }
        if any_changed {
            out.changed_runs
                .push(WorkflowRun::store_key(repo, watch.run_id));
        }
        out.changed_transitions.extend(transitions);
    }
    Ok(out)
}

/// What reading one run attempt's jobs found.
#[derive(Debug)]
enum JobsRead {
    /// Page 1 answered `304`: the cached jobs are current.
    Unchanged,
    /// The pages read, and the ETag to keep: page 1's when every job fit on it, else `None`, so
    /// progress on page 2 never hides behind a page-1 `304`.
    Read {
        jobs: Vec<WorkflowJob>,
        etag: Option<String>,
    },
}

fn run_jobs_scope(repo: &RepoRef, run_id: u64, attempt: u32) -> String {
    format!("{}:{run_id}:{attempt}", repo.full_name())
}

/// Reads a run attempt's jobs, sending page 1 with the saved ETag (a `304` is free), then every
/// page up to `max_pages`. Returns what it spent even when a page fails.
async fn read_run_jobs(
    github: &dyn Github,
    storage: &Storage,
    repo: &RepoRef,
    run_id: u64,
    attempt: u32,
    max_pages: Option<u32>,
) -> (Usage, Result<JobsRead, SyncError>) {
    let mut usage = Usage::NONE;
    let cursor = match replica::load_cursor(
        &storage.cache,
        READER_RUN_JOBS,
        run_jobs_scope(repo, run_id, attempt),
    ) {
        Ok(cursor) => cursor,
        Err(err) => return (usage, Err(err.into())),
    };
    let mut jobs = Vec::new();
    let mut etag_to_keep = None;
    let mut page = 1u32;
    loop {
        let answer = github
            .list_run_jobs(RunJobsQuery {
                repo: repo.clone(),
                run_id,
                attempt,
                page,
                etag: if page == 1 { cursor.etag.clone() } else { None },
            })
            .await;
        let answer = match answer {
            Ok(answer) => answer,
            Err(err) => return (usage, Err(err.into())),
        };
        usage = usage.plus(answer.usage);
        match answer.value {
            // Only page 1 carries an ETag, so only page 1 can answer `304`.
            Conditional::NotModified => return (usage, Ok(JobsRead::Unchanged)),
            Conditional::Modified { value, etag } => {
                if page == 1 && !value.has_next {
                    etag_to_keep = etag;
                }
                jobs.extend(value.jobs);
                if !value.has_next || max_pages.is_some_and(|max| page >= max) {
                    break;
                }
                page += 1;
            }
        }
    }
    (
        usage,
        Ok(JobsRead::Read {
            jobs,
            etag: etag_to_keep,
        }),
    )
}

/// Saves the ETag of a run attempt's jobs once those jobs are in the cache.
fn save_run_jobs_etag(
    storage: &Storage,
    repo: &RepoRef,
    run_id: u64,
    attempt: u32,
    etag: Option<String>,
) -> Result<(), crate::db::DbError> {
    replica::save_cursor(
        &storage.cache,
        READER_RUN_JOBS,
        run_jobs_scope(repo, run_id, attempt),
        Cursor {
            since: None,
            etag,
            etag_page: None,
        },
    )
}

/// Merges two copies of the same run in memory using attempt-first comparison, then `updated_at`.
fn merge_run(map: &mut BTreeMap<u64, WorkflowRun>, incoming: WorkflowRun) {
    match map.get(&incoming.id) {
        Some(existing)
            if existing.attempt > incoming.attempt
                || (existing.attempt == incoming.attempt
                    && existing.updated_at > incoming.updated_at) => {}
        _ => {
            map.insert(incoming.id, incoming);
        }
    }
}

/// In-memory state for on-demand Actions reads (run detail jobs, bounded log tails, dispatch
/// schemas). Kept out of `Snapshot` so startup never loads log text or job steps.
#[derive(Debug, Default)]
pub(crate) struct ActionsDemandHub {
    inner: Mutex<DemandInner>,
}

type RunKey = (RepoRef, u64, u32);
type JobKey = (RepoRef, u64);
type SchemaKey = (RepoRef, u64, String);

#[derive(Debug, Default)]
struct DemandInner {
    next_revision: u64,
    /// Every target asked for and not read yet, by target: asking for a second run, or the M7
    /// bridge asking for a job while the UI opens another run, never drops the first demand.
    /// A second ask for the same target replaces the first (its newer revision wins).
    pending_run_detail: BTreeMap<RunKey, RunDetailDemand>,
    pending_log_tail: BTreeMap<JobKey, LogTailDemand>,
    pending_dispatch_schema: BTreeMap<SchemaKey, DispatchSchemaDemand>,
    /// Current read phase per `(repo, run_id, attempt)` for jobs.
    jobs_phase: BTreeMap<RunKey, ReadPhase>,
    /// Transient in-memory log tail state per `(repo, job_id)`.
    log_tails: BTreeMap<JobKey, LogTailState>,
    /// Resolved dispatch schemas per `(repo, workflow_id, git_ref)`.
    dispatch_schemas: BTreeMap<SchemaKey, (ReadPhase, Option<WorkflowDispatchSchema>)>,
}

impl ActionsDemandHub {
    /// The background warm-up of run details (architecture rule 14): asks for the jobs of the
    /// `window` most recent runs of `repos` that were never read, at most `per_cycle` now, so a
    /// run opens with its jobs in `cache.db`. A run read once is never asked for again here: a
    /// completed run does not change, and an active one is read again when it is opened (a free
    /// `304`). Returns how many it asked for.
    pub(crate) fn warm_runs(
        &self,
        storage: &Storage,
        repos: &[RepoRef],
        window: usize,
        per_cycle: usize,
    ) -> usize {
        let limit = i64::try_from(window).unwrap_or(i64::MAX);
        let latest: Vec<(String, i64, i64)> = storage
            .cache_reader
            .call(move |c| {
                let mut stmt = c.prepare_cached(
                    "SELECT repo, id, attempt FROM actions_run
                     ORDER BY created_at DESC, id DESC LIMIT ?1",
                )?;
                let rows = stmt.query_map([limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect::<Result<Vec<_>, _>>()
            })
            .unwrap_or_default();
        let mut asked = 0;
        for (repo, run_id, attempt) in latest {
            if asked >= per_cycle {
                break;
            }
            let Some(repo) = repos.iter().find(|r| r.full_name() == repo) else {
                continue;
            };
            let (Ok(run_id), Ok(attempt)) = (u64::try_from(run_id), u32::try_from(attempt)) else {
                continue;
            };
            let key = (repo.clone(), run_id, attempt);
            let pending = self
                .inner
                .lock()
                .is_ok_and(|inner| inner.pending_run_detail.contains_key(&key));
            let read = replica::has_cursor(
                &storage.cache,
                READER_RUN_JOBS,
                run_jobs_scope(repo, run_id, attempt),
            )
            .unwrap_or(true);
            if pending || read {
                continue;
            }
            self.request_run_detail(repo.clone(), run_id, attempt);
            asked += 1;
        }
        asked
    }

    pub(crate) fn request_run_detail(&self, repo: RepoRef, run_id: u64, attempt: u32) -> u64 {
        let Ok(mut inner) = self.inner.lock() else {
            return 0;
        };
        inner.next_revision += 1;
        let rev = inner.next_revision;
        let key = (repo.clone(), run_id, attempt);
        inner.jobs_phase.insert(key.clone(), ReadPhase::Loading);
        inner.pending_run_detail.insert(
            key,
            RunDetailDemand {
                revision: rev,
                repo,
                run_id,
                attempt,
            },
        );
        rev
    }

    pub(crate) fn request_log_tail(
        &self,
        repo: RepoRef,
        run_id: u64,
        attempt: u32,
        job_id: u64,
        byte_limit: u64,
    ) -> u64 {
        let Ok(mut inner) = self.inner.lock() else {
            return 0;
        };
        inner.next_revision += 1;
        let rev = inner.next_revision;
        let key = (repo.clone(), job_id);
        inner.log_tails.insert(key.clone(), LogTailState::Loading);
        inner.pending_log_tail.insert(
            key,
            LogTailDemand {
                revision: rev,
                repo,
                run_id,
                attempt,
                job_id,
                byte_limit,
            },
        );
        rev
    }

    pub(crate) fn request_dispatch_schema(
        &self,
        repo: RepoRef,
        workflow_id: u64,
        git_ref: String,
    ) -> u64 {
        let Ok(mut inner) = self.inner.lock() else {
            return 0;
        };
        inner.next_revision += 1;
        let rev = inner.next_revision;
        let key = (repo.clone(), workflow_id, git_ref.clone());
        let existing_schema = inner
            .dispatch_schemas
            .get(&key)
            .and_then(|(_, s)| s.clone());
        inner
            .dispatch_schemas
            .insert(key.clone(), (ReadPhase::Loading, existing_schema));
        inner.pending_dispatch_schema.insert(
            key,
            DispatchSchemaDemand {
                revision: rev,
                repo,
                workflow_id,
                git_ref,
            },
        );
        rev
    }

    pub(crate) fn has_pending(&self) -> bool {
        let Ok(inner) = self.inner.lock() else {
            return false;
        };
        !inner.pending_run_detail.is_empty()
            || !inner.pending_log_tail.is_empty()
            || !inner.pending_dispatch_schema.is_empty()
    }

    pub(crate) fn read_run_detail(
        &self,
        storage: &Storage,
        repo: &RepoRef,
        run_id: u64,
        attempt: u32,
        log_job_id: Option<u64>,
    ) -> Result<ActionsRunDetail, crate::db::DbError> {
        let run = storage::read_run(&storage.cache_reader, repo, run_id)?;
        let jobs = storage::read_jobs(&storage.cache_reader, repo, run_id, attempt)?;
        let (jobs_read, log_tail) = match self.inner.lock() {
            Ok(inner) => {
                let phase = inner
                    .jobs_phase
                    .get(&(repo.clone(), run_id, attempt))
                    .cloned()
                    .unwrap_or({
                        if jobs.is_empty() {
                            ReadPhase::Idle
                        } else {
                            ReadPhase::Complete
                        }
                    });
                let tail =
                    log_job_id.and_then(|jid| inner.log_tails.get(&(repo.clone(), jid)).cloned());
                (phase, tail)
            }
            Err(_) => (ReadPhase::Idle, None),
        };
        Ok(ActionsRunDetail {
            repo: repo.clone(),
            run_id,
            attempt,
            run,
            jobs,
            jobs_read,
            log_job_id,
            log_tail,
        })
    }

    pub(crate) fn read_dispatch_schema(
        &self,
        repo: &RepoRef,
        workflow_id: u64,
        git_ref: &str,
    ) -> (ReadPhase, Option<WorkflowDispatchSchema>) {
        let Ok(inner) = self.inner.lock() else {
            return (ReadPhase::Idle, None);
        };
        inner
            .dispatch_schemas
            .get(&(repo.clone(), workflow_id, git_ref.to_string()))
            .cloned()
            .unwrap_or((ReadPhase::Idle, None))
    }

    pub(crate) fn cached_dispatch_schema(
        &self,
        repo: &RepoRef,
        workflow_id: u64,
        git_ref: &str,
    ) -> Option<WorkflowDispatchSchema> {
        self.read_dispatch_schema(repo, workflow_id, git_ref).1
    }

    /// Executes every pending on-demand Actions read inside `Engine::advance`.
    /// Discards late results if the demand revision was superseded while in flight.
    ///
    /// While `holds` says REST is held, nothing goes to the network: the demands stay pending
    /// (and their targets `Loading`) for a later `advance`. A read that answers a rate limit
    /// waits the same way: its demand is put back, and so are the ones after it.
    ///
    /// Every demand that finishes reports its target as changed (`actions_runs` for run detail
    /// and log tails, `actions_workflows` for dispatch schemas), whether it found jobs, none,
    /// or failed, so the UI leaves `Loading`.
    pub(crate) async fn fulfill_pending(
        &self,
        github: &dyn Github,
        storage: &Storage,
        now: Timestamp,
        holds: &Holds,
    ) -> Fulfilled {
        let mut usage = Usage::NONE;
        let mut changed = Changed::default();
        let mut limited = Holds::default();
        if let Some(until) = holds.of(&SPENDS) {
            return Fulfilled {
                wake: self.has_pending().then_some(until),
                ..Fulfilled::default()
            };
        }

        // 1. Run detail jobs demands
        let run_demands: Vec<RunDetailDemand> = self
            .inner
            .lock()
            .map(|mut inner| std::mem::take(&mut inner.pending_run_detail))
            .unwrap_or_default()
            .into_values()
            .collect();
        for demand in run_demands {
            let key = (demand.repo.clone(), demand.run_id, demand.attempt);
            if limited.of(&SPENDS).is_some() {
                self.put_back(|inner| {
                    inner.pending_run_detail.entry(key).or_insert(demand);
                });
                continue;
            }
            let (spent, read) = read_run_jobs(
                github,
                storage,
                &demand.repo,
                demand.run_id,
                demand.attempt,
                None,
            )
            .await;
            usage = usage.plus(spent);

            if let Err(SyncError::Github(GithubError::RateLimited {
                retry_after_secs,
                reset_at,
            })) = &read
            {
                limited.hold(
                    RateResource::Rest,
                    rate_limit_wait(now, *retry_after_secs, *reset_at),
                );
                self.put_back(|inner| {
                    inner.pending_run_detail.entry(key).or_insert(demand);
                });
                continue;
            }
            // Discard if superseded by a newer demand for the same run attempt.
            let superseded = self.inner.lock().ok().is_some_and(|inner| {
                inner
                    .pending_run_detail
                    .get(&key)
                    .is_some_and(|newer| newer.revision > demand.revision)
            });
            if superseded {
                continue;
            }
            let failed = match read {
                Err(err) => Some(err.to_string()),
                // A `304`: the cached jobs are current and stay untouched.
                Ok(JobsRead::Unchanged) => None,
                Ok(JobsRead::Read { jobs, etag }) => {
                    let stored = if jobs.is_empty() {
                        Ok(())
                    } else {
                        storage::upsert_jobs(
                            &storage.cache,
                            demand.repo.clone(),
                            demand.run_id,
                            demand.attempt,
                            jobs,
                            now,
                        )
                        .map(|(_, transitions)| changed.actions_transitions.extend(transitions))
                    };
                    stored
                        .and_then(|()| {
                            save_run_jobs_etag(
                                storage,
                                &demand.repo,
                                demand.run_id,
                                demand.attempt,
                                etag,
                            )
                        })
                        .err()
                        .map(|err| err.to_string())
                }
            };
            if let Ok(mut inner) = self.inner.lock() {
                let phase = match failed {
                    Some(message) => ReadPhase::Failed { message },
                    None => ReadPhase::Complete,
                };
                inner.jobs_phase.insert(key, phase);
            }
            changed
                .actions_runs
                .push(WorkflowRun::store_key(&demand.repo, demand.run_id));
        }

        // 2. Bounded log tail demands
        let log_demands: Vec<LogTailDemand> = self
            .inner
            .lock()
            .map(|mut inner| std::mem::take(&mut inner.pending_log_tail))
            .unwrap_or_default()
            .into_values()
            .collect();
        for demand in log_demands {
            if limited.of(&SPENDS).is_some() {
                let key = (demand.repo.clone(), demand.job_id);
                self.put_back(|inner| {
                    inner.pending_log_tail.entry(key).or_insert(demand);
                });
                continue;
            }
            let job = storage::read_job(
                &storage.cache_reader,
                &demand.repo,
                demand.run_id,
                demand.attempt,
                demand.job_id,
            )
            .ok()
            .flatten();
            let (tail_state, tail_usage) = fetch_job_log_tail(
                github,
                demand.repo.clone(),
                demand.job_id,
                demand.byte_limit,
                job.as_ref(),
            )
            .await;
            usage = usage.plus(tail_usage);

            let key = (demand.repo.clone(), demand.job_id);
            let superseded = self.inner.lock().ok().is_some_and(|inner| {
                inner
                    .pending_log_tail
                    .get(&key)
                    .is_some_and(|newer| newer.revision > demand.revision)
            });
            if !superseded && let Ok(mut inner) = self.inner.lock() {
                inner.log_tails.insert(key, tail_state);
                changed
                    .actions_runs
                    .push(WorkflowRun::store_key(&demand.repo, demand.run_id));
            }
        }

        // 3. Dispatch schema demands
        let schema_demands: Vec<DispatchSchemaDemand> = self
            .inner
            .lock()
            .map(|mut inner| std::mem::take(&mut inner.pending_dispatch_schema))
            .unwrap_or_default()
            .into_values()
            .collect();
        for demand in schema_demands {
            let key = (
                demand.repo.clone(),
                demand.workflow_id,
                demand.git_ref.clone(),
            );
            if limited.of(&SPENDS).is_some() {
                self.put_back(|inner| {
                    inner.pending_dispatch_schema.entry(key).or_insert(demand);
                });
                continue;
            }
            let workflow =
                storage::read_workflow(&storage.cache_reader, &demand.repo, demand.workflow_id)
                    .ok()
                    .flatten();

            let result = match workflow {
                Some(wf) => {
                    match github
                        .get_workflow_file(demand.repo.clone(), wf.path, demand.git_ref.clone())
                        .await
                    {
                        Ok(metered) => {
                            usage = usage.plus(metered.usage);
                            let schema = parse_workflow_dispatch_yaml(
                                demand.repo.clone(),
                                demand.workflow_id,
                                demand.git_ref.clone(),
                                &metered.value,
                            );
                            let _ = storage::set_workflow_dispatchable(
                                &storage.cache,
                                demand.repo.clone(),
                                demand.workflow_id,
                                schema.dispatchable,
                            );
                            Ok(schema)
                        }
                        Err(GithubError::RateLimited {
                            retry_after_secs,
                            reset_at,
                        }) => {
                            limited.hold(
                                RateResource::Rest,
                                rate_limit_wait(now, retry_after_secs, reset_at),
                            );
                            self.put_back(|inner| {
                                inner.pending_dispatch_schema.entry(key).or_insert(demand);
                            });
                            continue;
                        }
                        Err(err) => Err(err.to_string()),
                    }
                }
                None => Err(format!(
                    "Workflow {} not found in cache for {}",
                    demand.workflow_id,
                    demand.repo.full_name()
                )),
            };

            let superseded = self.inner.lock().ok().is_some_and(|inner| {
                inner
                    .pending_dispatch_schema
                    .get(&key)
                    .is_some_and(|newer| newer.revision > demand.revision)
            });
            if superseded {
                continue;
            }
            if let Ok(mut inner) = self.inner.lock() {
                match result {
                    Ok(schema) => {
                        inner
                            .dispatch_schemas
                            .insert(key, (ReadPhase::Complete, Some(schema)));
                    }
                    Err(message) => {
                        let prev = inner
                            .dispatch_schemas
                            .get(&key)
                            .and_then(|(_, s)| s.clone());
                        inner
                            .dispatch_schemas
                            .insert(key, (ReadPhase::Failed { message }, prev));
                    }
                }
            }
            // The schema's phase changed (and maybe the workflow's dispatchable flag): the UI
            // reads it again and leaves `Loading`.
            changed.actions_workflows.push(format!(
                "{}:{}",
                demand.repo.full_name(),
                demand.workflow_id
            ));
        }

        Fulfilled {
            usage,
            changed,
            wake: limited.of(&SPENDS).filter(|_| self.has_pending()),
            limited,
        }
    }

    /// Puts a demand back in the pending ones, after a rate limit.
    fn put_back(&self, put: impl FnOnce(&mut DemandInner)) {
        if let Ok(mut inner) = self.inner.lock() {
            put(&mut inner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::model::{Workflow, WorkflowState};
    use crate::github::{ACTIONS_PER_PAGE, FakeGithub, GithubError};

    fn put_workflows(github: &FakeGithub, repo: &RepoRef, count: u64) {
        for id in 1..=count {
            github.put_workflow(Workflow {
                id,
                node_id: format!("W_{id}"),
                repo: repo.clone(),
                name: format!("Workflow {id}"),
                path: format!(".github/workflows/w{id}.yml"),
                state: WorkflowState::Active,
                dispatchable: false,
                html_url: String::new(),
                updated_at: "2026-12-12T10:00:00Z".into(),
            });
        }
    }

    #[tokio::test]
    async fn workflows_on_one_page_keep_the_etag_and_answer_304_for_free() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        let repo = RepoRef::new("kuxyy", "pard");
        put_workflows(&github, &repo, 3);

        let first = read_workflows(&github, &storage, &repo, &|_| {})
            .await
            .unwrap();
        assert_eq!(first.usage, Usage::rest(1));
        let cursor =
            replica::load_cursor(&storage.cache, READER_WORKFLOWS, repo.full_name()).unwrap();
        assert!(cursor.etag.is_some());

        let idle = read_workflows(&github, &storage, &repo, &|_| {})
            .await
            .unwrap();
        assert_eq!(idle.usage, Usage::NONE, "a page-1 304");
    }

    /// Issue #31: a page-1 ETag covers page 1 only. Kept for a list over one page, a change on
    /// page 2 would hide behind a page-1 `304`.
    #[tokio::test]
    async fn workflows_over_one_page_drop_the_etag_and_read_every_page_again() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let github = FakeGithub::signed_in("octo");
        let repo = RepoRef::new("kuxyy", "pard");
        put_workflows(&github, &repo, ACTIONS_PER_PAGE as u64 + 1);

        let first = read_workflows(&github, &storage, &repo, &|_| {})
            .await
            .unwrap();
        assert_eq!(first.usage, Usage::rest(2));
        let cursor =
            replica::load_cursor(&storage.cache, READER_WORKFLOWS, repo.full_name()).unwrap();
        assert_eq!(cursor.etag, None, "page 1's ETag does not cover page 2");

        let again = read_workflows(&github, &storage, &repo, &|_| {})
            .await
            .unwrap();
        assert_eq!(
            again.usage,
            Usage::rest(2),
            "no ETag is sent, so both pages are read"
        );
    }

    #[test]
    fn a_runs_read_failing_after_it_spent_keeps_the_spend() {
        let failed = after_spending(GithubError::Network("reset".into()), Usage::rest(2));
        match failed {
            SyncError::Partial(partial) => {
                assert_eq!(partial.read.usage, Usage::rest(2));
                assert!(matches!(
                    partial.error,
                    SyncError::Github(GithubError::Network(_))
                ));
            }
            other => panic!("expected Partial, got {other:?}"),
        }
        assert!(matches!(
            after_spending(GithubError::Network("reset".into()), Usage::NONE),
            SyncError::Github(_)
        ));
    }
}
