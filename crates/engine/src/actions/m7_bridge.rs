//! Isolated integration bridge for Milestone 7 (PRs and checks).
//!
//! M7 owns minimal job step lookup and failed-check retry; M9 shares the same lookup and
//! failed-job retry adapters here so M7 and M9 integrate without duplicating polling or
//! write-queue logic.

use super::model::{JobStep, RerunMode, RunConclusion, RunStatus};
use super::send::propose_rerun;
use super::storage;
use super::sync::ActionsDemandHub;
use crate::clock::Clock;
use crate::db::{DbError, Storage};
use crate::model::RepoRef;
use crate::replica::Changed;
use crate::send::ActionError;

/// Navigation target passed from M7 (PR checks) to M9 (Actions screen).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionsTarget {
    pub repo: RepoRef,
    pub run_id: u64,
    pub attempt: u32,
    pub job_id: Option<u64>,
}

/// Minimal job step lookup result exposed to M7 for displaying failed step names on PR checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobStepSummary {
    pub repo: RepoRef,
    pub run_id: u64,
    pub attempt: u32,
    pub job_id: u64,
    pub job_name: String,
    pub status: RunStatus,
    pub conclusion: Option<RunConclusion>,
    pub steps: Vec<JobStep>,
    pub failed_step_names: Vec<String>,
}

/// Isolated adapter exposing M9's job step lookup and failed-job retry to M7.
pub struct M7ActionsBridge<'a> {
    storage: &'a Storage,
    clock: &'a dyn Clock,
    demands: &'a ActionsDemandHub,
}

impl<'a> M7ActionsBridge<'a> {
    pub(crate) fn new(
        storage: &'a Storage,
        clock: &'a dyn Clock,
        demands: &'a ActionsDemandHub,
    ) -> Self {
        Self {
            storage,
            clock,
            demands,
        }
    }

    /// Reads cached job steps for a known `(repo, run_id, attempt, job_id)`.
    /// Returns `Ok(None)` when the job has not been fetched yet (distinct from loaded with no
    /// failed steps).
    pub fn lookup_job_steps(
        &self,
        repo: &RepoRef,
        run_id: u64,
        attempt: u32,
        job_id: u64,
    ) -> Result<Option<JobStepSummary>, DbError> {
        let Some(job) =
            storage::read_job(&self.storage.cache_reader, repo, run_id, attempt, job_id)?
        else {
            return Ok(None);
        };
        let failed_step_names = job.failed_step_names();
        Ok(Some(JobStepSummary {
            repo: job.repo,
            run_id: job.run_id,
            attempt: job.run_attempt,
            job_id: job.id,
            job_name: job.name,
            status: job.status,
            conclusion: job.conclusion,
            steps: job.steps,
            failed_step_names,
        }))
    }

    /// Reads cached job steps for a check M7 knows by `(repo, run_id, job_id)` only. The job's
    /// own attempt comes back in the summary, so M7 and the Actions screen open the attempt the
    /// check belongs to, not the run's latest one.
    pub fn lookup_job(
        &self,
        repo: &RepoRef,
        run_id: u64,
        job_id: u64,
    ) -> Result<Option<JobStepSummary>, DbError> {
        let repo = repo.clone();
        let job = self
            .storage
            .cache_reader
            .call(move |c| storage::find_job(c, &repo, run_id, job_id))?;
        Ok(job.map(|job| {
            let failed_step_names = job.failed_step_names();
            JobStepSummary {
                repo: job.repo,
                run_id: job.run_id,
                attempt: job.run_attempt,
                job_id: job.id,
                job_name: job.name,
                status: job.status,
                conclusion: job.conclusion,
                steps: job.steps,
                failed_step_names,
            }
        }))
    }

    /// Registers detail demand so the next `Engine::advance` fetches jobs for `(repo, run_id, attempt)`
    /// without starting a second poller.
    pub fn request_job_lookup(&self, repo: RepoRef, run_id: u64, attempt: u32) -> u64 {
        self.demands.request_run_detail(repo, run_id, attempt)
    }

    /// Queues a failed-jobs retry for a completed run attempt, returning the action ID and
    /// `Changed` set. Rejects stale attempts or runs with no failures before queueing.
    pub fn retry_failed_jobs(
        &self,
        repo: RepoRef,
        run_id: u64,
        observed_attempt: u32,
    ) -> Result<(i64, Changed), ActionError> {
        let (id, changed) = propose_rerun(
            self.storage,
            self.clock.now(),
            repo,
            run_id,
            observed_attempt,
            RerunMode::FailedJobs,
        )?;
        Ok((id.0, changed))
    }
}
