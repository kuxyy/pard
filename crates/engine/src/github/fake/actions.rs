//! In-memory Actions simulation for `FakeGithub` (milestone 9).

use std::collections::{BTreeMap, VecDeque};

use crate::actions::model::{RunStatus, Workflow, WorkflowJob, WorkflowRun};
use crate::github::{
    ACTIONS_PER_PAGE, Conditional, GithubError, Metered, RerunWorkflowCall, RunJobsPage,
    RunJobsQuery, SignedHeadResponse, SignedRangeResponse, Usage, WorkflowDispatchCall,
    WorkflowRunsPage, WorkflowRunsQuery, WorkflowsPage, WorkflowsQuery,
};
use crate::model::RepoRef;

/// Simulated behavior of a job's signed log blob URL.
#[derive(Debug, Clone)]
pub enum FakeJobLog {
    /// Normal plain-text log supporting `HEAD` + explicit `Range: bytes=start-end`.
    Bytes(Vec<u8>),
    /// `HEAD` succeeds without `Content-Length`.
    MissingLength,
    /// `GET` ignores the `Range` header and returns `200 OK`.
    IgnoredRange {
        total_bytes: u64,
    },
    /// Signed URL expired on `HEAD` or `GET`.
    ExpiredOnHead,
    ExpiredOnGet {
        total_bytes: u64,
    },
    /// GitHub redirect returns `404 Not Found`.
    NotFound,
}

#[derive(Debug, Default)]
pub(crate) struct ActionsState {
    /// Workflows per repository, keyed by workflow ID.
    pub(crate) workflows: BTreeMap<RepoRef, BTreeMap<u64, Workflow>>,
    /// Workflow YAML files per `(repo, path, git_ref)`.
    pub(crate) workflow_files: BTreeMap<(RepoRef, String, String), String>,
    /// Runs per repository, keyed by run ID.
    pub(crate) runs: BTreeMap<RepoRef, BTreeMap<u64, WorkflowRun>>,
    /// Jobs per `(repo, run_id, run_attempt)`, keyed by job ID.
    pub(crate) jobs: BTreeMap<(RepoRef, u64, u32), BTreeMap<u64, WorkflowJob>>,
    /// Simulated job logs per `(repo, job_id)`.
    pub(crate) job_logs: BTreeMap<(RepoRef, u64), FakeJobLog>,
    /// Transient signed URLs issued by `get_job_log_redirect` → `(repo, job_id)`.
    pub(crate) signed_urls: BTreeMap<String, (RepoRef, u64)>,
    pub(crate) next_signed_seq: u64,
    /// Recorded range requests `(signed_url, start, end, max_bytes)` for assertions.
    pub(crate) range_requests: Vec<(String, u64, u64, u64)>,
    /// Recorded dispatch calls.
    pub(crate) dispatches: Vec<WorkflowDispatchCall>,
    /// Recorded rerun calls.
    pub(crate) reruns: Vec<RerunWorkflowCall>,
    /// Recorded cancel calls.
    pub(crate) cancels: Vec<(RepoRef, u64)>,
    /// Queued errors for the next Actions write command (dispatch/rerun/cancel).
    pub(crate) next_command_errors: VecDeque<GithubError>,
    /// Queued errors for the next Actions read (list_workflows/list_runs/get_run/list_jobs).
    pub(crate) next_read_errors: VecDeque<GithubError>,
    /// Monotonic revision per repo for ETag calculation.
    pub(crate) workflows_rev: BTreeMap<RepoRef, u64>,
    pub(crate) runs_rev: BTreeMap<RepoRef, u64>,
    /// Optional page size override for testing multi-page pagination.
    pub(crate) runs_page_size: Option<usize>,
}

/// The ETag of one jobs page: a hash of everything on it, so a step that moves changes it, like
/// GitHub's content ETag (Issue #31 Proof A).
fn jobs_page_etag(query: &RunJobsQuery, jobs: &[WorkflowJob], has_next: bool) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    has_next.hash(&mut h);
    for job in jobs {
        job.id.hash(&mut h);
        job.name.hash(&mut h);
        job.status.as_str().hash(&mut h);
        job.conclusion.map(|c| c.as_str()).hash(&mut h);
        job.started_at.hash(&mut h);
        job.completed_at.hash(&mut h);
        for step in &job.steps {
            step.number.hash(&mut h);
            step.name.hash(&mut h);
            step.status.as_str().hash(&mut h);
            step.conclusion.map(|c| c.as_str()).hash(&mut h);
            step.started_at.hash(&mut h);
            step.completed_at.hash(&mut h);
        }
    }
    format!(
        "\"jobs-{}-{}-{}-{}-{:016x}\"",
        query.repo.full_name(),
        query.run_id,
        query.attempt,
        query.page,
        h.finish()
    )
}

impl ActionsState {
    pub(crate) fn put_workflow(&mut self, workflow: Workflow) {
        let rev = self.workflows_rev.entry(workflow.repo.clone()).or_insert(0);
        *rev += 1;
        self.workflows
            .entry(workflow.repo.clone())
            .or_default()
            .insert(workflow.id, workflow);
    }

    pub(crate) fn put_workflow_file(
        &mut self,
        repo: RepoRef,
        path: String,
        git_ref: String,
        yaml: String,
    ) {
        self.workflow_files.insert((repo, path, git_ref), yaml);
    }

    pub(crate) fn put_run(&mut self, run: WorkflowRun) {
        let rev = self.runs_rev.entry(run.repo.clone()).or_insert(0);
        *rev += 1;
        self.runs
            .entry(run.repo.clone())
            .or_default()
            .insert(run.id, run);
    }

    pub(crate) fn put_job(&mut self, job: WorkflowJob) {
        self.jobs
            .entry((job.repo.clone(), job.run_id, job.run_attempt))
            .or_default()
            .insert(job.id, job);
    }

    pub(crate) fn put_job_log(&mut self, repo: RepoRef, job_id: u64, log: FakeJobLog) {
        self.job_logs.insert((repo, job_id), log);
    }

    pub(crate) fn list_workflows(
        &mut self,
        query: WorkflowsQuery,
    ) -> Result<Metered<Conditional<WorkflowsPage>>, GithubError> {
        if let Some(err) = self.next_read_errors.pop_front() {
            return Err(err);
        }
        let rev = self.workflows_rev.get(&query.repo).copied().unwrap_or(0);
        let etag = format!("\"wf-{}-{}-{rev}\"", query.repo.full_name(), query.page);
        if query.etag.as_deref() == Some(etag.as_str()) {
            return Ok(Metered {
                value: Conditional::NotModified,
                usage: Usage::NONE,
            });
        }
        let all: Vec<Workflow> = self
            .workflows
            .get(&query.repo)
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        let page_idx = usize::try_from(query.page.saturating_sub(1)).unwrap_or(0);
        let start = page_idx.saturating_mul(ACTIONS_PER_PAGE);
        let end = (start + ACTIONS_PER_PAGE).min(all.len());
        let slice = if start < all.len() {
            all[start..end].to_vec()
        } else {
            Vec::new()
        };
        Ok(Metered {
            value: Conditional::Modified {
                value: WorkflowsPage {
                    workflows: slice,
                    has_next: end < all.len(),
                },
                etag: Some(etag),
            },
            usage: Usage::rest(1),
        })
    }

    pub(crate) fn list_runs(
        &mut self,
        query: WorkflowRunsQuery,
    ) -> Result<Metered<Conditional<WorkflowRunsPage>>, GithubError> {
        if let Some(err) = self.next_read_errors.pop_front() {
            return Err(err);
        }
        let rev = self.runs_rev.get(&query.repo).copied().unwrap_or(0);
        let status_key = query.status.as_deref().unwrap_or("all");
        let wf_key = query.workflow_id.unwrap_or(0);
        let etag = format!(
            "\"runs-{}-{wf_key}-{status_key}-{}-{rev}\"",
            query.repo.full_name(),
            query.page
        );
        if query.etag.as_deref() == Some(etag.as_str()) {
            return Ok(Metered {
                value: Conditional::NotModified,
                usage: Usage::NONE,
            });
        }
        let mut all: Vec<WorkflowRun> = self
            .runs
            .get(&query.repo)
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        if let Some(wf_id) = query.workflow_id {
            all.retain(|r| r.workflow_id == wf_id);
        }
        if let Some(status) = &query.status {
            let expected = RunStatus::parse(status);
            all.retain(|r| r.status == expected);
        }
        // GitHub returns newest runs first (by created_at desc, then id desc).
        all.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.id.cmp(&a.id))
        });
        let per_page = self.runs_page_size.unwrap_or(ACTIONS_PER_PAGE);
        let page_idx = usize::try_from(query.page.saturating_sub(1)).unwrap_or(0);
        let start = page_idx.saturating_mul(per_page);
        let end = (start + per_page).min(all.len());
        let slice = if start < all.len() {
            all[start..end].to_vec()
        } else {
            Vec::new()
        };
        Ok(Metered {
            value: Conditional::Modified {
                value: WorkflowRunsPage {
                    runs: slice,
                    has_next: end < all.len(),
                },
                etag: Some(etag),
            },
            usage: Usage::rest(1),
        })
    }

    pub(crate) fn get_run(
        &mut self,
        repo: &RepoRef,
        run_id: u64,
    ) -> Result<Metered<WorkflowRun>, GithubError> {
        if let Some(err) = self.next_read_errors.pop_front() {
            return Err(err);
        }
        let run = self
            .runs
            .get(repo)
            .and_then(|m| m.get(&run_id))
            .cloned()
            .ok_or_else(|| GithubError::NotFound(format!("{} run {run_id}", repo.full_name())))?;
        Ok(Metered {
            value: run,
            usage: Usage::rest(1),
        })
    }

    pub(crate) fn list_jobs(
        &mut self,
        query: RunJobsQuery,
    ) -> Result<Metered<Conditional<RunJobsPage>>, GithubError> {
        if let Some(err) = self.next_read_errors.pop_front() {
            return Err(err);
        }
        let all: Vec<WorkflowJob> = self
            .jobs
            .get(&(query.repo.clone(), query.run_id, query.attempt))
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        let page_idx = usize::try_from(query.page.saturating_sub(1)).unwrap_or(0);
        let start = page_idx.saturating_mul(ACTIONS_PER_PAGE);
        let end = (start + ACTIONS_PER_PAGE).min(all.len());
        let slice = if start < all.len() {
            all[start..end].to_vec()
        } else {
            Vec::new()
        };
        let has_next = end < all.len();
        let etag = jobs_page_etag(&query, &slice, has_next);
        if query.etag.as_deref() == Some(etag.as_str()) {
            return Ok(Metered {
                value: Conditional::NotModified,
                usage: Usage::NONE,
            });
        }
        Ok(Metered {
            value: Conditional::Modified {
                value: RunJobsPage {
                    jobs: slice,
                    has_next,
                },
                etag: Some(etag),
            },
            usage: Usage::rest(1),
        })
    }

    pub(crate) fn get_workflow_file(
        &mut self,
        repo: &RepoRef,
        path: &str,
        git_ref: &str,
    ) -> Result<Metered<String>, GithubError> {
        if let Some(err) = self.next_read_errors.pop_front() {
            return Err(err);
        }
        let yaml = self
            .workflow_files
            .get(&(repo.clone(), path.to_string(), git_ref.to_string()))
            .cloned()
            .ok_or_else(|| {
                GithubError::NotFound(format!("{} {path}@{git_ref}", repo.full_name()))
            })?;
        Ok(Metered {
            value: yaml,
            usage: Usage::rest(1),
        })
    }

    pub(crate) fn dispatch_workflow(
        &mut self,
        dispatch: WorkflowDispatchCall,
    ) -> Result<Metered<()>, GithubError> {
        if let Some(err) = self.next_command_errors.pop_front() {
            return Err(err);
        }
        self.dispatches.push(dispatch);
        Ok(Metered {
            value: (),
            usage: Usage::rest(1),
        })
    }

    pub(crate) fn rerun_workflow_run(
        &mut self,
        rerun: RerunWorkflowCall,
    ) -> Result<Metered<()>, GithubError> {
        if let Some(err) = self.next_command_errors.pop_front() {
            return Err(err);
        }
        self.reruns.push(rerun);
        Ok(Metered {
            value: (),
            usage: Usage::rest(1),
        })
    }

    pub(crate) fn cancel_workflow_run(
        &mut self,
        repo: RepoRef,
        run_id: u64,
    ) -> Result<Metered<()>, GithubError> {
        if let Some(err) = self.next_command_errors.pop_front() {
            return Err(err);
        }
        // Simulate GitHub 409 Conflict if the run is already completed on the server.
        if let Some(run) = self.runs.get(&repo).and_then(|m| m.get(&run_id))
            && run.status.is_completed()
        {
            return Err(GithubError::Unexpected(
                "Cannot cancel a workflow run that is completed.".into(),
            ));
        }
        self.cancels.push((repo, run_id));
        Ok(Metered {
            value: (),
            usage: Usage::rest(1),
        })
    }

    pub(crate) fn get_job_log_redirect(
        &mut self,
        repo: RepoRef,
        job_id: u64,
    ) -> Result<Metered<String>, GithubError> {
        match self.job_logs.get(&(repo.clone(), job_id)) {
            None | Some(FakeJobLog::NotFound) => Err(GithubError::NotFound(format!(
                "{} job {job_id} logs",
                repo.full_name()
            ))),
            Some(_) => {
                self.next_signed_seq += 1;
                let url = format!(
                    "https://pipelines.actions.githubusercontent.com/signed/{job_id}/{}",
                    self.next_signed_seq
                );
                self.signed_urls.insert(url.clone(), (repo, job_id));
                Ok(Metered {
                    value: url,
                    usage: Usage::rest(1),
                })
            }
        }
    }

    pub(crate) fn head_signed_url(
        &self,
        signed_url: &str,
    ) -> Result<SignedHeadResponse, GithubError> {
        let Some(key) = self.signed_urls.get(signed_url) else {
            return Ok(SignedHeadResponse::Expired);
        };
        let Some(log) = self.job_logs.get(key) else {
            return Ok(SignedHeadResponse::NotFound);
        };
        match log {
            FakeJobLog::Bytes(bytes) => Ok(SignedHeadResponse::Ok {
                content_length: Some(u64::try_from(bytes.len()).unwrap_or(u64::MAX)),
            }),
            FakeJobLog::MissingLength => Ok(SignedHeadResponse::Ok {
                content_length: None,
            }),
            FakeJobLog::IgnoredRange { total_bytes } | FakeJobLog::ExpiredOnGet { total_bytes } => {
                Ok(SignedHeadResponse::Ok {
                    content_length: Some(*total_bytes),
                })
            }
            FakeJobLog::ExpiredOnHead => Ok(SignedHeadResponse::Expired),
            FakeJobLog::NotFound => Ok(SignedHeadResponse::NotFound),
        }
    }

    pub(crate) fn get_signed_url_range(
        &mut self,
        signed_url: String,
        start: u64,
        end: u64,
        max_bytes: u64,
    ) -> Result<SignedRangeResponse, GithubError> {
        self.range_requests
            .push((signed_url.clone(), start, end, max_bytes));
        let Some(key) = self.signed_urls.get(&signed_url).cloned() else {
            return Ok(SignedRangeResponse::Expired);
        };
        let Some(log) = self.job_logs.get(&key) else {
            return Ok(SignedRangeResponse::NotFound);
        };
        match log {
            FakeJobLog::Bytes(bytes) => {
                let total = bytes.len();
                let start_idx = usize::try_from(start).unwrap_or(total).min(total);
                let end_excl = usize::try_from(end.saturating_add(1))
                    .unwrap_or(total)
                    .min(total);
                let cap = usize::try_from(max_bytes).unwrap_or(usize::MAX);
                let slice = if start_idx < end_excl {
                    let raw = &bytes[start_idx..end_excl];
                    raw[..raw.len().min(cap)].to_vec()
                } else {
                    Vec::new()
                };
                Ok(SignedRangeResponse::Partial {
                    bytes: slice,
                    content_range: Some(format!("bytes {start}-{end}/{total}")),
                })
            }
            FakeJobLog::IgnoredRange { .. } => Ok(SignedRangeResponse::IgnoredRange),
            FakeJobLog::ExpiredOnGet { .. } | FakeJobLog::ExpiredOnHead => {
                Ok(SignedRangeResponse::Expired)
            }
            FakeJobLog::NotFound | FakeJobLog::MissingLength => Ok(SignedRangeResponse::NotFound),
        }
    }
}
