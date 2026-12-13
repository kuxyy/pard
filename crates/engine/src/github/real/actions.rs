//! Real GitHub REST implementation for Actions (milestone 9).
//!
//! Credentials stay strictly on the GitHub API origin: job log redirects are captured without
//! auto-following, and `HEAD` / explicit `Range` `GET` requests to the transient signed URL carry
//! no GitHub Authorization header.

use reqwest::StatusCode;
use reqwest::header;
use serde::Deserialize;

use super::{API, API_VERSION, RealGithub, USER_AGENT, comment_writes, has_next_page};
use crate::actions::model::{
    JobStep, RunConclusion, RunStatus, Workflow, WorkflowJob, WorkflowRun, WorkflowState,
    parse_iso8601_ms,
};
use crate::github::{
    ACTIONS_PER_PAGE, Conditional, GithubError, Metered, RerunWorkflowCall, RunJobsPage,
    RunJobsQuery, SignedHeadResponse, SignedRangeResponse, Usage, WorkflowDispatchCall,
    WorkflowRunsPage, WorkflowRunsQuery, WorkflowsPage, WorkflowsQuery,
};
use crate::model::RepoRef;

impl RealGithub {
    pub(super) async fn actions_list_workflows(
        &self,
        query: WorkflowsQuery,
    ) -> Result<Metered<Conditional<WorkflowsPage>>, GithubError> {
        let path = format!(
            "repos/{}/{}/actions/workflows?per_page={ACTIONS_PER_PAGE}&page={}",
            query.repo.owner, query.repo.name, query.page
        );
        let answer = self.rest_get(&path, query.etag.as_deref()).await?;
        if answer.status == StatusCode::NOT_MODIFIED {
            return Ok(Metered {
                value: Conditional::NotModified,
                usage: Usage::NONE,
            });
        }
        if !answer.status.is_success() {
            return Err(rest_error(&answer, &query.repo.full_name()));
        }
        let page = parse_workflows_page(&answer.body, &query.repo, has_next_link(&answer.headers))?;
        Ok(Metered {
            value: Conditional::Modified {
                value: page,
                etag: etag(&answer.headers),
            },
            usage: Usage::rest(1),
        })
    }

    pub(super) async fn actions_list_runs(
        &self,
        query: WorkflowRunsQuery,
    ) -> Result<Metered<Conditional<WorkflowRunsPage>>, GithubError> {
        let mut path = match query.workflow_id {
            Some(workflow_id) => format!(
                "repos/{}/{}/actions/workflows/{workflow_id}/runs?per_page={ACTIONS_PER_PAGE}&page={}",
                query.repo.owner, query.repo.name, query.page
            ),
            None => format!(
                "repos/{}/{}/actions/runs?per_page={ACTIONS_PER_PAGE}&page={}",
                query.repo.owner, query.repo.name, query.page
            ),
        };
        if let Some(status) = &query.status {
            path.push_str("&status=");
            path.push_str(status);
        }
        let answer = self.rest_get(&path, query.etag.as_deref()).await?;
        if answer.status == StatusCode::NOT_MODIFIED {
            return Ok(Metered {
                value: Conditional::NotModified,
                usage: Usage::NONE,
            });
        }
        if !answer.status.is_success() {
            return Err(rest_error(&answer, &query.repo.full_name()));
        }
        let page = parse_runs_page(&answer.body, &query.repo, has_next_link(&answer.headers))?;
        Ok(Metered {
            value: Conditional::Modified {
                value: page,
                etag: etag(&answer.headers),
            },
            usage: Usage::rest(1),
        })
    }

    pub(super) async fn actions_get_run(
        &self,
        repo: RepoRef,
        run_id: u64,
    ) -> Result<Metered<WorkflowRun>, GithubError> {
        let path = format!("repos/{}/{}/actions/runs/{run_id}", repo.owner, repo.name);
        let answer = self.rest_get(&path, None).await?;
        if !answer.status.is_success() {
            return Err(rest_error(
                &answer,
                &format!("{} run {run_id}", repo.full_name()),
            ));
        }
        let raw: RestRun = serde_json::from_str(&answer.body)
            .map_err(|e| GithubError::Unexpected(format!("invalid workflow run JSON: {e}")))?;
        Ok(Metered {
            value: raw.into_model(&repo),
            usage: Usage::rest(1),
        })
    }

    pub(super) async fn actions_list_run_jobs(
        &self,
        query: RunJobsQuery,
    ) -> Result<Metered<Conditional<RunJobsPage>>, GithubError> {
        let path = format!(
            "repos/{}/{}/actions/runs/{}/attempts/{}/jobs?per_page={ACTIONS_PER_PAGE}&page={}",
            query.repo.owner, query.repo.name, query.run_id, query.attempt, query.page
        );
        let answer = self.rest_get(&path, query.etag.as_deref()).await?;
        parse_run_jobs_answer(&answer, &query)
    }

    pub(super) async fn actions_get_workflow_file(
        &self,
        repo: RepoRef,
        path: String,
        git_ref: String,
    ) -> Result<Metered<String>, GithubError> {
        let url = workflow_file_url(&repo, &path, &git_ref)?;
        let request = self
            .http
            .get(url)
            .bearer_auth(self.token())
            .header(header::ACCEPT, "application/vnd.github.raw+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .header(header::USER_AGENT, USER_AGENT);
        let answer = super::send(request).await?;
        self.observe(&answer);
        if !answer.status.is_success() {
            return Err(rest_error(
                &answer,
                &format!("{} {path}@{git_ref}", repo.full_name()),
            ));
        }
        Ok(Metered {
            value: answer.body,
            usage: Usage::rest(1),
        })
    }

    pub(super) async fn actions_dispatch_workflow(
        &self,
        dispatch: WorkflowDispatchCall,
    ) -> Result<Metered<()>, GithubError> {
        let url = format!(
            "{API}/repos/{}/{}/actions/workflows/{}/dispatches",
            dispatch.repo.owner, dispatch.repo.name, dispatch.workflow_id
        );
        let body = serde_json::json!({
            "ref": dispatch.git_ref,
            "inputs": dispatch.inputs,
        });
        let answer = self.rest_post_write(&url, Some(body)).await?;
        if answer.status == StatusCode::NO_CONTENT || answer.status.is_success() {
            return Ok(Metered {
                value: (),
                usage: Usage::rest(1),
            });
        }
        Err(rest_error(
            &answer,
            &format!(
                "{} workflow {}",
                dispatch.repo.full_name(),
                dispatch.workflow_id
            ),
        ))
    }

    pub(super) async fn actions_rerun_workflow_run(
        &self,
        rerun: RerunWorkflowCall,
    ) -> Result<Metered<()>, GithubError> {
        let suffix = if rerun.failed_only {
            "rerun-failed-jobs"
        } else {
            "rerun"
        };
        let url = format!(
            "{API}/repos/{}/{}/actions/runs/{}/{suffix}",
            rerun.repo.owner, rerun.repo.name, rerun.run_id
        );
        let answer = self.rest_post_write(&url, None).await?;
        if answer.status == StatusCode::CREATED || answer.status.is_success() {
            return Ok(Metered {
                value: (),
                usage: Usage::rest(1),
            });
        }
        Err(rest_error(
            &answer,
            &format!("{} run {}", rerun.repo.full_name(), rerun.run_id),
        ))
    }

    pub(super) async fn actions_cancel_workflow_run(
        &self,
        repo: RepoRef,
        run_id: u64,
    ) -> Result<Metered<()>, GithubError> {
        let url = format!(
            "{API}/repos/{}/{}/actions/runs/{run_id}/cancel",
            repo.owner, repo.name
        );
        let answer = self.rest_post_write(&url, None).await?;
        if answer.status == StatusCode::ACCEPTED || answer.status.is_success() {
            return Ok(Metered {
                value: (),
                usage: Usage::rest(1),
            });
        }
        Err(rest_error(
            &answer,
            &format!("{} run {run_id}", repo.full_name()),
        ))
    }

    pub(super) async fn actions_get_job_log_redirect(
        &self,
        repo: RepoRef,
        job_id: u64,
    ) -> Result<Metered<String>, GithubError> {
        let no_redirect = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| GithubError::Network(e.to_string()))?;
        let url = format!(
            "{API}/repos/{}/{}/actions/jobs/{job_id}/logs",
            repo.owner, repo.name
        );
        let response = no_redirect
            .get(url)
            .bearer_auth(self.token())
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .header(header::USER_AGENT, USER_AGENT)
            .send()
            .await
            .map_err(|e| GithubError::Network(e.to_string()))?;
        let status = response.status();
        let headers = response.headers().clone();
        let body = response.text().await.unwrap_or_default();
        let answer = super::Answer {
            status,
            headers: headers.clone(),
            body,
        };
        self.observe(&answer);
        if status.is_redirection() {
            let location = headers
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
                .ok_or_else(|| {
                    GithubError::Unexpected("job log redirect missing Location header".into())
                })?;
            let location = validate_signed_log_url(&location)?;
            return Ok(Metered {
                value: location.into(),
                usage: Usage::rest(1),
            });
        }
        Err(rest_error(
            &answer,
            &format!("{} job {job_id} logs", repo.full_name()),
        ))
    }

    pub(super) async fn actions_head_signed_url(
        &self,
        signed_url: String,
    ) -> Result<SignedHeadResponse, GithubError> {
        // Never attach GitHub credentials to the signed blob origin, and never follow a
        // redirect away from it.
        let url = validate_signed_log_url(&signed_url)?;
        let response = signed_log_client()?
            .head(url)
            .header(header::USER_AGENT, USER_AGENT)
            .send()
            .await
            .map_err(|e| GithubError::Network(e.to_string()))?;
        let status = response.status();
        if status == StatusCode::FORBIDDEN || status == StatusCode::GONE {
            return Ok(SignedHeadResponse::Expired);
        }
        if status == StatusCode::NOT_FOUND {
            return Ok(SignedHeadResponse::NotFound);
        }
        if !status.is_success() {
            return Err(GithubError::Unexpected(format!(
                "signed log HEAD returned HTTP {}",
                status.as_u16()
            )));
        }
        let content_length = response
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok());
        Ok(SignedHeadResponse::Ok { content_length })
    }

    pub(super) async fn actions_get_signed_url_range(
        &self,
        signed_url: String,
        start: u64,
        end: u64,
        max_bytes: u64,
    ) -> Result<SignedRangeResponse, GithubError> {
        // Never attach GitHub credentials to the signed blob origin, and never follow a
        // redirect away from it.
        let url = validate_signed_log_url(&signed_url)?;
        let mut response = signed_log_client()?
            .get(url)
            .header(header::USER_AGENT, USER_AGENT)
            .header(header::RANGE, format!("bytes={start}-{end}"))
            .send()
            .await
            .map_err(|e| GithubError::Network(e.to_string()))?;
        let status = response.status();
        if status == StatusCode::FORBIDDEN || status == StatusCode::GONE {
            return Ok(SignedRangeResponse::Expired);
        }
        if status == StatusCode::NOT_FOUND {
            return Ok(SignedRangeResponse::NotFound);
        }
        if status == StatusCode::OK {
            // Server ignored the Range header: stop without downloading the body.
            return Ok(SignedRangeResponse::IgnoredRange);
        }
        if status != StatusCode::PARTIAL_CONTENT {
            return Err(GithubError::Unexpected(format!(
                "signed log range GET returned HTTP {}",
                status.as_u16()
            )));
        }
        let content_range = response
            .headers()
            .get(header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        if !content_range_is(content_range.as_deref(), start, end) {
            // A 206 for other bytes than asked: stop without reading the body.
            return Ok(SignedRangeResponse::IgnoredRange);
        }
        let cap = usize::try_from(max_bytes).unwrap_or(usize::MAX);
        let mut bytes = Vec::with_capacity(cap.min(64 * 1024));
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| GithubError::Network(e.to_string()))?
        {
            let remaining = cap.saturating_sub(bytes.len());
            if remaining == 0 {
                break;
            }
            let take = chunk.len().min(remaining);
            bytes.extend_from_slice(&chunk[..take]);
            if bytes.len() >= cap {
                break;
            }
        }
        Ok(SignedRangeResponse::Partial {
            bytes,
            content_range,
        })
    }

    async fn rest_post_write(
        &self,
        url: &str,
        body: Option<serde_json::Value>,
    ) -> Result<super::Answer, GithubError> {
        let mut request = self
            .http
            .post(url)
            .bearer_auth(self.token())
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .header(header::USER_AGENT, USER_AGENT)
            .timeout(std::time::Duration::from_secs(
                comment_writes::WRITE_TIMEOUT_SECS,
            ));
        if let Some(json) = body {
            request = request.json(&json);
        }
        let response = request
            .send()
            .await
            .map_err(|e| comment_writes::unanswered(e.is_connect(), e.to_string()))?;
        let status = response.status();
        let headers = response.headers().clone();
        let text = response
            .text()
            .await
            .map_err(|e| GithubError::NoAnswer(e.to_string()))?;
        let answer = super::Answer {
            status,
            headers,
            body: text,
        };
        self.observe(&answer);
        if write_went_unanswered(status) {
            return Err(GithubError::NoAnswer(format!("HTTP {}", status.as_u16())));
        }
        Ok(answer)
    }
}

/// Whether an Actions write's HTTP status says GitHub may or may not have acted on it: a
/// gateway that gave up (502, 504) or a service that was unavailable (503). The command is then
/// `NoAnswer`, never sent again blindly.
fn write_went_unanswered(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
    )
}

/// The contents URL of a workflow file at a ref, with each path segment and the ref
/// percent-encoded (a ref like `feat/foo+bar#1` stays one query value).
fn workflow_file_url(
    repo: &RepoRef,
    path: &str,
    git_ref: &str,
) -> Result<reqwest::Url, GithubError> {
    let mut url = reqwest::Url::parse(API)
        .map_err(|e| GithubError::Unexpected(format!("invalid API URL: {e}")))?;
    url.path_segments_mut()
        .map_err(|()| GithubError::Unexpected("API URL cannot take a path".into()))?
        .pop_if_empty()
        .extend(["repos", repo.owner.as_str(), repo.name.as_str(), "contents"])
        .extend(path.split('/').filter(|segment| !segment.is_empty()));
    url.query_pairs_mut().append_pair("ref", git_ref);
    Ok(url)
}

/// Hosts GitHub serves job logs from: its own and the Azure blob storage behind Actions.
const SIGNED_LOG_HOST_SUFFIXES: [&str; 2] = [".githubusercontent.com", ".blob.core.windows.net"];
const SIGNED_LOG_HOSTS: [&str; 2] = ["github.com", "api.github.com"];

/// Checks a job log redirect before anything is sent to it: `https`, no user info, the default
/// port and a host GitHub serves logs from. Anything else is refused, so a redirect can never
/// send pard to an arbitrary origin.
pub(crate) fn validate_signed_log_url(location: &str) -> Result<reqwest::Url, GithubError> {
    let refuse = |why: &str| GithubError::Unexpected(format!("refusing job log URL: {why}"));
    let url = reqwest::Url::parse(location).map_err(|_| refuse("not a URL"))?;
    if url.scheme() != "https" {
        return Err(refuse("not https"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(refuse("carries user info"));
    }
    if url.port().is_some_and(|port| port != 443) {
        return Err(refuse("unexpected port"));
    }
    // An IP address never matches the host names below.
    let Some(host) = url.host_str() else {
        return Err(refuse("no host name"));
    };
    let host = host.to_ascii_lowercase();
    let allowed = SIGNED_LOG_HOSTS.contains(&host.as_str())
        || SIGNED_LOG_HOST_SUFFIXES
            .iter()
            .any(|suffix| host.len() > suffix.len() && host.ends_with(suffix));
    if !allowed {
        return Err(refuse("host is not GitHub's log storage"));
    }
    Ok(url)
}

/// A client for the signed log URL: no redirects followed and no GitHub credentials, which
/// stay on the API origin.
fn signed_log_client() -> Result<reqwest::Client, GithubError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| GithubError::Network(e.to_string()))
}

/// Whether a 206's `Content-Range` is exactly `bytes {start}-{end}/{total}` for the bytes asked,
/// with a known total past `end`.
fn content_range_is(header: Option<&str>, start: u64, end: u64) -> bool {
    let Some(rest) = header.and_then(|h| h.trim().strip_prefix("bytes ")) else {
        return false;
    };
    let Some((range, total)) = rest.split_once('/') else {
        return false;
    };
    let Some((first, last)) = range.split_once('-') else {
        return false;
    };
    let number = |text: &str| {
        (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse::<u64>().ok())
            .flatten()
    };
    match (number(first), number(last), number(total)) {
        (Some(first), Some(last), Some(total)) => first == start && last == end && total > end,
        _ => false,
    }
}

fn has_next_link(headers: &reqwest::header::HeaderMap) -> bool {
    has_next_page(headers.get(header::LINK).and_then(|v| v.to_str().ok()))
}

fn etag(headers: &reqwest::header::HeaderMap) -> Option<String> {
    headers
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

fn rest_error(answer: &super::Answer, what: &str) -> GithubError {
    match answer.status {
        StatusCode::UNAUTHORIZED => GithubError::Unauthorized,
        StatusCode::NOT_FOUND => GithubError::NotFound(what.to_string()),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            let retry_after_secs = answer
                .headers
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<i64>().ok());
            GithubError::RateLimited {
                retry_after_secs,
                reset_at: None,
            }
        }
        status => GithubError::Unexpected(format!(
            "HTTP {} for {what}: {}",
            status.as_u16(),
            answer.body
        )),
    }
}

#[derive(Deserialize)]
struct RestWorkflowsResponse {
    workflows: Vec<RestWorkflow>,
}

#[derive(Deserialize)]
struct RestWorkflow {
    id: u64,
    #[serde(default)]
    node_id: String,
    name: String,
    path: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    updated_at: String,
}

pub(crate) fn parse_workflows_page(
    body: &str,
    repo: &RepoRef,
    has_next: bool,
) -> Result<WorkflowsPage, GithubError> {
    let raw: RestWorkflowsResponse = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("invalid workflows JSON: {e}")))?;
    let workflows = raw
        .workflows
        .into_iter()
        .map(|w| Workflow {
            id: w.id,
            node_id: w.node_id,
            repo: repo.clone(),
            name: w.name,
            path: w.path,
            state: WorkflowState::parse(&w.state),
            dispatchable: false,
            html_url: w.html_url,
            updated_at: w.updated_at,
        })
        .collect();
    Ok(WorkflowsPage {
        workflows,
        has_next,
    })
}

#[derive(Deserialize)]
struct RestRunsResponse {
    workflow_runs: Vec<RestRun>,
}

#[derive(Deserialize)]
struct RestActor {
    #[serde(default)]
    login: String,
    #[serde(default)]
    avatar_url: String,
}

#[derive(Deserialize)]
struct RestRun {
    id: u64,
    #[serde(default)]
    node_id: String,
    workflow_id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    display_title: String,
    #[serde(default)]
    run_number: u64,
    #[serde(default = "default_attempt")]
    run_attempt: u32,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    head_sha: String,
    #[serde(default)]
    head_branch: Option<String>,
    #[serde(default)]
    event: String,
    #[serde(default)]
    actor: Option<RestActor>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    run_started_at: Option<String>,
    #[serde(default)]
    updated_at: String,
}

fn default_attempt() -> u32 {
    1
}

impl RestRun {
    fn into_model(self, repo: &RepoRef) -> WorkflowRun {
        let status = self
            .status
            .as_deref()
            .map(RunStatus::parse)
            .unwrap_or(RunStatus::Unknown);
        let conclusion = self.conclusion.as_deref().map(RunConclusion::parse);
        let workflow_name = self.name.clone();
        let name = if self.display_title.is_empty() {
            self.name
        } else {
            self.display_title
        };
        let completed_at = status
            .is_completed()
            .then(|| self.updated_at.clone())
            .filter(|s| !s.is_empty());
        let last_transition_at = parse_iso8601_ms(&self.updated_at)
            .or_else(|| self.run_started_at.as_deref().and_then(parse_iso8601_ms))
            .or_else(|| parse_iso8601_ms(&self.created_at))
            .unwrap_or(0);
        let (actor_login, actor_avatar_url) = match self.actor {
            Some(a) => (a.login, a.avatar_url),
            None => (String::new(), String::new()),
        };
        WorkflowRun {
            id: self.id,
            node_id: self.node_id,
            repo: repo.clone(),
            workflow_id: self.workflow_id,
            workflow_name,
            name,
            run_number: self.run_number,
            attempt: self.run_attempt.max(1),
            status,
            conclusion,
            head_sha: self.head_sha,
            head_branch: self.head_branch.unwrap_or_default(),
            event: self.event,
            actor_login,
            actor_avatar_url,
            html_url: self.html_url,
            created_at: self.created_at,
            started_at: self.run_started_at,
            updated_at: self.updated_at,
            completed_at,
            last_transition_at,
            last_active_observed_at: None,
        }
    }
}

pub(crate) fn parse_runs_page(
    body: &str,
    repo: &RepoRef,
    has_next: bool,
) -> Result<WorkflowRunsPage, GithubError> {
    let raw: RestRunsResponse = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("invalid workflow runs JSON: {e}")))?;
    let runs = raw
        .workflow_runs
        .into_iter()
        .map(|r| r.into_model(repo))
        .collect();
    Ok(WorkflowRunsPage { runs, has_next })
}

#[derive(Deserialize)]
struct RestJobsResponse {
    jobs: Vec<RestJob>,
}

#[derive(Deserialize)]
struct RestJob {
    id: u64,
    #[serde(default)]
    run_id: Option<u64>,
    #[serde(default)]
    run_attempt: Option<u32>,
    name: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    started_at: Option<String>,
    #[serde(default)]
    completed_at: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    steps: Vec<RestStep>,
}

#[derive(Deserialize)]
struct RestStep {
    number: u32,
    name: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    started_at: Option<String>,
    #[serde(default)]
    completed_at: Option<String>,
}

/// A run's jobs page answer: `304` is free and changes nothing (Issue #31 Proof A measured
/// `core.used +0`); `200` costs one REST request and carries the page's ETag.
fn parse_run_jobs_answer(
    answer: &super::Answer,
    query: &RunJobsQuery,
) -> Result<Metered<Conditional<RunJobsPage>>, GithubError> {
    if answer.status == StatusCode::NOT_MODIFIED {
        return Ok(Metered {
            value: Conditional::NotModified,
            usage: Usage::NONE,
        });
    }
    if !answer.status.is_success() {
        return Err(rest_error(
            answer,
            &format!(
                "{} run {} attempt {}",
                query.repo.full_name(),
                query.run_id,
                query.attempt
            ),
        ));
    }
    let page = parse_jobs_page(
        &answer.body,
        &query.repo,
        query.run_id,
        query.attempt,
        has_next_link(&answer.headers),
    )?;
    Ok(Metered {
        value: Conditional::Modified {
            value: page,
            etag: etag(&answer.headers),
        },
        usage: Usage::rest(1),
    })
}

pub(crate) fn parse_jobs_page(
    body: &str,
    repo: &RepoRef,
    run_id: u64,
    attempt: u32,
    has_next: bool,
) -> Result<RunJobsPage, GithubError> {
    let raw: RestJobsResponse = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("invalid jobs JSON: {e}")))?;
    let jobs = raw
        .jobs
        .into_iter()
        .map(|j| {
            let mut steps: Vec<JobStep> = j
                .steps
                .into_iter()
                .map(|s| JobStep {
                    number: s.number,
                    name: s.name,
                    status: RunStatus::parse(&s.status),
                    conclusion: s.conclusion.as_deref().map(RunConclusion::parse),
                    started_at: s.started_at,
                    completed_at: s.completed_at,
                })
                .collect();
            steps.sort_by_key(|s| s.number);
            WorkflowJob {
                id: j.id,
                run_id: j.run_id.unwrap_or(run_id),
                run_attempt: j.run_attempt.unwrap_or(attempt),
                repo: repo.clone(),
                name: j.name,
                status: RunStatus::parse(&j.status),
                conclusion: j.conclusion.as_deref().map(RunConclusion::parse),
                started_at: j.started_at,
                completed_at: j.completed_at,
                html_url: j.html_url,
                steps,
            }
        })
        .collect();
    Ok(RunJobsPage { jobs, has_next })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_redirect_must_be_https_to_github_log_storage() {
        for good in [
            "https://pipelines.actions.githubusercontent.com/abc/logs/1?sig=x",
            "https://productionresultssa1.blob.core.windows.net/actions-results/x.txt?sv=1",
            "https://github.com/kuxyy/pard/logs",
            "https://api.github.com/x",
        ] {
            assert!(validate_signed_log_url(good).is_ok(), "{good} is GitHub's");
        }
        for bad in [
            "http://pipelines.actions.githubusercontent.com/x",
            "https://evil.com/x",
            "https://githubusercontent.com.evil.com/x",
            "https://evilgithubusercontent.com/x",
            "https://user:pw@pipelines.actions.githubusercontent.com/x",
            "https://pipelines.actions.githubusercontent.com:8443/x",
            "https://10.0.0.1/x",
            "ftp://github.com/x",
            "not a url",
        ] {
            assert!(
                validate_signed_log_url(bad).is_err(),
                "{bad} must be refused"
            );
        }
    }

    #[test]
    fn a_partial_answer_must_name_exactly_the_bytes_asked() {
        assert!(content_range_is(
            Some("bytes 43717-45764/45765"),
            43717,
            45764
        ));
        assert!(!content_range_is(Some("bytes 0-45764/45765"), 43717, 45764));
        assert!(!content_range_is(
            Some("bytes 43717-45763/45765"),
            43717,
            45764
        ));
        assert!(!content_range_is(Some("bytes 43717-45764/*"), 43717, 45764));
        assert!(!content_range_is(
            Some("bytes 43717-45764/45764"),
            43717,
            45764
        ));
        assert!(!content_range_is(
            Some("items 43717-45764/45765"),
            43717,
            45764
        ));
        assert!(!content_range_is(
            Some("bytes +43717-45764/45765"),
            43717,
            45764
        ));
        assert!(!content_range_is(None, 43717, 45764));
    }

    #[test]
    fn a_workflow_file_ref_and_path_are_percent_encoded() {
        let url = workflow_file_url(
            &RepoRef::new("kuxyy", "pard"),
            "/.github/workflows/re lease.yml",
            "feat/foo+bar#1",
        )
        .unwrap();
        assert_eq!(
            url.as_str(),
            "https://api.github.com/repos/kuxyy/pard/contents/.github/workflows/re%20lease.yml?ref=feat%2Ffoo%2Bbar%231"
        );
        assert_eq!(
            url.query_pairs().next().map(|(_, v)| v.into_owned()),
            Some("feat/foo+bar#1".into())
        );
    }

    fn jobs_query() -> RunJobsQuery {
        RunJobsQuery {
            repo: RepoRef::new("kuxyy", "pard"),
            run_id: 7,
            attempt: 2,
            page: 1,
            etag: Some("\"jobs-1\"".into()),
        }
    }

    #[test]
    fn an_unchanged_run_jobs_page_is_a_free_304() {
        let answer = super::super::Answer {
            status: StatusCode::NOT_MODIFIED,
            headers: header::HeaderMap::new(),
            body: String::new(),
        };
        let parsed = parse_run_jobs_answer(&answer, &jobs_query()).unwrap();
        assert_eq!(parsed.usage, Usage::NONE);
        assert_eq!(parsed.value, Conditional::NotModified);
    }

    #[test]
    fn a_changed_run_jobs_page_costs_one_rest_request_and_carries_its_etag() {
        let mut headers = header::HeaderMap::new();
        headers.insert(header::ETAG, header::HeaderValue::from_static("\"jobs-2\""));
        let answer = super::super::Answer {
            status: StatusCode::OK,
            headers,
            body: r#"{"total_count":1,"jobs":[{"id":11,"name":"build","status":"in_progress",
                "steps":[{"number":1,"name":"checkout","status":"completed","conclusion":"success"}]}]}"#
                .into(),
        };
        let parsed = parse_run_jobs_answer(&answer, &jobs_query()).unwrap();
        assert_eq!(parsed.usage, Usage::rest(1));
        let Conditional::Modified { value, etag } = parsed.value else {
            panic!("expected a 200 page");
        };
        assert_eq!(etag.as_deref(), Some("\"jobs-2\""));
        assert!(!value.has_next);
        assert_eq!(value.jobs.len(), 1);
        assert_eq!((value.jobs[0].run_id, value.jobs[0].run_attempt), (7, 2));
        assert_eq!(value.jobs[0].steps[0].name, "checkout");
    }

    #[test]
    fn a_503_on_an_actions_write_is_no_answer() {
        assert!(write_went_unanswered(StatusCode::SERVICE_UNAVAILABLE));
        assert!(write_went_unanswered(StatusCode::BAD_GATEWAY));
        assert!(write_went_unanswered(StatusCode::GATEWAY_TIMEOUT));
        assert!(!write_went_unanswered(StatusCode::INTERNAL_SERVER_ERROR));
        assert!(!write_went_unanswered(StatusCode::NO_CONTENT));
    }
}
