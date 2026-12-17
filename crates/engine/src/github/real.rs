//! The real GitHub adapter (architecture rule 2): the only module that uses the HTTP client.
//!
//! [`RealGithub`] implements the port. Reading GitHub's answers (bodies, status codes and
//! headers) is done by pure functions tested offline with fixed answers; the HTTP calls are a
//! thin layer on top, proven against GitHub by `scripts/proof/read_issues.rs`.
//!
//! What a call costs: a REST request is 1, a `304` is free; a GraphQL query asks for its own
//! `rateLimit { cost }`. Every answer, REST or GraphQL and failed ones too, also carries the
//! `x-ratelimit-*` headers of its limit; the latest reading per limit is kept for
//! [`Github::rate_limits`].
//!
//! Project items are read with REST, which needs the Project's owner, number and field ids; the
//! engine knows a Project by its `node_id`. One GraphQL query per Project finds them, once per
//! run (1 point), and the answer is kept in memory.

mod actions;
pub mod auth;
mod batch;
mod comment_writes;
mod files;
pub(crate) mod issue_fields;
mod notifications;
mod planning;
mod project_copy;
mod project_writes;
mod prs;
mod releases;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Mutex, RwLock};

use reqwest::StatusCode;
use reqwest::header::{self, HeaderMap};
use serde::Deserialize;

use super::{
    AvailablePage, AvailableProject, AvailableRepo, BatchIssueMutation, BatchIssueResults,
    BatchItemMutation, BatchItemResults, BoxFuture, COMMENTS_PER_PAGE, CommentsPage, CommentsQuery,
    Conditional, CreatedIssueQuery, Github, GithubError, ISSUES_PER_PAGE, IssueAssigneeChange,
    IssueEdit, IssueLabelChange, IssuePlanningChange, IssuesPage, IssuesQuery, ItemFieldChange,
    LINKS_PER_PAGE, LinksBatch, LinksBatchItem, LinksPage, LinksQuery, MUTATION_POINTS, Metered,
    NewIssue, PROJECT_ITEMS_PER_PAGE, ProjectAdd, ProjectItemsPage, ProjectItemsQuery, RateReading,
    RateResource, Usage, Viewer, links_batch_usage,
};
use super::{CommentEdit, IssueCommentsQuery, NewComment, PostedComment};
use super::{CopyAnswer, CopyQuery, CopyableProjects};
use super::{
    CreatedProject, CreatedProjectQuery, DeleteRefRequest, FieldOptions, MergePrRequest, NewField,
    NewPrReview, NewProject, PrDetailCollectionPage, PrDetailQuery, PrHeadChecks, PullRequestsPage,
    PullRequestsQuery, ReadmeChange, RepositoryLink, SubmittedPrReview,
};
use crate::clock::Timestamp;
use crate::model::{
    Assignee, Comment, FieldIteration, FieldOption, IssuePlanning, IssueState, Label, ProjectField,
    ProjectFieldType, ProjectView, ProjectWorkflow, RemoteIssue, RemoteIssueLinks, RemoteProject,
    RemoteProjectItem, RepoIssueOptions, RepoRef, ViewLayout, ViewSort,
};

use crate::planning::RepoPlanning;

const API: &str = "https://api.github.com";
const API_VERSION: &str = "2022-11-28";
/// GitHub refuses requests without a `User-Agent`.
const USER_AGENT: &str = concat!("pard/", env!("CARGO_PKG_VERSION"));

/// The real GitHub, reached with the signed-in user's token.
pub struct RealGithub {
    http: reqwest::Client,
    token: RwLock<String>,
    /// Project `node_id` → where its REST items live and which fields to ask for.
    layouts: Mutex<HashMap<String, ProjectLayout>>,
    /// The latest `x-ratelimit-*` reading of each limit.
    rates: Mutex<BTreeMap<RateResource, RateReading>>,
    /// Repository `owner/name` → its `node_id`, which `createIssue` takes. Found once per run.
    repo_ids: Mutex<HashMap<String, String>>,
    /// Repository `owner/name` → its labels and assignable users with GraphQL ids. Found once per
    /// run, read again when a requested label is missing and after GitHub does not find an id in
    /// a write ([`RealGithub::forget_ids`]).
    repo_options: Mutex<HashMap<String, issue_fields::CachedRepoOptions>>,
    /// Lowercase user login → GraphQL `node_id`. Filled from `repo_options` and `user(login:)`.
    user_ids: Mutex<HashMap<String, String>>,
    /// The signed-in user's login, which the lookup of a create lists by. Found once per run.
    login: Mutex<Option<String>>,
    /// What lookups spent in calls that then failed, until `take_unreported_usage`.
    unreported: Mutex<Usage>,
    /// Tests only: GraphQL answers given in order instead of asking GitHub.
    #[cfg(test)]
    script: Mutex<Option<Script>>,
}

/// What the id lookups of one request have done so far. What [`Lookups::report`] did not hand
/// to an answer when this is dropped, as on any error, is left in the adapter's `unreported`.
struct Lookups<'a> {
    unreported: &'a Mutex<Usage>,
    usage: Usage,
    /// Repositories whose catalog was read for this request: another miss does not read it again.
    read: BTreeSet<String>,
    /// Lowercase logins GitHub has no user for.
    unknown_users: BTreeSet<String>,
}

impl Lookups<'_> {
    fn spend(&mut self, usage: Usage) {
        self.usage = self.usage.plus(usage);
    }

    /// The cost, for the answer of a call that succeeded to carry.
    fn report(mut self) -> Usage {
        std::mem::replace(&mut self.usage, Usage::NONE)
    }
}

impl Drop for Lookups<'_> {
    fn drop(&mut self) {
        if let Ok(mut unreported) = self.unreported.lock() {
            *unreported = unreported.plus(self.usage);
        }
    }
}

/// What a test's adapter answers and was asked.
#[cfg(test)]
#[derive(Default)]
struct Script {
    answers: std::collections::VecDeque<String>,
    asked: Vec<serde_json::Value>,
}

impl RealGithub {
    pub fn new(token: String) -> RealGithub {
        RealGithub {
            http: reqwest::Client::new(),
            token: RwLock::new(token),
            layouts: Mutex::new(HashMap::new()),
            rates: Mutex::new(BTreeMap::new()),
            repo_ids: Mutex::new(HashMap::new()),
            repo_options: Mutex::new(HashMap::new()),
            user_ids: Mutex::new(HashMap::new()),
            login: Mutex::new(None),
            unreported: Mutex::new(Usage::NONE),
            #[cfg(test)]
            script: Mutex::new(None),
        }
    }

    /// The next scripted answer, when the test set any. A script that ran out answers an error,
    /// so a test never reaches the network.
    #[cfg(test)]
    fn scripted(&self, variables: &serde_json::Value) -> Option<Result<Answer, GithubError>> {
        let mut script = self.script.lock().ok()?;
        let script = script.as_mut()?;
        script.asked.push(variables.clone());
        Some(match script.answers.pop_front() {
            Some(body) => Ok(Answer {
                status: StatusCode::OK,
                headers: HeaderMap::new(),
                body,
            }),
            None => Err(GithubError::Unexpected("the script ran out".into())),
        })
    }

    /// After a refresh: the old token stops working.
    pub fn set_token(&self, token: String) {
        if let Ok(mut current) = self.token.write() {
            *current = token;
        }
    }

    fn known_layout(&self, project_id: &str) -> Option<ProjectLayout> {
        self.layouts.lock().ok()?.get(project_id).cloned()
    }

    fn remember_layout(&self, project_id: &str, layout: Option<ProjectLayout>) {
        if let Ok(mut layouts) = self.layouts.lock() {
            match layout {
                Some(layout) => layouts.insert(project_id.to_string(), layout),
                None => layouts.remove(project_id),
            };
        }
    }

    /// The Project's REST path and field ids, from memory or from one GraphQL query.
    async fn layout(&self, project_id: &str) -> Result<Metered<ProjectLayout>, GithubError> {
        if let Some(layout) = self.known_layout(project_id) {
            return Ok(Metered {
                value: layout,
                usage: Usage::NONE,
            });
        }
        let answer = self
            .graphql(PROJECT_QUERY, serde_json::json!({ "id": project_id }))
            .await?;
        let layout = read_graphql(&answer, project_id, |body| {
            parse_project_layout(body, project_id)
        })?;
        self.remember_layout(project_id, Some(layout.value.clone()));
        Ok(layout)
    }

    /// A conditional `GET` of one of the Project's REST paths, found from its layout (from
    /// memory, or 1 GraphQL point): `304` is free, `200` costs 1 REST request. When `update_title`
    /// is true (`GET .../projectsV2/{n}`), a `200` also refreshes the cached layout's `title` from
    /// the JSON body at no GraphQL cost (api-proof.md, Issue #31).
    async fn probe_project_path(
        &self,
        project_id: &str,
        path: impl FnOnce(&ProjectLayout) -> String,
        etag: Option<String>,
        update_title: bool,
    ) -> Result<Metered<Conditional<()>>, GithubError> {
        let mut layout = self.layout(project_id).await?;
        let answer = self.rest_get(&path(&layout.value), etag.as_deref()).await?;
        if answer.status == StatusCode::NOT_MODIFIED {
            return Ok(Metered {
                value: Conditional::NotModified,
                usage: layout.usage,
            });
        }
        if !answer.status.is_success() {
            // The Project may have moved or lost its access: find it again next time.
            self.remember_layout(project_id, None);
            return Err(error_for(answer.status, &answer.headers, project_id));
        }
        if update_title
            && let Some(title) = parse_project_probe_title(&answer.body)
            && title != layout.value.project.title
        {
            layout.value.project.title = title;
            self.remember_layout(project_id, Some(layout.value));
        }
        Ok(Metered {
            value: Conditional::Modified {
                value: (),
                etag: header_text(&answer.headers, "etag").map(str::to_string),
            },
            usage: layout.usage.plus(Usage::rest(1)),
        })
    }

    fn token(&self) -> String {
        self.token.read().map(|t| t.clone()).unwrap_or_default()
    }

    async fn rest_get(
        &self,
        path_and_query: &str,
        etag: Option<&str>,
    ) -> Result<Answer, GithubError> {
        let mut request = self
            .http
            .get(format!("{API}/{path_and_query}"))
            .bearer_auth(self.token())
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .header(header::USER_AGENT, USER_AGENT);
        if let Some(etag) = etag {
            request = request.header(header::IF_NONE_MATCH, etag);
        }
        let answer = send(request).await?;
        self.observe(&answer);
        Ok(answer)
    }

    async fn graphql(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<Answer, GithubError> {
        #[cfg(test)]
        if let Some(answer) = self.scripted(&variables) {
            return answer;
        }
        let request = self
            .http
            .post(format!("{API}/graphql"))
            .bearer_auth(self.token())
            .header(header::USER_AGENT, USER_AGENT)
            .json(&serde_json::json!({ "query": query, "variables": variables }));
        let answer = send(request).await?;
        self.observe(&answer);
        Ok(answer)
    }

    /// A GraphQL write: waits at most WRITE_TIMEOUT_SECS for its answer, and tells a request
    /// that never left (Network) from one whose answer was lost (NoAnswer).
    async fn graphql_write(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<Answer, GithubError> {
        #[cfg(test)]
        if let Some(answer) = self.scripted(&variables) {
            return answer;
        }
        let request = self
            .http
            .post(format!("{API}/graphql"))
            .bearer_auth(self.token())
            .header(header::USER_AGENT, USER_AGENT)
            .timeout(std::time::Duration::from_secs(
                comment_writes::WRITE_TIMEOUT_SECS,
            ))
            .json(&serde_json::json!({ "query": query, "variables": variables }));
        let response = request
            .send()
            .await
            .map_err(|e| comment_writes::unanswered(e.is_connect(), e.to_string()))?;
        let status = response.status();
        let headers = response.headers().clone();
        let body = response
            .text()
            .await
            .map_err(|e| GithubError::NoAnswer(e.to_string()))?;
        let answer = Answer {
            status,
            headers,
            body,
        };
        self.observe(&answer);
        Ok(answer)
    }

    /// A repository's `node_id`, from memory or from one GraphQL query (1 point).
    async fn repo_id(&self, repo: &RepoRef) -> Result<Metered<String>, GithubError> {
        let key = repo.full_name();
        if let Some(id) = self
            .repo_ids
            .lock()
            .ok()
            .and_then(|ids| ids.get(&key).cloned())
        {
            return Ok(Metered {
                value: id,
                usage: Usage::NONE,
            });
        }
        let variables = serde_json::json!({ "owner": repo.owner, "name": repo.name });
        let answer = self.graphql(REPO_ID_QUERY, variables).await?;
        let id = read_graphql(&answer, &key, |body| parse_repo_id(body, &key))?;
        if let Ok(mut ids) = self.repo_ids.lock() {
            ids.insert(key, id.value.clone());
        }
        Ok(id)
    }

    /// The signed-in user's login, from memory or from `viewer` (1 point).
    async fn login(&self) -> Result<Metered<String>, GithubError> {
        if let Some(login) = self.login.lock().ok().and_then(|l| l.clone()) {
            return Ok(Metered {
                value: login,
                usage: Usage::NONE,
            });
        }
        let viewer = self.viewer().await?;
        if let Ok(mut login) = self.login.lock() {
            *login = Some(viewer.value.login.clone());
        }
        Ok(Metered {
            value: viewer.value.login,
            usage: viewer.usage,
        })
    }

    /// A repository's labels and assignable users (with GraphQL ids), from memory or paged
    /// independently via GraphQL until both connections finish (1 point per page).
    async fn cached_repo_options(
        &self,
        repo: &RepoRef,
        force_refresh: bool,
        lookups: &mut Lookups<'_>,
    ) -> Result<issue_fields::CachedRepoOptions, GithubError> {
        let key = repo.full_name();
        if !force_refresh
            && let Some(options) = self
                .repo_options
                .lock()
                .ok()
                .and_then(|map| map.get(&key).cloned())
        {
            return Ok(options);
        }
        lookups.read.insert(key.clone());
        let mut all_labels = Vec::new();
        let mut all_assignees = Vec::new();
        let mut labels_after: Option<String> = None;
        let mut assignees_after: Option<String> = None;
        let mut seen_label_cursors = std::collections::HashSet::new();
        let mut seen_assignee_cursors = std::collections::HashSet::new();
        let mut include_labels = true;
        let mut include_assignees = true;

        while include_labels || include_assignees {
            let variables = issue_fields::repo_options_variables(
                repo,
                labels_after.as_deref(),
                include_labels,
                assignees_after.as_deref(),
                include_assignees,
            );
            let answer = self
                .graphql(issue_fields::REPO_OPTIONS_QUERY, variables)
                .await?;
            let page = read_lookup(&answer, &key, lookups, |body| {
                issue_fields::parse_repo_options_page(body, repo)
            })?;
            all_labels.extend(page.labels);
            all_assignees.extend(page.assignees);
            labels_after = page
                .labels_end_cursor
                .filter(|next| seen_label_cursors.insert(next.clone()));
            include_labels = labels_after.is_some();
            assignees_after = page
                .assignees_end_cursor
                .filter(|next| seen_assignee_cursors.insert(next.clone()));
            include_assignees = assignees_after.is_some();
        }

        let merged = issue_fields::finalize_repo_options(repo.clone(), all_labels, all_assignees);
        if let Ok(mut users) = self.user_ids.lock() {
            for user in &merged.assignees {
                users.insert(user.login.to_lowercase(), user.id.clone());
            }
        }
        if let Ok(mut map) = self.repo_options.lock() {
            map.insert(key, merged.clone());
        }
        Ok(merged)
    }

    fn lookups(&self) -> Lookups<'_> {
        Lookups {
            unreported: &self.unreported,
            usage: Usage::NONE,
            read: BTreeSet::new(),
            unknown_users: BTreeSet::new(),
        }
    }

    /// Resolves label names in `repo` to GraphQL label `node_id`s, reading the repository's
    /// catalog again, once per request, when a name is not in the copy in memory.
    async fn resolve_label_ids(
        &self,
        repo: &RepoRef,
        names: &[String],
        lookups: &mut Lookups<'_>,
    ) -> Result<Vec<String>, GithubError> {
        let key = repo.full_name();
        let lookup = |opts: &issue_fields::CachedRepoOptions| {
            names
                .iter()
                .map(|name| {
                    opts.labels
                        .iter()
                        .find(|l| l.name.eq_ignore_ascii_case(name))
                        .map(|l| l.id.clone())
                        .ok_or_else(|| GithubError::NotFound(format!("label {name} in {key}")))
                })
                .collect::<Result<Vec<_>, _>>()
        };
        let cached = self.cached_repo_options(repo, false, lookups).await?;
        match lookup(&cached) {
            // Came from memory: the label may have been created since.
            Err(_) if !lookups.read.contains(&key) => {
                lookup(&self.cached_repo_options(repo, true, lookups).await?)
            }
            found => found,
        }
    }

    /// Resolves user logins to GraphQL user `node_id`s, using `repo`'s assignable users first
    /// and falling back to `user(login:)` for logins outside the first 100.
    async fn resolve_assignee_ids(
        &self,
        repo: &RepoRef,
        logins: &[String],
        lookups: &mut Lookups<'_>,
    ) -> Result<Vec<String>, GithubError> {
        let mut ids = Vec::with_capacity(logins.len());
        let mut repo_loaded = false;
        for login in logins {
            let key = login.to_lowercase();
            let what = format!("user {login}");
            if let Some(id) = self.known_user(&key) {
                ids.push(id);
                continue;
            }
            if !repo_loaded {
                self.cached_repo_options(repo, false, lookups).await?;
                repo_loaded = true;
                if let Some(id) = self.known_user(&key) {
                    ids.push(id);
                    continue;
                }
            }
            if lookups.unknown_users.contains(&key) {
                return Err(GithubError::NotFound(what));
            }
            let answer = self
                .graphql(
                    issue_fields::USER_ID_QUERY,
                    serde_json::json!({ "login": login }),
                )
                .await?;
            let user = match read_lookup(&answer, &what, lookups, |body| {
                issue_fields::parse_user_id(body, login)
            }) {
                Ok(user) => user,
                Err(error) => {
                    if matches!(error, GithubError::NotFound(_)) {
                        lookups.unknown_users.insert(key);
                    }
                    return Err(error);
                }
            };
            if let Ok(mut users) = self.user_ids.lock() {
                users.insert(user.login.to_lowercase(), user.id.clone());
                users.insert(key, user.id.clone());
            }
            ids.push(user.id);
        }
        Ok(ids)
    }

    fn known_user(&self, lowercase_login: &str) -> Option<String> {
        self.user_ids.lock().ok()?.get(lowercase_login).cloned()
    }

    /// GitHub did not find an id a write named: a label deleted and made again, or a login taken
    /// over, keeps its name under a new id. The next write of that name asks again.
    fn forget_ids(&self, repo: &RepoRef, logins: &[String]) {
        if let Ok(mut map) = self.repo_options.lock() {
            map.remove(&repo.full_name());
        }
        if let Ok(mut users) = self.user_ids.lock() {
            for login in logins {
                users.remove(&login.to_lowercase());
            }
        }
    }

    /// Keeps the answer's rate-limit reading, if it has one.
    fn observe(&self, answer: &Answer) {
        if let Some(reading) = rate_reading(&answer.headers)
            && let Ok(mut rates) = self.rates.lock()
        {
            rates.insert(reading.resource, reading);
        }
    }
}

/// What came back, before it is read.
struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

async fn send(request: reqwest::RequestBuilder) -> Result<Answer, GithubError> {
    let response = request
        .send()
        .await
        .map_err(|e| GithubError::Network(e.to_string()))?;
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .text()
        .await
        .map_err(|e| GithubError::Network(e.to_string()))?;
    Ok(Answer {
        status,
        headers,
        body,
    })
}

fn header_text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Turns a failed status into the port's error. `what` names the thing asked for.
pub(crate) fn error_for(status: StatusCode, headers: &HeaderMap, what: &str) -> GithubError {
    let number = |name: &str| header_text(headers, name).and_then(|v| v.trim().parse::<i64>().ok());
    let limited = status == StatusCode::TOO_MANY_REQUESTS
        || (status == StatusCode::FORBIDDEN
            && (number("retry-after").is_some() || number("x-ratelimit-remaining") == Some(0)));
    if limited {
        // ADR-0004 point 4: `retry-after` first, else the reset time of the hourly limit.
        return GithubError::RateLimited {
            retry_after_secs: number("retry-after"),
            reset_at: number("x-ratelimit-reset").map(|secs| Timestamp(secs * 1000)),
        };
    }
    match status {
        StatusCode::UNAUTHORIZED => GithubError::Unauthorized,
        StatusCode::NOT_FOUND => GithubError::NotFound(what.to_string()),
        // GitHub's own trouble (502 and 503 happen): worth trying again, like a lost network.
        other if other.is_server_error() => {
            GithubError::Network(format!("{what}: HTTP {}", other.as_u16()))
        }
        other => GithubError::Unexpected(format!("{what}: HTTP {}", other.as_u16())),
    }
}

/// Reads a GraphQL answer with `parse`, after its status: a failed status is [`error_for`]. A
/// `RATE_LIMITED` error in a `200` gets its wait from the headers, as a `429` would.
fn read_graphql<T>(
    answer: &Answer,
    what: &str,
    parse: impl FnOnce(&str) -> Result<T, GithubError>,
) -> Result<T, GithubError> {
    if !answer.status.is_success() {
        return Err(error_for(answer.status, &answer.headers, what));
    }
    parse(&answer.body).map_err(|error| match error {
        GithubError::RateLimited { .. } => {
            error_for(StatusCode::TOO_MANY_REQUESTS, &answer.headers, what)
        }
        other => other,
    })
}

/// Reads a lookup's answer and counts its cost. An id not found comes with the error alone:
/// the query's one point was spent all the same.
fn read_lookup<T>(
    answer: &Answer,
    what: &str,
    lookups: &mut Lookups<'_>,
    parse: impl FnOnce(&str) -> Result<Metered<T>, GithubError>,
) -> Result<T, GithubError> {
    match read_graphql(answer, what, parse) {
        Ok(found) => {
            lookups.spend(found.usage);
            Ok(found.value)
        }
        Err(error) => {
            if matches!(error, GithubError::NotFound(_)) {
                lookups.spend(Usage::graphql(1));
            }
            Err(error)
        }
    }
}

/// Reads the `x-ratelimit-*` headers. `None` when one is missing or the limit is neither REST
/// (`core`) nor GraphQL.
pub(crate) fn rate_reading(headers: &HeaderMap) -> Option<RateReading> {
    let number = |name: &str| header_text(headers, name)?.trim().parse::<u32>().ok();
    let resource = match header_text(headers, "x-ratelimit-resource")?.trim() {
        "core" => RateResource::Rest,
        "graphql" => RateResource::Graphql,
        _ => return None,
    };
    let reset: i64 = header_text(headers, "x-ratelimit-reset")?
        .trim()
        .parse()
        .ok()?;
    Some(RateReading {
        resource,
        limit: number("x-ratelimit-limit")?,
        remaining: number("x-ratelimit-remaining")?,
        used: number("x-ratelimit-used")?,
        reset_at: Timestamp(reset.saturating_mul(1000)),
    })
}

/// True when the `Link` header points to a next page.
pub(crate) fn has_next_page(link: Option<&str>) -> bool {
    link.is_some_and(|l| l.split(',').any(|part| part.contains("rel=\"next\"")))
}

#[derive(Deserialize)]
struct RestIssue {
    node_id: String,
    number: u64,
    title: String,
    body: Option<String>,
    state: String,
    labels: Vec<RestLabel>,
    #[serde(default)]
    assignees: Vec<RestAssignee>,
    updated_at: String,
    /// Present only on pull requests, which the issues list also returns.
    pull_request: Option<serde_json::Value>,
    #[serde(default)]
    status: Option<planning::RestStatus>,
    #[serde(default)]
    milestone: Option<planning::RestMilestone>,
    #[serde(default)]
    issue_field_values: Option<Vec<planning::RestIssueField>>,
}

#[derive(Deserialize)]
struct RestLabel {
    name: String,
    #[serde(default)]
    color: Option<String>,
}

#[derive(Deserialize)]
struct RestAssignee {
    login: String,
    #[serde(default)]
    avatar_url: Option<String>,
}

fn labels(rest: Vec<RestLabel>) -> Vec<Label> {
    rest.into_iter()
        .map(|l| Label {
            name: l.name,
            color: l.color.unwrap_or_default(),
        })
        .collect()
}

fn assignees(rest: Vec<RestAssignee>) -> Vec<Assignee> {
    rest.into_iter()
        .map(|a| Assignee {
            login: a.login,
            avatar_url: a.avatar_url.unwrap_or_default(),
        })
        .collect()
}

fn issue_state(state: &str) -> IssueState {
    if state == "closed" {
        IssueState::Closed
    } else {
        IssueState::Open
    }
}

/// Reads a page of `GET /repos/{owner}/{repo}/issues`, leaving pull requests out of `issues`.
/// They still count in `listed` and `newest`. `has_next` and `last_page` come from the `Link`
/// header, so they are left `false` and `None` here.
pub(crate) fn parse_issues(body: &str, repo: &RepoRef) -> Result<IssuesPage, GithubError> {
    let issues: Vec<RestIssue> = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("issues of {}: {e}", repo.full_name())))?;
    let listed = issues.iter().map(|i| i.node_id.clone()).collect();
    let newest = issues.iter().map(|i| &i.updated_at).max().cloned();
    let issues = issues
        .into_iter()
        .filter(|i| i.pull_request.is_none())
        .map(|i| RemoteIssue {
            node_id: i.node_id,
            repo: repo.clone(),
            number: i.number,
            title: i.title,
            body: i.body.unwrap_or_default(),
            state: issue_state(&i.state),
            labels: labels(i.labels),
            assignees: assignees(i.assignees),
            updated_at: i.updated_at,
            planning: planning::from_rest(i.status, i.milestone, i.issue_field_values),
        })
        .collect();
    Ok(IssuesPage {
        issues,
        listed,
        newest,
        has_next: false,
        last_page: None,
    })
}

/// The path and query of one page of a repository's issues, oldest update first.
pub(crate) fn issues_path(query: &IssuesQuery) -> String {
    let mut path = format!(
        "repos/{}/{}/issues?state=all&sort=updated&direction=asc&per_page={ISSUES_PER_PAGE}&page={}",
        query.repo.owner, query.repo.name, query.page
    );
    if let Some(since) = &query.since {
        path.push_str("&since=");
        path.push_str(since);
    }
    path
}

#[derive(Deserialize)]
struct RestComment {
    node_id: String,
    id: u64,
    /// `null` for some deleted accounts; GitHub shows them as `ghost`.
    user: Option<RestAssignee>,
    body: Option<String>,
    created_at: String,
    updated_at: String,
    /// `https://api.github.com/repos/{owner}/{repo}/issues/{number}`, for issues and pull
    /// requests alike.
    issue_url: String,
    /// `https://github.com/{owner}/{repo}/issues/{number}#issuecomment-…`, or `/pull/` on a
    /// pull request.
    #[serde(default)]
    html_url: String,
}

/// Reads a page of `GET /repos/{owner}/{repo}/issues/comments`, leaving comments on pull requests
/// out of `comments`: they are told apart only by the `/pull/` in their `html_url`. They still
/// count in `listed` and `newest`. `has_next` and `last_page` come from the `Link` header, so
/// they are left `false` and `None` here.
pub(crate) fn parse_comments(body: &str, repo: &RepoRef) -> Result<CommentsPage, GithubError> {
    let unexpected =
        |e: String| GithubError::Unexpected(format!("comments of {}: {e}", repo.full_name()));
    let comments: Vec<RestComment> =
        serde_json::from_str(body).map_err(|e| unexpected(e.to_string()))?;
    let listed = comments.iter().map(|c| c.node_id.clone()).collect();
    let newest = comments.iter().map(|c| &c.updated_at).max().cloned();
    let mut parsed = Vec::with_capacity(comments.len());
    for c in comments {
        if c.html_url.contains("/pull/") {
            continue;
        }
        let issue_number = c
            .issue_url
            .rsplit('/')
            .next()
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| unexpected(format!("{} names no issue number", c.issue_url)))?;
        let (author_login, author_avatar_url) = match c.user {
            Some(user) => (user.login, user.avatar_url.unwrap_or_default()),
            None => ("ghost".to_string(), String::new()),
        };
        parsed.push(Comment {
            node_id: c.node_id,
            database_id: c.id,
            repo: repo.clone(),
            issue_number,
            author_login,
            author_avatar_url,
            body: c.body.unwrap_or_default(),
            created_at: c.created_at,
            updated_at: c.updated_at,
        });
    }
    Ok(CommentsPage {
        comments: parsed,
        listed,
        newest,
        has_next: false,
        last_page: None,
    })
}

/// The path and query of one page of a repository's issue comments, oldest update first.
pub(crate) fn comments_path(query: &CommentsQuery) -> String {
    let mut path = format!(
        "repos/{}/{}/issues/comments?sort=updated&direction=asc&per_page={COMMENTS_PER_PAGE}&page={}",
        query.repo.owner, query.repo.name, query.page
    );
    if let Some(since) = &query.since {
        path.push_str("&since=");
        path.push_str(since);
    }
    path
}

#[derive(Deserialize)]
struct GraphqlAnswer<T> {
    data: Option<T>,
    errors: Option<Vec<GraphqlError>>,
}

#[derive(Deserialize)]
struct GraphqlError {
    message: String,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct RateLimitCost {
    cost: u32,
}

/// Reads a GraphQL answer: its data, or the errors GitHub gave. A `NOT_FOUND` error (a missing
/// repository answers `200` with `repository: null` and that error) becomes `NotFound(what)`.
fn parse_graphql<T: serde::de::DeserializeOwned>(body: &str, what: &str) -> Result<T, GithubError> {
    let answer: GraphqlAnswer<T> = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("GraphQL answer: {e}")))?;
    match (answer.data, answer.errors) {
        (_, Some(errors))
            if errors
                .iter()
                .any(|e| e.kind.as_deref() == Some("NOT_FOUND")) =>
        {
            Err(GithubError::NotFound(what.to_string()))
        }
        // The hourly points ran out: GitHub answers `200` with this error. The reset is in the
        // headers, which `read_graphql` adds.
        (_, Some(errors))
            if errors
                .iter()
                .any(|e| e.kind.as_deref() == Some("RATE_LIMITED")) =>
        {
            Err(GithubError::RateLimited {
                retry_after_secs: None,
                reset_at: None,
            })
        }
        (_, Some(errors)) if !errors.is_empty() => Err(GithubError::Unexpected(
            errors
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; "),
        )),
        (Some(data), _) => Ok(data),
        (None, _) => Err(GithubError::Unexpected(
            "GraphQL answer without data".into(),
        )),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewerData {
    viewer: ViewerLogin,
    rate_limit: RateLimitCost,
}

#[derive(Deserialize)]
struct ViewerLogin {
    login: String,
}

pub(crate) fn parse_viewer(body: &str) -> Result<Metered<Viewer>, GithubError> {
    let data: ViewerData = parse_graphql(body, "the viewer")?;
    Ok(Metered {
        value: Viewer {
            login: data.viewer.login,
        },
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

/// A repository's open issues with their sub-issues and the issues blocking them. Measured on
/// 2026-12-10: 2 points per page, as [`super::LINKS_PAGE_POINTS`] assumes.
pub(crate) const LINKS_QUERY: &str = "query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(states: OPEN, first: 100, after: $after) {
      pageInfo { hasNextPage endCursor }
      nodes { id subIssues(first: 50) { nodes { id } } blockedBy(first: 50) { nodes { id } } }
    }
  }
  rateLimit { cost }
}";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinksData {
    repository: Option<LinksRepository>,
    rate_limit: RateLimitCost,
}

#[derive(Deserialize)]
struct LinksRepository {
    issues: LinksConnection,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinksConnection {
    page_info: PageInfo,
    nodes: Vec<LinksNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinksNode {
    id: String,
    sub_issues: IdNodes,
    blocked_by: IdNodes,
}

#[derive(Deserialize)]
struct IdNodes {
    nodes: Vec<IdNode>,
}

#[derive(Deserialize)]
struct IdNode {
    id: String,
}

pub(crate) fn parse_links(body: &str, repo: &RepoRef) -> Result<Metered<LinksPage>, GithubError> {
    let data: LinksData = parse_graphql(body, &repo.full_name())?;
    let Some(repository) = data.repository else {
        return Err(GithubError::NotFound(repo.full_name()));
    };
    Ok(Metered {
        value: links_page(repository),
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

/// One aliased query for a batched links read: `r0`, `r1`, … one per repository, in order,
/// each sized by its own `first`. Owners, names and cursors go in variables, never in the query
/// text. GitHub charges `ceil(sum(first) / 50)` points (API proof, Issue #31 Proof C).
pub(crate) fn links_batch_query(queries: &[LinksBatchItem]) -> (String, serde_json::Value) {
    let mut params = Vec::with_capacity(queries.len());
    let mut fields = String::new();
    let mut variables = serde_json::Map::new();
    for (i, q) in queries.iter().enumerate() {
        params.push(format!(
            "$o{i}: String!, $n{i}: String!, $f{i}: Int!, $a{i}: String"
        ));
        fields.push_str(&format!(
            "  r{i}: repository(owner: $o{i}, name: $n{i}) {{
    issues(states: OPEN, first: $f{i}, after: $a{i}) {{
      pageInfo {{ hasNextPage endCursor }}
      nodes {{ id subIssues(first: 50) {{ nodes {{ id }} }} blockedBy(first: 50) {{ nodes {{ id }} }} }}
    }}
  }}
"
        ));
        variables.insert(format!("o{i}"), q.repo.owner.clone().into());
        variables.insert(format!("n{i}"), q.repo.name.clone().into());
        variables.insert(format!("f{i}"), q.page_size().into());
        variables.insert(format!("a{i}"), q.after.clone().into());
    }
    let query = format!(
        "query({}) {{\n{fields}  rateLimit {{ cost }}\n}}",
        params.join(", ")
    );
    (query, serde_json::Value::Object(variables))
}

#[derive(Deserialize)]
struct LinksBatchAnswer {
    data: Option<serde_json::Map<String, serde_json::Value>>,
    errors: Option<Vec<LinksBatchError>>,
}

#[derive(Deserialize)]
struct LinksBatchError {
    message: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    path: Vec<serde_json::Value>,
}

impl LinksBatchError {
    /// The alias the error is about (`r2`), if its path starts with one.
    fn alias(&self) -> Option<&str> {
        self.path.first().and_then(serde_json::Value::as_str)
    }
}

/// Reads a batched links answer back into each repository's page, in the order asked. An
/// error under one alias (a repository gone or hidden: `rN: null` with a `NOT_FOUND` error at
/// path `["rN"]`) fails that repository alone; a rate limit, or an error outside every alias,
/// fails the whole read. Charges `rateLimit.cost`, or [`links_batch_usage`] if GitHub left it
/// out.
pub(crate) fn parse_links_batch(
    body: &str,
    queries: &[LinksBatchItem],
) -> Result<Metered<LinksBatch>, GithubError> {
    let answer: LinksBatchAnswer = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("GraphQL answer: {e}")))?;
    let errors = answer.errors.unwrap_or_default();
    if errors
        .iter()
        .any(|e| e.kind.as_deref() == Some("RATE_LIMITED"))
    {
        return Err(GithubError::RateLimited {
            retry_after_secs: None,
            reset_at: None,
        });
    }
    let aliases: Vec<String> = (0..queries.len()).map(|i| format!("r{i}")).collect();
    let outside: Vec<&str> = errors
        .iter()
        .filter(|e| !e.alias().is_some_and(|a| aliases.iter().any(|x| x == a)))
        .map(|e| e.message.as_str())
        .collect();
    if !outside.is_empty() {
        return Err(GithubError::Unexpected(outside.join("; ")));
    }
    let Some(mut data) = answer.data else {
        return Err(GithubError::Unexpected(
            "GraphQL answer without data".into(),
        ));
    };
    let usage = data
        .remove("rateLimit")
        .and_then(|r| serde_json::from_value::<RateLimitCost>(r).ok())
        .map_or_else(|| links_batch_usage(queries), |r| Usage::graphql(r.cost));
    let value = queries
        .iter()
        .zip(&aliases)
        .map(|(q, alias)| {
            let mine: Vec<&LinksBatchError> = errors
                .iter()
                .filter(|e| e.alias() == Some(alias.as_str()))
                .collect();
            let page = if mine.iter().any(|e| e.kind.as_deref() == Some("NOT_FOUND")) {
                Err(GithubError::NotFound(q.repo.full_name()))
            } else if !mine.is_empty() {
                Err(GithubError::Unexpected(
                    mine.iter()
                        .map(|e| e.message.as_str())
                        .collect::<Vec<_>>()
                        .join("; "),
                ))
            } else {
                match data.remove(alias.as_str()) {
                    None | Some(serde_json::Value::Null) => {
                        Err(GithubError::NotFound(q.repo.full_name()))
                    }
                    Some(repository) => serde_json::from_value::<LinksRepository>(repository)
                        .map(links_page)
                        .map_err(|e| GithubError::Unexpected(format!("GraphQL answer: {e}"))),
                }
            };
            (q.repo.clone(), page)
        })
        .collect();
    Ok(Metered { value, usage })
}

/// A repository's open issues from a links answer, with the next cursor when there is one.
fn links_page(repository: LinksRepository) -> LinksPage {
    let issues = repository.issues;
    let ids = |nodes: IdNodes| nodes.nodes.into_iter().map(|n| n.id).collect();
    LinksPage {
        issues: issues
            .nodes
            .into_iter()
            .map(|n| RemoteIssueLinks {
                node_id: n.id,
                sub_issues: ids(n.sub_issues),
                blocked_by: ids(n.blocked_by),
            })
            .collect(),
        end_cursor: issues
            .page_info
            .end_cursor
            .filter(|_| issues.page_info.has_next_page),
    }
}

/// What the user can sync: repositories they own, collaborate on or reach through an
/// organization, most recently pushed first; their Projects and their organizations' Projects,
/// each with up to 20 linked repositories (the sources picker's plan). The first page was 1 point
/// without those (measured on 2026-12-10); with them GitHub's formula gives up to 5 (473
/// connections / 100), not measured live. Later pages stay at 1.
pub(crate) const AVAILABLE_QUERY: &str = "query($after: String, $first_page: Boolean!) {
  viewer {
    repositories(first: 100, after: $after,
        affiliations: [OWNER, COLLABORATOR, ORGANIZATION_MEMBER],
        ownerAffiliations: [OWNER, COLLABORATOR, ORGANIZATION_MEMBER],
        orderBy: {field: PUSHED_AT, direction: DESC}) {
      pageInfo { hasNextPage endCursor }
      nodes { nameWithOwner isPrivate isArchived }
    }
    login
    projectsV2(first: 50) @include(if: $first_page) {
      nodes { id title closed repositories(first: 20) { nodes { nameWithOwner } } }
    }
    organizations(first: 20) @include(if: $first_page) {
      nodes { login projectsV2(first: 20) {
        nodes { id title closed repositories(first: 20) { nodes { nameWithOwner } } }
      } }
    }
  }
  rateLimit { cost }
}";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AvailableData {
    viewer: AvailableViewer,
    rate_limit: RateLimitCost,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AvailableViewer {
    login: String,
    repositories: AvailableRepos,
    projects_v2: Option<ProjectNodes>,
    organizations: Option<OrgNodes>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AvailableRepos {
    page_info: PageInfo,
    nodes: Vec<AvailableRepoNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AvailableRepoNode {
    name_with_owner: String,
    is_private: bool,
    is_archived: bool,
}

#[derive(Deserialize)]
struct ProjectNodes {
    nodes: Vec<Option<ProjectSummary>>,
}

#[derive(Deserialize)]
struct ProjectSummary {
    id: String,
    title: String,
    closed: bool,
    repositories: LinkedRepos,
}

#[derive(Deserialize)]
struct LinkedRepos {
    nodes: Vec<Option<LinkedRepo>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkedRepo {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct OrgNodes {
    nodes: Vec<Option<OrgNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OrgNode {
    login: String,
    projects_v2: ProjectNodes,
}

pub(crate) fn parse_available(body: &str) -> Result<Metered<AvailablePage>, GithubError> {
    let data: AvailableData = parse_graphql(body, "the viewer")?;
    let viewer = data.viewer;
    let summaries = |owner: &str, nodes: ProjectNodes| -> Vec<AvailableProject> {
        nodes
            .nodes
            .into_iter()
            .flatten()
            .map(|p| AvailableProject {
                id: p.id,
                title: p.title,
                owner: owner.to_string(),
                closed: p.closed,
                repositories: p
                    .repositories
                    .nodes
                    .into_iter()
                    .flatten()
                    .filter_map(|r| {
                        let (owner, name) = r.name_with_owner.split_once('/')?;
                        Some(RepoRef::new(owner, name))
                    })
                    .collect(),
            })
            .collect()
    };
    let mut projects = viewer
        .projects_v2
        .map(|nodes| summaries(&viewer.login, nodes))
        .unwrap_or_default();
    for org in viewer
        .organizations
        .map(|o| o.nodes)
        .unwrap_or_default()
        .into_iter()
        .flatten()
    {
        projects.extend(summaries(&org.login, org.projects_v2));
    }
    let repos = viewer.repositories;
    Ok(Metered {
        value: AvailablePage {
            repos: repos
                .nodes
                .into_iter()
                .filter_map(|r| {
                    let (owner, name) = r.name_with_owner.split_once('/')?;
                    Some(AvailableRepo {
                        repo: RepoRef::new(owner, name),
                        private: r.is_private,
                        archived: r.is_archived,
                    })
                })
                .collect(),
            projects,
            end_cursor: repos
                .page_info
                .end_cursor
                .filter(|_| repos.page_info.has_next_page),
        },
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

/// Where a Project's items are read with REST, and the ids of the fields to ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectLayout {
    /// `users/{login}/projectsV2/{number}` or `orgs/{login}/projectsV2/{number}`.
    pub(crate) path: String,
    pub(crate) field_ids: Vec<u64>,
    /// The Project's title and own fields, found by the same query.
    pub(crate) project: RemoteProject,
}

/// The Project's own fields. The others (title, assignees, labels, milestone, repository and so
/// on) belong to the issue and come from the issues Reader.
const PROJECT_FIELD_TYPES: [&str; 5] = ["SINGLE_SELECT", "ITERATION", "TEXT", "NUMBER", "DATE"];

pub(crate) const PROJECT_QUERY: &str = "query($id: ID!) {
  node(id: $id) {
    ... on ProjectV2 {
      number
      title
      readme
      shortDescription
      owner { __typename ... on User { login } ... on Organization { login } }
      repositories(first: 100) { nodes { nameWithOwner } }
      workflows(first: 20) { nodes { id name enabled createdAt updatedAt } }
      fields(first: 100) {
        nodes {
          ... on ProjectV2FieldCommon { id databaseId name dataType }
          ... on ProjectV2SingleSelectField { options { id name } }
          ... on ProjectV2IterationField {
            configuration {
              iterations { id title startDate duration }
              completedIterations { id title startDate duration }
            }
          }
        }
      }
      views(first: 20) {
        nodes {
          id number name layout filter
          groupByFields(first: 5) { nodes { ... on ProjectV2FieldCommon { name } } }
          verticalGroupByFields(first: 5) { nodes { ... on ProjectV2FieldCommon { name } } }
          sortByFields(first: 5) {
            nodes { direction field { ... on ProjectV2FieldCommon { name } } }
          }
        }
      }
    }
  }
  rateLimit { cost }
}";

/// The workflows of several Projects at once (Issue #35): `nodes(ids:)` is global by node id,
/// so one query covers every chosen Project for 1 point (ADR-0004 tier 2).
pub(crate) const PROJECT_WORKFLOWS_QUERY: &str = "query($ids: [ID!]!) {
  nodes(ids: $ids) {
    ... on ProjectV2 {
      id
      workflows(first: 20) { nodes { id name enabled createdAt updatedAt } }
    }
  }
  rateLimit { cost }
}";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectWorkflowsData {
    nodes: Vec<Option<ProjectWorkflowsNode>>,
    rate_limit: Option<RateLimitCost>,
}

#[derive(Deserialize)]
struct ProjectWorkflowsNode {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    workflows: Option<ProjectWorkflows>,
}

/// Reads the answer of [`PROJECT_WORKFLOWS_QUERY`]. A Project GitHub no longer shows answers
/// `null` with a `NOT_FOUND` error at its path: it is left out, and the others still count.
pub(crate) fn parse_project_workflows(
    body: &str,
) -> Result<Metered<super::ProjectWorkflowsRead>, GithubError> {
    let answer: GraphqlAnswer<ProjectWorkflowsData> = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("GraphQL answer: {e}")))?;
    let errors = answer.errors.unwrap_or_default();
    if errors
        .iter()
        .any(|e| e.kind.as_deref() == Some("RATE_LIMITED"))
    {
        return Err(GithubError::RateLimited {
            retry_after_secs: None,
            reset_at: None,
        });
    }
    let Some(data) = answer.data else {
        return Err(GithubError::Unexpected(if errors.is_empty() {
            "GraphQL answer without data".into()
        } else {
            errors
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; ")
        }));
    };
    if let Some(error) = errors
        .into_iter()
        .find(|e| e.kind.as_deref() != Some("NOT_FOUND"))
    {
        return Err(GithubError::Unexpected(error.message));
    }
    let found = data
        .nodes
        .into_iter()
        .flatten()
        .filter_map(|node| Some((node.id?, workflows(node.workflows))))
        .collect();
    Ok(Metered {
        value: found,
        usage: Usage::graphql(data.rate_limit.map_or(1, |r| r.cost.max(1))),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectData {
    node: Option<ProjectNode>,
    rate_limit: RateLimitCost,
}

#[derive(Deserialize)]
struct ProjectNode {
    number: Option<u64>,
    #[serde(default)]
    title: Option<String>,
    owner: Option<ProjectOwner>,
    fields: Option<ProjectFields>,
    #[serde(default)]
    repositories: Option<ProjectRepositories>,
    #[serde(default)]
    workflows: Option<ProjectWorkflows>,
    #[serde(default)]
    readme: Option<String>,
    #[serde(default, rename = "shortDescription")]
    short_description: Option<String>,
    #[serde(default)]
    views: Option<GqlViews>,
}

#[derive(Deserialize)]
struct GqlViews {
    nodes: Vec<Option<GqlView>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlView {
    id: String,
    number: u64,
    name: String,
    layout: String,
    #[serde(default)]
    filter: Option<String>,
    #[serde(default)]
    group_by_fields: Option<GqlViewFields>,
    #[serde(default)]
    vertical_group_by_fields: Option<GqlViewFields>,
    #[serde(default)]
    sort_by_fields: Option<GqlViewSorts>,
}

#[derive(Deserialize)]
struct GqlViewFields {
    nodes: Vec<Option<GqlViewField>>,
}

#[derive(Deserialize)]
struct GqlViewField {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct GqlViewSorts {
    nodes: Vec<Option<GqlViewSort>>,
}

#[derive(Deserialize)]
struct GqlViewSort {
    direction: String,
    field: Option<GqlViewField>,
}

fn view_fields(read: Option<GqlViewFields>) -> Vec<String> {
    read.map(|f| f.nodes)
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .filter_map(|f| f.name)
        .collect()
}

/// A Project's views in GitHub's order. A layout pard does not know is left out rather than
/// drawn as something it is not.
fn views(read: Option<GqlViews>) -> Vec<ProjectView> {
    read.map(|v| v.nodes)
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            Some(ProjectView {
                layout: match v.layout.as_str() {
                    "BOARD_LAYOUT" => ViewLayout::Board,
                    "TABLE_LAYOUT" => ViewLayout::Table,
                    "ROADMAP_LAYOUT" => ViewLayout::Roadmap,
                    _ => return None,
                },
                id: v.id,
                number: v.number,
                name: v.name,
                filter: v.filter.unwrap_or_default(),
                group_by: view_fields(v.group_by_fields),
                vertical_group_by: view_fields(v.vertical_group_by_fields),
                sort_by: v
                    .sort_by_fields
                    .map(|s| s.nodes)
                    .unwrap_or_default()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| {
                        Some(ViewSort {
                            field: s.field?.name?,
                            descending: s.direction == "DESC",
                        })
                    })
                    .collect(),
            })
        })
        .collect()
}

/// GitHub answers an unset text as `null` or `""`: both are `None`.
fn text_or_none(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.is_empty())
}

#[derive(Deserialize)]
struct ProjectWorkflows {
    nodes: Vec<Option<GqlWorkflow>>,
}

/// A Project's workflows as the model keeps them.
fn workflows(read: Option<ProjectWorkflows>) -> Vec<ProjectWorkflow> {
    read.map(|w| w.nodes)
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .map(|w| ProjectWorkflow {
            id: w.id,
            name: w.name,
            enabled: w.enabled,
            created_at: w.created_at,
            updated_at: w.updated_at,
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlWorkflow {
    #[serde(default)]
    id: String,
    name: String,
    enabled: bool,
    #[serde(default)]
    created_at: String,
    updated_at: String,
}

#[derive(Deserialize)]
struct ProjectRepositories {
    nodes: Vec<Option<GqlRepoName>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlRepoName {
    name_with_owner: String,
}

/// `owner/name` as a repository.
fn repo_ref(name_with_owner: &str) -> Option<RepoRef> {
    let (owner, name) = name_with_owner.split_once('/')?;
    (!owner.is_empty() && !name.is_empty()).then(|| RepoRef::new(owner, name))
}

#[derive(Deserialize)]
struct ProjectOwner {
    #[serde(rename = "__typename")]
    typename: String,
    login: Option<String>,
}

#[derive(Deserialize)]
struct ProjectFields {
    nodes: Vec<GqlField>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlField {
    #[serde(default)]
    id: Option<String>,
    database_id: Option<u64>,
    #[serde(default)]
    name: Option<String>,
    data_type: Option<String>,
    #[serde(default)]
    options: Option<Vec<GqlOption>>,
    #[serde(default)]
    configuration: Option<GqlIterations>,
}

#[derive(Deserialize)]
struct GqlOption {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlIterations {
    #[serde(default)]
    iterations: Vec<GqlIteration>,
    #[serde(default)]
    completed_iterations: Vec<GqlIteration>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlIteration {
    id: String,
    title: String,
    start_date: String,
    duration: u32,
}

/// A GraphQL field type as pard knows it; `None` for the issue's own fields.
fn field_type(data_type: &str) -> Option<ProjectFieldType> {
    Some(match data_type {
        "SINGLE_SELECT" => ProjectFieldType::SingleSelect,
        "ITERATION" => ProjectFieldType::Iteration,
        "TEXT" => ProjectFieldType::Text,
        "NUMBER" => ProjectFieldType::Number,
        "DATE" => ProjectFieldType::Date,
        _ => return None,
    })
}

/// A Project's own field as the domain holds it. Iterations, active and completed, oldest first.
fn project_field(field: GqlField) -> Option<ProjectField> {
    let data_type = field_type(field.data_type.as_deref()?)?;
    let mut iterations: Vec<FieldIteration> = field
        .configuration
        .map(|c| {
            c.completed_iterations
                .into_iter()
                .chain(c.iterations)
                .map(|i| FieldIteration {
                    id: i.id,
                    title: i.title,
                    start_date: i.start_date,
                    duration: i.duration,
                })
                .collect()
        })
        .unwrap_or_default();
    iterations.sort_by(|a, b| a.start_date.cmp(&b.start_date));
    Some(ProjectField {
        id: field.id?,
        name: field.name.unwrap_or_default(),
        data_type,
        options: field
            .options
            .unwrap_or_default()
            .into_iter()
            .map(|o| FieldOption {
                id: o.id,
                name: o.name,
            })
            .collect(),
        iterations,
    })
}

pub(crate) fn parse_project_layout(
    body: &str,
    project_id: &str,
) -> Result<Metered<ProjectLayout>, GithubError> {
    let data: ProjectData = parse_graphql(body, project_id)?;
    let not_found = || GithubError::NotFound(project_id.to_string());
    // Not a Project, or not one this token can see.
    let node = data.node.ok_or_else(not_found)?;
    let (Some(number), Some(owner)) = (node.number, node.owner) else {
        return Err(not_found());
    };
    let kind = match owner.typename.as_str() {
        "User" => "users",
        "Organization" => "orgs",
        other => {
            return Err(GithubError::Unexpected(format!(
                "{project_id} is owned by a {other}"
            )));
        }
    };
    let login = owner.login.ok_or_else(not_found)?;
    let own: Vec<GqlField> = node
        .fields
        .map(|f| f.nodes)
        .unwrap_or_default()
        .into_iter()
        .filter(|f| {
            f.data_type
                .as_deref()
                .is_some_and(|t| PROJECT_FIELD_TYPES.contains(&t))
        })
        .collect();
    let field_ids = own.iter().filter_map(|f| f.database_id).collect();
    Ok(Metered {
        value: ProjectLayout {
            path: format!("{kind}/{login}/projectsV2/{number}"),
            field_ids,
            project: RemoteProject {
                id: project_id.to_string(),
                title: node.title.unwrap_or_default(),
                fields: own.into_iter().filter_map(project_field).collect(),
                repositories: node
                    .repositories
                    .map(|r| r.nodes)
                    .unwrap_or_default()
                    .into_iter()
                    .flatten()
                    .filter_map(|r| repo_ref(&r.name_with_owner))
                    .collect(),
                workflows: workflows(node.workflows),
                url: format!("https://github.com/{kind}/{login}/projects/{number}"),
                readme: text_or_none(node.readme),
                short_description: text_or_none(node.short_description),
                views: views(node.views),
            },
        },
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

/// The path and query of one page of a Project's items.
pub(crate) fn project_items_path(layout: &ProjectLayout, query: &ProjectItemsQuery) -> String {
    let mut path = format!("{}/items?per_page={PROJECT_ITEMS_PER_PAGE}", layout.path);
    for id in &layout.field_ids {
        path.push_str(&format!("&fields[]={id}"));
    }
    if let Some(day) = &query.updated_since_day {
        // `updated:>=YYYY-MM-DD`, percent-encoded.
        path.push_str(&format!("&q=updated%3A%3E%3D{day}"));
    }
    if let Some(after) = &query.after {
        path.push_str("&after=");
        path.push_str(after);
    }
    path
}

/// The path of the Project's fields, whose `ETag` follows the fields and their options only.
pub(crate) fn project_fields_path(layout: &ProjectLayout) -> String {
    format!("{}/fields", layout.path)
}

#[derive(Deserialize)]
struct RestProjectProbe {
    title: Option<String>,
}

/// Extracts the Project's `title` from a `200 OK` REST `GET .../{users|orgs}/{owner}/projectsV2/{n}`
/// body, so a title rename updates the cached Project at zero GraphQL cost.
pub(crate) fn parse_project_probe_title(body: &str) -> Option<String> {
    serde_json::from_str::<RestProjectProbe>(body)
        .ok()?
        .title
        .filter(|t| !t.is_empty())
}

/// The page number of the `Link` header's `rel="last"`, if any.
pub(crate) fn last_page(link: Option<&str>) -> Option<u32> {
    let last = link?
        .split(',')
        .find(|part| part.contains("rel=\"last\""))?;
    let url = last.split(['<', '>']).nth(1)?;
    let query = url.split_once('?')?.1;
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("page="))
        .and_then(|page| page.parse().ok())
}

/// The `after` cursor of the `Link` header's next page, as GitHub wrote it (already encoded).
pub(crate) fn next_after(link: Option<&str>) -> Option<String> {
    let next = link?
        .split(',')
        .find(|part| part.contains("rel=\"next\""))?;
    let url = next.split(['<', '>']).nth(1)?;
    let query = url.split_once('?')?.1;
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("after="))
        .map(str::to_string)
}

#[derive(Deserialize)]
struct RestProjectItem {
    node_id: String,
    content_type: Option<String>,
    content: Option<RestContent>,
    updated_at: String,
    #[serde(default)]
    fields: Vec<RestFieldValue>,
}

/// An item's `content`. For an issue GitHub sends the whole issue; older answers and drafts may
/// carry less, so everything but `node_id` is optional.
#[derive(Deserialize)]
struct RestContent {
    node_id: Option<String>,
    number: Option<u64>,
    title: Option<String>,
    body: Option<String>,
    state: Option<String>,
    #[serde(default)]
    labels: Vec<RestLabel>,
    #[serde(default)]
    assignees: Vec<RestAssignee>,
    updated_at: Option<String>,
    /// `https://api.github.com/repos/{owner}/{name}`.
    repository_url: Option<String>,
    /// `https://github.com/{owner}/{name}/issues/{number}`.
    html_url: Option<String>,
}

/// `owner/name` from an issue's `repository_url`, else from its `html_url`.
fn content_repo(content: &RestContent) -> Option<RepoRef> {
    let from_api = content
        .repository_url
        .as_deref()
        .and_then(|url| url.split_once("/repos/"))
        .map(|(_, rest)| rest);
    let from_site = content
        .html_url
        .as_deref()
        .and_then(|url| url.split_once("://"))
        .and_then(|(_, rest)| rest.split_once('/'))
        .map(|(_, path)| path);
    let mut parts = from_api.or(from_site)?.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    (!owner.is_empty() && !name.is_empty()).then(|| RepoRef::new(owner, name))
}

/// The issue an item's `content` carries, when it has every field an issue needs.
fn content_issue(content: RestContent) -> Option<RemoteIssue> {
    let repo = content_repo(&content)?;
    Some(RemoteIssue {
        node_id: content.node_id?,
        repo,
        number: content.number?,
        title: content.title?,
        body: content.body.unwrap_or_default(),
        state: issue_state(&content.state?),
        labels: labels(content.labels),
        assignees: assignees(content.assignees),
        updated_at: content.updated_at?,
        // A Project item's content carries none; the issues Reader brings it.
        planning: IssuePlanning::default(),
    })
}

#[derive(Deserialize)]
struct RestFieldValue {
    name: String,
    data_type: String,
    value: serde_json::Value,
}

/// A field's value as text, by its type. Shapes seen on GitHub on 2026-12-10: a single select
/// is `{name: {raw}}`, an iteration `{title: {raw}}`, text `{raw}`, a number a JSON number and
/// a date `2026-12-31T00:00:00+00:00`, kept as `2026-12-31`.
fn field_text(field: &RestFieldValue) -> Option<String> {
    let raw = |v: &serde_json::Value| v.get("raw")?.as_str().map(str::to_string);
    let value = &field.value;
    match field.data_type.as_str() {
        "single_select" => raw(value.get("name")?),
        "iteration" => raw(value.get("title")?),
        "text" => raw(value),
        "number" => value.as_number().map(number_text),
        "date" => value.as_str()?.get(..10).map(str::to_string),
        _ => None,
    }
}

/// A Project number field as text: `3`, `2.5`. A whole number never shows `.0`, whether GitHub
/// sent it as an integer (REST) or a float (GraphQL's `Float`), so both reads agree.
pub(crate) fn number_text(number: &serde_json::Number) -> String {
    match number.as_f64() {
        Some(f) if number.is_f64() && f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
        _ => number.to_string(),
    }
}

/// `updateProjectV2ItemFieldValue` with a single-select option. Sent with [`ITEM_FRAGMENTS`].
pub(crate) const SET_OPTION_MUTATION: &str =
    "mutation($project: ID!, $item: ID!, $field: ID!, $option: String!) {
  answer: updateProjectV2ItemFieldValue(input: {
    projectId: $project, itemId: $item, fieldId: $field, value: { singleSelectOptionId: $option }
  }) { projectV2Item { ...item } }
}";

/// `clearProjectV2ItemFieldValue`. Sent with [`ITEM_FRAGMENTS`].
pub(crate) const CLEAR_FIELD_MUTATION: &str = "mutation($project: ID!, $item: ID!, $field: ID!) {
  answer: clearProjectV2ItemFieldValue(input: { projectId: $project, itemId: $item, fieldId: $field }) {
    projectV2Item { ...item }
  }
}";

/// The item as both mutations answer it: every field the cache keeps, that is its content's
/// id, `updatedAt` and the values of the Project's own fields (those the REST read asks for with
/// `fields[]`). 100 field values cover any Project: GitHub allows 50 fields per Project.
pub(crate) const ITEM_FRAGMENTS: &str = "fragment item on ProjectV2Item {
  id updatedAt
  content { __typename ... on Issue { id } ... on PullRequest { id } }
  fieldValues(first: 100) { nodes {
    ... on ProjectV2ItemFieldSingleSelectValue { name field { ...common } }
    ... on ProjectV2ItemFieldIterationValue { title field { ...common } }
    ... on ProjectV2ItemFieldTextValue { text field { ...common } }
    ... on ProjectV2ItemFieldNumberValue { number field { ...common } }
    ... on ProjectV2ItemFieldDateValue { date field { ...common } }
  } }
}
fragment common on ProjectV2FieldCommon { name dataType }";

/// The mutation for `change`, with its variables.
pub(crate) fn item_field_mutation(change: &ItemFieldChange) -> (String, serde_json::Value) {
    let mut variables = serde_json::json!({
        "project": change.project_id,
        "item": change.item_id,
        "field": change.field_id,
    });
    let mutation = match &change.option_id {
        Some(option) => {
            variables["option"] = serde_json::Value::String(option.clone());
            SET_OPTION_MUTATION
        }
        None => CLEAR_FIELD_MUTATION,
    };
    (format!("{mutation}\n{ITEM_FRAGMENTS}"), variables)
}

#[derive(Deserialize)]
struct ItemMutationData {
    answer: Option<ItemMutationAnswer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemMutationAnswer {
    project_v2_item: Option<GqlItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlItem {
    id: String,
    updated_at: String,
    content: Option<GqlContent>,
    field_values: GqlFieldValues,
}

#[derive(Deserialize)]
struct GqlContent {
    #[serde(rename = "__typename")]
    typename: String,
    id: Option<String>,
}

#[derive(Deserialize)]
struct GqlFieldValues {
    nodes: Vec<GqlFieldValue>,
}

/// One field value; the fields not asked for (title, labels, assignees...) come as `{}`.
#[derive(Deserialize)]
struct GqlFieldValue {
    field: Option<GqlFieldName>,
    name: Option<String>,
    title: Option<String>,
    text: Option<String>,
    number: Option<serde_json::Number>,
    date: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlFieldName {
    name: String,
    data_type: String,
}

/// The item a field mutation answered, with its fields as text by name, like the REST read
/// (`field_text`): only the Project's own fields, a date as `YYYY-MM-DD`.
pub(crate) fn parse_item_mutation(
    body: &str,
    change: &ItemFieldChange,
) -> Result<Metered<RemoteProjectItem>, GithubError> {
    let data: ItemMutationData = parse_graphql(body, &change.item_id)?;
    let item = data
        .answer
        .and_then(|a| a.project_v2_item)
        .ok_or_else(|| GithubError::Unexpected(format!("{} came back empty", change.item_id)))?;
    Ok(Metered {
        value: item_from_gql(item, &change.project_id),
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

/// An item as a GraphQL mutation answered it ([`ITEM_FRAGMENTS`]), with its fields as text by
/// name like the REST read (`field_text`): only the Project's own fields, a date as `YYYY-MM-DD`.
fn item_from_gql(item: GqlItem, project_id: &str) -> RemoteProjectItem {
    let fields = item
        .field_values
        .nodes
        .into_iter()
        .filter_map(|v| {
            let field = v.field?;
            if !PROJECT_FIELD_TYPES.contains(&field.data_type.as_str()) {
                return None;
            }
            let text = match field.data_type.as_str() {
                "SINGLE_SELECT" => v.name,
                "ITERATION" => v.title,
                "TEXT" => v.text,
                "NUMBER" => v.number.as_ref().map(number_text),
                "DATE" => v.date.and_then(|d| d.get(..10).map(str::to_string)),
                _ => None,
            }?;
            Some((field.name, text))
        })
        .collect();
    RemoteProjectItem {
        node_id: item.id,
        project_id: project_id.to_string(),
        content_id: item
            .content
            .filter(|c| c.typename != "DraftIssue")
            .and_then(|c| c.id),
        fields,
        updated_at: item.updated_at,
    }
}

/// An issue as every issue mutation answers it: every column of the cache's `issue` table
/// (api-proof.md › Issue writes). 100 labels and assignees: GitHub allows 10 assignees, and a
/// repository rarely has more labels on one issue.
pub(crate) const ISSUE_FRAGMENT: &str = concat!(
    "fragment issue on Issue {
  id number title body state updatedAt
  repository { nameWithOwner }
  labels(first: 100) { nodes { name color } }
  assignees(first: 100) { nodes { login avatarUrl } }
  ",
    planning::planning_selection!(),
    "
}"
);

/// `updateIssue` with only the fields given. Sent with [`ISSUE_FRAGMENT`].
pub(crate) const UPDATE_ISSUE_MUTATION: &str = "mutation($input: UpdateIssueInput!) {
  answer: updateIssue(input: $input) { issue { ...issue } }
}";

/// `closeIssue` as completed. Sent with [`ISSUE_FRAGMENT`].
pub(crate) const CLOSE_ISSUE_MUTATION: &str = "mutation($id: ID!) {
  answer: closeIssue(input: { issueId: $id, stateReason: COMPLETED }) { issue { ...issue } }
}";

/// `reopenIssue`. Sent with [`ISSUE_FRAGMENT`].
pub(crate) const REOPEN_ISSUE_MUTATION: &str = "mutation($id: ID!) {
  answer: reopenIssue(input: { issueId: $id }) { issue { ...issue } }
}";

/// `createIssue` without `projectV2Ids`. Sent with [`ISSUE_FRAGMENT`].
pub(crate) const CREATE_ISSUE_MUTATION: &str = "mutation($input: CreateIssueInput!) {
  answer: createIssue(input: $input) { issue { ...issue } }
}";

/// `addProjectV2ItemById`, answering the item like the field mutations. Sent with
/// [`ITEM_FRAGMENTS`].
pub(crate) const ADD_ITEM_MUTATION: &str = "mutation($project: ID!, $content: ID!) {
  answer: addProjectV2ItemById(input: { projectId: $project, contentId: $content }) {
    item { ...item }
  }
}";

/// A repository's `node_id`, for `createIssue`.
pub(crate) const REPO_ID_QUERY: &str = "query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) { id }
  rateLimit { cost }
}";

/// The mutation and variables of an edit of title or body: only the fields given are sent, so
/// a field left out keeps its value.
pub(crate) fn edit_issue_mutation(edit: &IssueEdit) -> (String, serde_json::Value) {
    let mut input = serde_json::json!({ "id": edit.issue_id });
    if let Some(title) = &edit.title {
        input["title"] = serde_json::Value::String(title.clone());
    }
    if let Some(body) = &edit.body {
        input["body"] = serde_json::Value::String(body.clone());
    }
    (
        format!("{UPDATE_ISSUE_MUTATION}\n{ISSUE_FRAGMENT}"),
        serde_json::json!({ "input": input }),
    )
}

/// The mutation and variables that close or reopen an issue.
pub(crate) fn issue_state_mutation(
    issue_id: &str,
    state: IssueState,
) -> (String, serde_json::Value) {
    let mutation = match state {
        IssueState::Closed => CLOSE_ISSUE_MUTATION,
        IssueState::Open => REOPEN_ISSUE_MUTATION,
    };
    (
        format!("{mutation}\n{ISSUE_FRAGMENT}"),
        serde_json::json!({ "id": issue_id }),
    )
}

/// The mutation and variables that create an issue in the repository `repo_id`.
pub(crate) fn create_issue_mutation(
    repo_id: &str,
    new: &NewIssue,
    label_ids: &[String],
) -> (String, serde_json::Value) {
    (
        format!("{CREATE_ISSUE_MUTATION}\n{ISSUE_FRAGMENT}"),
        serde_json::json!({ "input": planning::create_input(repo_id, new, label_ids) }),
    )
}

#[derive(Deserialize)]
struct IssueMutationData {
    answer: Option<IssueMutationAnswer>,
}

#[derive(Deserialize)]
struct IssueMutationAnswer {
    issue: Option<GqlIssue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlIssue {
    id: String,
    number: u64,
    title: String,
    body: Option<String>,
    state: String,
    updated_at: String,
    repository: GqlRepoName,
    labels: Option<GqlNodes<GqlLabel>>,
    assignees: Option<GqlNodes<GqlAssignee>>,
    status: Option<planning::GqlStatus>,
    milestone: Option<planning::GqlMilestone>,
    issue_field_values: Option<GqlNodes<planning::GqlFieldValue>>,
}

#[derive(Deserialize)]
struct GqlNodes<T> {
    nodes: Vec<Option<T>>,
}

#[derive(Deserialize)]
struct GqlLabel {
    name: String,
    color: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlAssignee {
    login: String,
    avatar_url: Option<String>,
}

/// Converts a GraphQL `ISSUE_FRAGMENT` payload into [`RemoteIssue`].
fn issue_from_gql(issue: GqlIssue) -> Result<RemoteIssue, GithubError> {
    let repo = repo_ref(&issue.repository.name_with_owner).ok_or_else(|| {
        GithubError::Unexpected(format!(
            "{} is not owner/name",
            issue.repository.name_with_owner
        ))
    })?;
    Ok(RemoteIssue {
        node_id: issue.id,
        repo,
        number: issue.number,
        title: issue.title,
        body: issue.body.unwrap_or_default(),
        state: issue_state(&issue.state.to_lowercase()),
        labels: issue
            .labels
            .map(|l| l.nodes)
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .map(|l| Label {
                name: l.name,
                color: l.color.unwrap_or_default(),
            })
            .collect(),
        assignees: issue
            .assignees
            .map(|a| a.nodes)
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .map(|a| Assignee {
                login: a.login,
                avatar_url: a.avatar_url.unwrap_or_default(),
            })
            .collect(),
        updated_at: issue.updated_at,
        planning: planning::from_gql(
            issue.status,
            issue.milestone,
            issue
                .issue_field_values
                .map(|f| f.nodes)
                .unwrap_or_default()
                .into_iter()
                .flatten()
                .collect(),
        ),
    })
}

/// The issue an issue mutation answered, as the REST read gives it: state in lowercase, labels
/// with their color, assignees with their avatar.
pub(crate) fn parse_issue_mutation(
    body: &str,
    what: &str,
) -> Result<Metered<RemoteIssue>, GithubError> {
    let data: IssueMutationData = parse_graphql(body, what)?;
    let issue = data
        .answer
        .and_then(|a| a.issue)
        .ok_or_else(|| GithubError::Unexpected(format!("{what} came back empty")))?;
    Ok(Metered {
        value: issue_from_gql(issue)?,
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoIdData {
    repository: Option<RepoIdNode>,
}

#[derive(Deserialize)]
struct RepoIdNode {
    id: String,
}

pub(crate) fn parse_repo_id(body: &str, what: &str) -> Result<Metered<String>, GithubError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Data {
        #[serde(flatten)]
        repo: RepoIdData,
        rate_limit: RateLimitCost,
    }
    let data: Data = parse_graphql(body, what)?;
    let id = data
        .repo
        .repository
        .ok_or_else(|| GithubError::NotFound(what.to_string()))?
        .id;
    Ok(Metered {
        value: id,
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

#[derive(Deserialize)]
struct AddItemData {
    answer: Option<AddItemAnswer>,
}

#[derive(Deserialize)]
struct AddItemAnswer {
    item: Option<GqlItem>,
}

/// The item `addProjectV2ItemById` answered, read like the field mutations' (`item_from_gql`).
pub(crate) fn parse_add_item(
    body: &str,
    add: &ProjectAdd,
) -> Result<Metered<RemoteProjectItem>, GithubError> {
    let data: AddItemData = parse_graphql(body, &add.content_id)?;
    let item = data
        .answer
        .and_then(|a| a.item)
        .ok_or_else(|| GithubError::Unexpected(format!("{} came back empty", add.content_id)))?;
    Ok(Metered {
        value: item_from_gql(item, &add.project_id),
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

/// The path of the newest issues the user `login` created in `query`'s repository, updated
/// since the send: one page of 30 is enough for the few issues created in a minute.
pub(crate) fn created_issues_path(query: &CreatedIssueQuery, login: &str) -> String {
    format!(
        "repos/{}/{}/issues?creator={login}&state=all&sort=created&direction=desc&per_page=30&since={}",
        query.repo.owner, query.repo.name, query.created_since
    )
}

#[derive(Deserialize)]
struct RestCreated {
    node_id: String,
    title: String,
    body: Option<String>,
    created_at: String,
    pull_request: Option<serde_json::Value>,
}

/// The issue on the page that `query` made: created at or after its send, with exactly its
/// title and body (an empty body comes back as `null`).
pub(crate) fn find_created(
    body: &str,
    query: &CreatedIssueQuery,
) -> Result<Option<RemoteIssue>, GithubError> {
    let listed: Vec<RestCreated> = serde_json::from_str(body).map_err(|e| {
        GithubError::Unexpected(format!("issues of {}: {e}", query.repo.full_name()))
    })?;
    let Some(found) = listed.iter().find(|i| {
        i.pull_request.is_none()
            && i.created_at >= query.created_since
            && i.title == query.title
            && i.body.as_deref().unwrap_or("") == query.body
    }) else {
        return Ok(None);
    };
    let page = parse_issues(body, &query.repo)?;
    Ok(page.issues.into_iter().find(|i| i.node_id == found.node_id))
}

/// A page's items and the issues their `content` carries.
pub(crate) type ParsedItems = (Vec<RemoteProjectItem>, Vec<RemoteIssue>);

/// A page of Project items and the issues their `content` carries.
pub(crate) fn parse_project_items(
    body: &str,
    project_id: &str,
) -> Result<ParsedItems, GithubError> {
    let rest: Vec<RestProjectItem> = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("items of {project_id}: {e}")))?;
    let mut items = Vec::with_capacity(rest.len());
    let mut issues = Vec::new();
    for item in rest {
        let draft = item.content_type.as_deref() == Some("DraftIssue");
        let is_issue = item.content_type.as_deref() == Some("Issue");
        let content_id = item
            .content
            .as_ref()
            .and_then(|c| c.node_id.clone())
            .filter(|_| !draft);
        if is_issue && let Some(issue) = item.content.and_then(content_issue) {
            issues.push(issue);
        }
        items.push(RemoteProjectItem {
            node_id: item.node_id,
            project_id: project_id.to_string(),
            content_id,
            fields: item
                .fields
                .iter()
                .filter_map(|f| Some((f.name.clone(), field_text(f)?)))
                .collect::<BTreeMap<_, _>>(),
            updated_at: item.updated_at,
        });
    }
    Ok((items, issues))
}

impl Github for RealGithub {
    fn take_unreported_usage(&self) -> Usage {
        self.unreported
            .lock()
            .map(|mut usage| std::mem::replace(&mut *usage, Usage::NONE))
            .unwrap_or(Usage::NONE)
    }

    fn viewer(&self) -> BoxFuture<'_, Result<Metered<Viewer>, GithubError>> {
        Box::pin(async move {
            let answer = self
                .graphql(
                    "query { viewer { login } rateLimit { cost } }",
                    serde_json::Value::Null,
                )
                .await?;
            read_graphql(&answer, "the viewer", parse_viewer)
        })
    }

    fn list_issues(
        &self,
        query: IssuesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<IssuesPage>>, GithubError>> {
        Box::pin(async move {
            let answer = self
                .rest_get(&issues_path(&query), query.etag.as_deref())
                .await?;
            if answer.status == StatusCode::NOT_MODIFIED {
                return Ok(Metered {
                    value: Conditional::NotModified,
                    usage: Usage::NONE,
                });
            }
            if !answer.status.is_success() {
                return Err(error_for(
                    answer.status,
                    &answer.headers,
                    &query.repo.full_name(),
                ));
            }
            let page = parse_issues(&answer.body, &query.repo)?;
            Ok(Metered {
                value: Conditional::Modified {
                    value: IssuesPage {
                        has_next: has_next_page(header_text(&answer.headers, "link")),
                        last_page: last_page(header_text(&answer.headers, "link")),
                        ..page
                    },
                    etag: header_text(&answer.headers, "etag").map(str::to_string),
                },
                usage: Usage::rest(1),
            })
        })
    }

    fn list_issue_comments(
        &self,
        query: CommentsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<CommentsPage>>, GithubError>> {
        Box::pin(async move {
            let answer = self
                .rest_get(&comments_path(&query), query.etag.as_deref())
                .await?;
            if answer.status == StatusCode::NOT_MODIFIED {
                return Ok(Metered {
                    value: Conditional::NotModified,
                    usage: Usage::NONE,
                });
            }
            if !answer.status.is_success() {
                return Err(error_for(
                    answer.status,
                    &answer.headers,
                    &query.repo.full_name(),
                ));
            }
            let page = parse_comments(&answer.body, &query.repo)?;
            let link = header_text(&answer.headers, "link");
            Ok(Metered {
                value: Conditional::Modified {
                    value: CommentsPage {
                        has_next: has_next_page(link),
                        last_page: last_page(link),
                        ..page
                    },
                    etag: header_text(&answer.headers, "etag").map(str::to_string),
                },
                usage: Usage::rest(1),
            })
        })
    }

    fn list_available(
        &self,
        after: Option<String>,
    ) -> BoxFuture<'_, Result<Metered<AvailablePage>, GithubError>> {
        Box::pin(async move {
            let variables = serde_json::json!({ "after": after, "first_page": after.is_none() });
            let answer = self.graphql(AVAILABLE_QUERY, variables).await?;
            read_graphql(&answer, "the viewer", parse_available)
        })
    }

    fn list_copyable_projects(
        &self,
    ) -> BoxFuture<'_, Result<Metered<CopyableProjects>, GithubError>> {
        Box::pin(self.copyable_projects())
    }

    fn read_project_for_copy(
        &self,
        query: CopyQuery,
    ) -> BoxFuture<'_, Result<Metered<CopyAnswer>, GithubError>> {
        Box::pin(self.copy_page(query))
    }

    fn list_project_items(
        &self,
        query: ProjectItemsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<ProjectItemsPage>>, GithubError>> {
        Box::pin(async move {
            let layout = self.layout(&query.project_id).await?;
            let answer = self
                .rest_get(
                    &project_items_path(&layout.value, &query),
                    query.etag.as_deref(),
                )
                .await?;
            if answer.status == StatusCode::NOT_MODIFIED {
                return Ok(Metered {
                    value: Conditional::NotModified,
                    usage: layout.usage,
                });
            }
            if !answer.status.is_success() {
                // The Project may have moved or lost its access: find it again next time.
                self.remember_layout(&query.project_id, None);
                return Err(error_for(answer.status, &answer.headers, &query.project_id));
            }
            let (items, issues) = parse_project_items(&answer.body, &query.project_id)?;
            Ok(Metered {
                value: Conditional::Modified {
                    value: ProjectItemsPage {
                        items,
                        issues,
                        end_cursor: next_after(header_text(&answer.headers, "link")),
                        project: Some(layout.value.project),
                    },
                    etag: header_text(&answer.headers, "etag").map(str::to_string),
                },
                usage: layout.usage.plus(Usage::rest(1)),
            })
        })
    }

    fn probe_project(
        &self,
        project_id: String,
        etag: Option<String>,
    ) -> BoxFuture<'_, Result<Metered<Conditional<()>>, GithubError>> {
        Box::pin(async move {
            self.probe_project_path(&project_id, |layout| layout.path.clone(), etag, true)
                .await
        })
    }

    fn probe_project_fields(
        &self,
        project_id: String,
        etag: Option<String>,
    ) -> BoxFuture<'_, Result<Metered<Conditional<()>>, GithubError>> {
        Box::pin(async move {
            self.probe_project_path(&project_id, project_fields_path, etag, false)
                .await
        })
    }

    fn list_issue_links(
        &self,
        query: LinksQuery,
    ) -> BoxFuture<'_, Result<Metered<LinksPage>, GithubError>> {
        Box::pin(async move {
            debug_assert_eq!(LINKS_PER_PAGE, 100, "LINKS_QUERY asks for first: 100");
            let variables = serde_json::json!({
                "owner": query.repo.owner,
                "name": query.repo.name,
                "after": query.after,
            });
            let answer = self.graphql(LINKS_QUERY, variables).await?;
            read_graphql(&answer, &query.repo.full_name(), |body| {
                parse_links(body, &query.repo)
            })
        })
    }

    fn list_issue_links_batch(
        &self,
        queries: Vec<LinksBatchItem>,
    ) -> BoxFuture<'_, Result<Metered<LinksBatch>, GithubError>> {
        Box::pin(async move {
            if queries.is_empty() {
                return Ok(Metered {
                    value: Vec::new(),
                    usage: Usage::NONE,
                });
            }
            let (query, variables) = links_batch_query(&queries);
            let answer = self.graphql(&query, variables).await?;
            read_graphql(&answer, "the links of the chosen repositories", |body| {
                parse_links_batch(body, &queries)
            })
        })
    }

    fn set_item_field(
        &self,
        change: ItemFieldChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteProjectItem>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = item_field_mutation(&change);
            let answer = self.graphql_write(&query, variables).await?;
            comment_writes::read_write(&answer, &change.item_id, |body| {
                parse_item_mutation(body, &change)
            })
        })
    }

    fn edit_issue(
        &self,
        edit: IssueEdit,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = edit_issue_mutation(&edit);
            let answer = self.graphql_write(&query, variables).await?;
            comment_writes::read_write(&answer, &edit.issue_id, |body| {
                parse_issue_mutation(body, &edit.issue_id)
            })
        })
    }

    fn set_issue_state(
        &self,
        issue_id: String,
        state: IssueState,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = issue_state_mutation(&issue_id, state);
            let answer = self.graphql_write(&query, variables).await?;
            comment_writes::read_write(&answer, &issue_id, |body| {
                parse_issue_mutation(body, &issue_id)
            })
        })
    }

    fn list_repo_options(
        &self,
        repo: RepoRef,
    ) -> BoxFuture<'_, Result<Metered<RepoIssueOptions>, GithubError>> {
        Box::pin(async move {
            let mut lookups = self.lookups();
            let options = self.cached_repo_options(&repo, false, &mut lookups).await?;
            Ok(Metered {
                value: options.to_public(),
                usage: lookups.report(),
            })
        })
    }

    fn add_issue_labels(
        &self,
        change: IssueLabelChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut lookups = self.lookups();
            let ids = self
                .resolve_label_ids(&change.repo, &change.labels, &mut lookups)
                .await?;
            let (query, variables) = issue_fields::add_labels_mutation(&change.issue_id, &ids);
            let answer = self.graphql_write(&query, variables).await?;
            let written = comment_writes::read_write(&answer, &change.issue_id, |body| {
                issue_fields::parse_labelable_mutation(body, &change.issue_id)
            })
            .inspect_err(|error| {
                if matches!(error, GithubError::NotFound(_)) {
                    self.forget_ids(&change.repo, &[]);
                }
            })?;
            Ok(Metered {
                value: written.value,
                usage: written.usage.plus(lookups.report()),
            })
        })
    }

    fn remove_issue_labels(
        &self,
        change: IssueLabelChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut lookups = self.lookups();
            let ids = self
                .resolve_label_ids(&change.repo, &change.labels, &mut lookups)
                .await?;
            let (query, variables) = issue_fields::remove_labels_mutation(&change.issue_id, &ids);
            let answer = self.graphql_write(&query, variables).await?;
            let written = comment_writes::read_write(&answer, &change.issue_id, |body| {
                issue_fields::parse_labelable_mutation(body, &change.issue_id)
            })
            .inspect_err(|error| {
                if matches!(error, GithubError::NotFound(_)) {
                    self.forget_ids(&change.repo, &[]);
                }
            })?;
            Ok(Metered {
                value: written.value,
                usage: written.usage.plus(lookups.report()),
            })
        })
    }

    fn add_issue_assignees(
        &self,
        change: IssueAssigneeChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut lookups = self.lookups();
            let ids = self
                .resolve_assignee_ids(&change.repo, &change.assignees, &mut lookups)
                .await?;
            let (query, variables) = issue_fields::add_assignees_mutation(&change.issue_id, &ids);
            let answer = self.graphql_write(&query, variables).await?;
            let written = comment_writes::read_write(&answer, &change.issue_id, |body| {
                issue_fields::parse_assignable_mutation(body, &change.issue_id)
            })
            .inspect_err(|error| {
                if matches!(error, GithubError::NotFound(_)) {
                    self.forget_ids(&change.repo, &change.assignees);
                }
            })?;
            Ok(Metered {
                value: written.value,
                usage: written.usage.plus(lookups.report()),
            })
        })
    }

    fn remove_issue_assignees(
        &self,
        change: IssueAssigneeChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut lookups = self.lookups();
            let ids = self
                .resolve_assignee_ids(&change.repo, &change.assignees, &mut lookups)
                .await?;
            let (query, variables) =
                issue_fields::remove_assignees_mutation(&change.issue_id, &ids);
            let answer = self.graphql_write(&query, variables).await?;
            let written = comment_writes::read_write(&answer, &change.issue_id, |body| {
                issue_fields::parse_assignable_mutation(body, &change.issue_id)
            })
            .inspect_err(|error| {
                if matches!(error, GithubError::NotFound(_)) {
                    self.forget_ids(&change.repo, &change.assignees);
                }
            })?;
            Ok(Metered {
                value: written.value,
                usage: written.usage.plus(lookups.report()),
            })
        })
    }

    fn batch_issue_writes(
        &self,
        mutations: Vec<BatchIssueMutation>,
    ) -> BoxFuture<'_, Result<Metered<BatchIssueResults>, GithubError>> {
        Box::pin(async move {
            let mut lookups = self.lookups();
            let mut outcomes: Vec<Option<Result<RemoteIssue, GithubError>>> =
                vec![None; mutations.len()];
            let mut resolved_ops = Vec::new();
            // Per resolved op: its place in the input, and the names its ids came from.
            let mut sent_for = Vec::new();

            for (idx, mutation) in mutations.into_iter().enumerate() {
                let (res, repo, logins) = match mutation {
                    BatchIssueMutation::SetPlanning(change) => (
                        Ok(issue_fields::ResolvedIssueMutation::SetPlanning(
                            change.clone(),
                        )),
                        change.repo,
                        Vec::new(),
                    ),
                    BatchIssueMutation::AddLabels(change) => (
                        self.resolve_label_ids(&change.repo, &change.labels, &mut lookups)
                            .await
                            .map(|label_ids| issue_fields::ResolvedIssueMutation::AddLabels {
                                issue_id: change.issue_id,
                                label_ids,
                            }),
                        change.repo,
                        Vec::new(),
                    ),
                    BatchIssueMutation::RemoveLabels(change) => (
                        self.resolve_label_ids(&change.repo, &change.labels, &mut lookups)
                            .await
                            .map(
                                |label_ids| issue_fields::ResolvedIssueMutation::RemoveLabels {
                                    issue_id: change.issue_id,
                                    label_ids,
                                },
                            ),
                        change.repo,
                        Vec::new(),
                    ),
                    BatchIssueMutation::AddAssignees(change) => (
                        self.resolve_assignee_ids(&change.repo, &change.assignees, &mut lookups)
                            .await
                            .map(|assignee_ids| {
                                issue_fields::ResolvedIssueMutation::AddAssignees {
                                    issue_id: change.issue_id,
                                    assignee_ids,
                                }
                            }),
                        change.repo,
                        change.assignees,
                    ),
                    BatchIssueMutation::RemoveAssignees(change) => (
                        self.resolve_assignee_ids(&change.repo, &change.assignees, &mut lookups)
                            .await
                            .map(|assignee_ids| {
                                issue_fields::ResolvedIssueMutation::RemoveAssignees {
                                    issue_id: change.issue_id,
                                    assignee_ids,
                                }
                            }),
                        change.repo,
                        change.assignees,
                    ),
                };
                match res {
                    Ok(op) => {
                        resolved_ops.push(op);
                        sent_for.push((idx, repo, logins));
                    }
                    Err(
                        err @ (GithubError::Network(_)
                        | GithubError::NoAnswer(_)
                        | GithubError::RateLimited { .. }
                        | GithubError::Unauthorized),
                    ) => return Err(err),
                    Err(err) => {
                        outcomes[idx] = Some(Err(err));
                    }
                }
            }

            let mut total_usage = Usage::NONE;
            if !resolved_ops.is_empty() {
                let (query, variables) = issue_fields::build_batch_request(&resolved_ops);
                let answer = self.graphql_write(&query, variables).await?;
                let parsed = comment_writes::read_write(&answer, "batch issue writes", |body| {
                    issue_fields::parse_batch_response(body, &resolved_ops)
                })?;
                total_usage = parsed.usage;
                for ((idx, repo, logins), result) in sent_for.into_iter().zip(parsed.value) {
                    if matches!(result, Err(GithubError::NotFound(_))) {
                        self.forget_ids(&repo, &logins);
                    }
                    outcomes[idx] = Some(result);
                }
            }

            // Only now that the request answered: an error above leaves the lookups' cost to
            // `take_unreported_usage`.
            total_usage = total_usage.plus(lookups.report());
            let results = outcomes
                .into_iter()
                .map(|o| {
                    o.unwrap_or_else(|| {
                        Err(GithubError::Unexpected("missing batch outcome".into()))
                    })
                })
                .collect();
            Ok(Metered {
                value: results,
                usage: total_usage,
            })
        })
    }

    fn set_issue_planning(
        &self,
        change: IssuePlanningChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = planning::set_planning_mutation(&change);
            let answer = self.graphql_write(&query, variables).await?;
            comment_writes::read_write(&answer, &change.issue_id, |body| {
                parse_issue_mutation(body, &change.issue_id)
            })
        })
    }

    fn list_planning(
        &self,
        repos: Vec<RepoRef>,
    ) -> BoxFuture<'_, Result<Metered<Vec<RepoPlanning>>, GithubError>> {
        Box::pin(async move {
            if repos.is_empty() {
                return Ok(Metered {
                    value: Vec::new(),
                    usage: Usage::NONE,
                });
            }
            let (query, variables) = planning::definitions_query(&repos);
            let answer = self.graphql(&query, variables).await?;
            read_graphql(&answer, "planning definitions", |body| {
                planning::parse_definitions(body, &repos)
            })
        })
    }

    fn create_issue(
        &self,
        new: NewIssue,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut lookups = self.lookups();
            let repo_id = self.repo_id(&new.repo).await?;
            let label_ids = if new.picks.labels.is_empty() {
                Vec::new()
            } else {
                self.resolve_label_ids(&new.repo, &new.picks.labels, &mut lookups)
                    .await?
            };
            let (query, variables) = create_issue_mutation(&repo_id.value, &new, &label_ids);
            let what = new.repo.full_name();
            let answer = self.graphql_write(&query, variables).await?;
            let created = comment_writes::read_write(&answer, &what, |body| {
                parse_issue_mutation(body, &what)
            })?;
            Ok(Metered {
                value: created.value,
                usage: created.usage.plus(repo_id.usage).plus(lookups.report()),
            })
        })
    }

    fn add_to_project(
        &self,
        add: ProjectAdd,
    ) -> BoxFuture<'_, Result<Metered<RemoteProjectItem>, GithubError>> {
        Box::pin(async move {
            let variables = serde_json::json!({
                "project": add.project_id,
                "content": add.content_id,
            });
            let query = format!("{ADD_ITEM_MUTATION}\n{ITEM_FRAGMENTS}");
            let answer = self.graphql_write(&query, variables).await?;
            comment_writes::read_write(&answer, &add.content_id, |body| parse_add_item(body, &add))
        })
    }

    fn batch_project_item_writes(
        &self,
        mutations: Vec<BatchItemMutation>,
    ) -> BoxFuture<'_, Result<Metered<BatchItemResults>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = batch::build_request(&mutations);
            let answer = self.graphql_write(&query, variables).await?;
            comment_writes::read_write(&answer, "project item batch", |body| {
                batch::parse_response(body, &mutations)
            })
        })
    }

    fn find_created_issue(
        &self,
        query: CreatedIssueQuery,
    ) -> BoxFuture<'_, Result<Metered<Option<RemoteIssue>>, GithubError>> {
        Box::pin(async move {
            let login = self.login().await?;
            let answer = self
                .rest_get(&created_issues_path(&query, &login.value), None)
                .await?;
            if !answer.status.is_success() {
                return Err(error_for(
                    answer.status,
                    &answer.headers,
                    &query.repo.full_name(),
                ));
            }
            Ok(Metered {
                value: find_created(&answer.body, &query)?,
                usage: login.usage.plus(Usage::rest(1)),
            })
        })
    }

    fn add_comment(
        &self,
        new: NewComment,
    ) -> BoxFuture<'_, Result<Metered<PostedComment>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = comment_writes::add_comment_request(&new);
            let answer = self.graphql_write(&query, variables).await?;
            comment_writes::read_write(&answer, &new.issue_id, |body| {
                comment_writes::parse_posted(body, &new)
            })
        })
    }

    fn update_comment(
        &self,
        edit: CommentEdit,
    ) -> BoxFuture<'_, Result<Metered<Comment>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = comment_writes::update_comment_request(&edit);
            let answer = self.graphql_write(&query, variables).await?;
            comment_writes::read_write(&answer, &edit.comment_id, |body| {
                comment_writes::parse_edited(body, &edit)
            })
        })
    }

    fn delete_comment(
        &self,
        comment_id: String,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = comment_writes::delete_comment_request(&comment_id);
            let answer = self.graphql_write(&query, variables).await?;
            comment_writes::read_write(&answer, &comment_id, |body| {
                comment_writes::parse_deleted(body, &comment_id)
            })
        })
    }

    fn list_comments_of_issue(
        &self,
        query: IssueCommentsQuery,
    ) -> BoxFuture<'_, Result<Metered<Vec<Comment>>, GithubError>> {
        Box::pin(async move {
            let what = format!("{}#{}", query.repo.full_name(), query.issue_number);
            let answer = self
                .rest_get(&comment_writes::issue_comments_path(&query), None)
                .await?;
            if !answer.status.is_success() {
                return Err(error_for(answer.status, &answer.headers, &what));
            }
            Ok(Metered {
                value: parse_comments(&answer.body, &query.repo)?.comments,
                usage: Usage::rest(1),
            })
        })
    }

    fn cached_project(&self, project_id: &str) -> Option<RemoteProject> {
        self.known_layout(project_id).map(|layout| layout.project)
    }

    fn forget_project(&self, project_id: &str) {
        self.remember_layout(project_id, None);
    }

    fn read_project_workflows(
        &self,
        project_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<Metered<super::ProjectWorkflowsRead>, GithubError>> {
        Box::pin(async move {
            let answer = self
                .graphql(
                    PROJECT_WORKFLOWS_QUERY,
                    serde_json::json!({ "ids": project_ids }),
                )
                .await?;
            let read = read_graphql(&answer, "the Projects' workflows", parse_project_workflows)?;
            // The layout kept in memory takes them too: a `304` items read hands it back
            // (`cached_project`), and must not bring back the workflows it held before.
            if let Ok(mut layouts) = self.layouts.lock() {
                for (id, workflows) in &read.value {
                    if let Some(layout) = layouts.get_mut(id) {
                        layout.project.workflows.clone_from(workflows);
                    }
                }
            }
            Ok(read)
        })
    }

    fn rate_limits(&self) -> Vec<RateReading> {
        self.rates
            .lock()
            .map(|rates| rates.values().copied().collect())
            .unwrap_or_default()
    }

    fn create_project(
        &self,
        new: NewProject,
    ) -> BoxFuture<'_, Result<Metered<CreatedProject>, GithubError>> {
        Box::pin(async move {
            let what = new.repo.full_name();
            let variables = serde_json::json!({ "owner": new.repo.owner, "name": new.repo.name });
            let ids = self
                .graphql(project_writes::OWNER_AND_REPO_QUERY, variables)
                .await?;
            let ids = read_graphql(&ids, &what, |body| {
                project_writes::parse_owner_and_repo(body, &new.repo)
            })?;
            let (owner, repo) = &ids.value;
            let (query, variables) =
                project_writes::create_project_request(owner, repo, &new.title);
            let answer = self.graphql_write(&query, variables).await?;
            let created = comment_writes::read_write(&answer, &new.title, |body| {
                project_writes::parse_created_project(body, &new.title)
            })?;
            Ok(Metered {
                value: created.value,
                usage: created.usage.plus(ids.usage),
            })
        })
    }

    fn set_field_options(
        &self,
        change: FieldOptions,
    ) -> BoxFuture<'_, Result<Metered<ProjectField>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = project_writes::set_options_request(&change);
            let answer = self.graphql_write(&query, variables).await?;
            let field = comment_writes::read_write(&answer, &change.field_id, |body| {
                project_writes::parse_field(body, &change.field_id)
            })?;
            // The items read asks for the fields it knows: find them again.
            self.remember_layout(&change.project_id, None);
            Ok(field)
        })
    }

    fn create_field(
        &self,
        new: NewField,
    ) -> BoxFuture<'_, Result<Metered<ProjectField>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = project_writes::create_field_request(&new);
            let answer = self.graphql_write(&query, variables).await?;
            let field = comment_writes::read_write(&answer, &new.name, |body| {
                project_writes::parse_field(body, &new.name)
            })?;
            self.remember_layout(&new.project_id, None);
            Ok(field)
        })
    }

    fn set_project_readme(
        &self,
        change: ReadmeChange,
    ) -> BoxFuture<'_, Result<Metered<String>, GithubError>> {
        Box::pin(async move {
            let (query, variables) = project_writes::set_readme_request(&change);
            let answer = self.graphql_write(&query, variables).await?;
            let written = comment_writes::read_write(&answer, &change.project_id, |body| {
                project_writes::parse_set_readme(body, &change.project_id)
            })?;
            // The layout kept in memory takes it too: a `304` items read hands it back
            // (`cached_project`), and must not bring back the readme it held before.
            if let Ok(mut layouts) = self.layouts.lock()
                && let Some(layout) = layouts.get_mut(&change.project_id)
            {
                layout.project.readme = Some(written.value.clone()).filter(|r| !r.is_empty());
            }
            Ok(written)
        })
    }

    fn link_repository(
        &self,
        link: RepositoryLink,
    ) -> BoxFuture<'_, Result<Metered<RepoRef>, GithubError>> {
        Box::pin(async move {
            let repo_id = self.repo_id(&link.repo).await?;
            let variables = serde_json::json!({
                "project": link.project_id,
                "repo": repo_id.value,
            });
            let answer = self
                .graphql_write(project_writes::LINK_MUTATION, variables)
                .await?;
            let linked = comment_writes::read_write(&answer, &link.repo.full_name(), |body| {
                project_writes::parse_link(body, &link.repo)
            })?;
            self.remember_layout(&link.project_id, None);
            Ok(Metered {
                value: linked.value,
                usage: linked.usage.plus(repo_id.usage),
            })
        })
    }

    fn find_created_project(
        &self,
        query: CreatedProjectQuery,
    ) -> BoxFuture<'_, Result<Metered<Option<CreatedProject>>, GithubError>> {
        Box::pin(async move {
            let request = format!(
                "{}\n{}\n{}",
                project_writes::NEWEST_PROJECTS_QUERY,
                project_writes::PROJECT_FRAGMENT,
                project_writes::FIELD_FRAGMENT
            );
            let answer = self.graphql(&request, serde_json::json!({})).await?;
            read_graphql(&answer, &query.title, |body| {
                project_writes::parse_newest_projects(body, &query)
            })
        })
    }

    fn read_project(
        &self,
        project_id: String,
    ) -> BoxFuture<'_, Result<Metered<Option<RemoteProject>>, GithubError>> {
        Box::pin(async move {
            let request = format!(
                "{}\n{}\n{}",
                project_writes::READ_PROJECT_QUERY,
                project_writes::PROJECT_FRAGMENT,
                project_writes::FIELD_FRAGMENT
            );
            let answer = self
                .graphql(&request, serde_json::json!({ "id": project_id }))
                .await?;
            read_graphql(&answer, &project_id, |body| {
                project_writes::parse_read_project(body, &project_id)
            })
        })
    }

    fn list_notifications(
        &self,
        query: super::NotificationsQuery,
    ) -> BoxFuture<'_, Result<Metered<super::NotificationsResponse>, GithubError>> {
        Box::pin(async move { self.list_notifications_impl(query).await })
    }

    fn mark_notification_read(
        &self,
        thread_id: &str,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        let thread_id = thread_id.to_string();
        Box::pin(async move { self.mark_notification_read_impl(&thread_id).await })
    }

    fn mark_notification_done(
        &self,
        thread_id: &str,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        let thread_id = thread_id.to_string();
        Box::pin(async move { self.mark_notification_done_impl(&thread_id).await })
    }

    fn list_releases(
        &self,
        query: super::ReleasesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::ReleasesPage>>, GithubError>> {
        Box::pin(releases::list_releases(self, query))
    }

    fn list_tags(
        &self,
        query: super::TagsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::TagsPage>>, GithubError>> {
        Box::pin(releases::list_tags(self, query))
    }

    fn list_milestones(
        &self,
        query: super::MilestonesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::MilestonesPage>>, GithubError>> {
        Box::pin(releases::list_milestones(self, query))
    }

    fn compare_release_commits(
        &self,
        query: super::CompareCommitsQuery,
    ) -> BoxFuture<'_, Result<Metered<super::CompareCommitsResult>, GithubError>> {
        Box::pin(releases::compare_release_commits(self, query))
    }

    fn list_milestone_candidates(
        &self,
        query: super::MilestoneCandidatesQuery,
    ) -> BoxFuture<'_, Result<Metered<Vec<crate::releases::MilestoneCandidate>>, GithubError>> {
        Box::pin(releases::list_milestone_candidates(self, query))
    }

    fn generate_release_notes(
        &self,
        input: super::GenerateNotesInput,
    ) -> BoxFuture<'_, Result<Metered<super::GeneratedNotesResponse>, GithubError>> {
        Box::pin(releases::generate_release_notes(self, input))
    }

    fn create_release_draft(
        &self,
        draft: super::NewReleaseDraft,
    ) -> BoxFuture<'_, Result<Metered<crate::releases::RemoteRelease>, GithubError>> {
        Box::pin(releases::create_release_draft(self, draft))
    }

    fn update_release(
        &self,
        patch: super::ReleasePatch,
    ) -> BoxFuture<'_, Result<Metered<crate::releases::RemoteRelease>, GithubError>> {
        Box::pin(releases::update_release(self, patch))
    }

    fn get_release(
        &self,
        repo: RepoRef,
        database_id: u64,
    ) -> BoxFuture<'_, Result<Metered<Option<crate::releases::RemoteRelease>>, GithubError>> {
        Box::pin(releases::get_release(self, repo, database_id))
    }

    fn list_workflows(
        &self,
        query: super::WorkflowsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::WorkflowsPage>>, GithubError>> {
        Box::pin(async move { self.actions_list_workflows(query).await })
    }

    fn list_workflow_runs(
        &self,
        query: super::WorkflowRunsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::WorkflowRunsPage>>, GithubError>> {
        Box::pin(async move { self.actions_list_runs(query).await })
    }

    fn get_workflow_run(
        &self,
        repo: RepoRef,
        run_id: u64,
    ) -> BoxFuture<'_, Result<Metered<crate::actions::model::WorkflowRun>, GithubError>> {
        Box::pin(async move { self.actions_get_run(repo, run_id).await })
    }

    fn list_run_jobs(
        &self,
        query: super::RunJobsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::RunJobsPage>>, GithubError>> {
        Box::pin(async move { self.actions_list_run_jobs(query).await })
    }

    fn get_workflow_file(
        &self,
        repo: RepoRef,
        path: String,
        git_ref: String,
    ) -> BoxFuture<'_, Result<Metered<String>, GithubError>> {
        Box::pin(async move { self.actions_get_workflow_file(repo, path, git_ref).await })
    }

    fn dispatch_workflow(
        &self,
        dispatch: super::WorkflowDispatchCall,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move { self.actions_dispatch_workflow(dispatch).await })
    }

    fn rerun_workflow_run(
        &self,
        rerun: super::RerunWorkflowCall,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move { self.actions_rerun_workflow_run(rerun).await })
    }

    fn cancel_workflow_run(
        &self,
        repo: RepoRef,
        run_id: u64,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move { self.actions_cancel_workflow_run(repo, run_id).await })
    }

    fn get_job_log_redirect(
        &self,
        repo: RepoRef,
        job_id: u64,
    ) -> BoxFuture<'_, Result<Metered<String>, GithubError>> {
        Box::pin(async move { self.actions_get_job_log_redirect(repo, job_id).await })
    }

    fn head_signed_url(
        &self,
        signed_url: String,
    ) -> BoxFuture<'_, Result<super::SignedHeadResponse, GithubError>> {
        Box::pin(async move { self.actions_head_signed_url(signed_url).await })
    }

    fn get_signed_url_range(
        &self,
        signed_url: String,
        start: u64,
        end: u64,
        max_bytes: u64,
    ) -> BoxFuture<'_, Result<super::SignedRangeResponse, GithubError>> {
        Box::pin(async move {
            self.actions_get_signed_url_range(signed_url, start, end, max_bytes)
                .await
        })
    }

    fn probe_pull_requests(
        &self,
        repo: RepoRef,
        etag: Option<String>,
    ) -> BoxFuture<'_, Result<Metered<Conditional<()>>, GithubError>> {
        Box::pin(self.probe_pull_requests_impl(repo, etag))
    }

    fn list_pull_requests(
        &self,
        query: PullRequestsQuery,
    ) -> BoxFuture<'_, Result<Metered<PullRequestsPage>, GithubError>> {
        Box::pin(self.list_pull_requests_impl(query))
    }

    fn read_pr_head_checks(
        &self,
        pr_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<Metered<Vec<PrHeadChecks>>, GithubError>> {
        Box::pin(self.read_pr_head_checks_impl(pr_ids))
    }

    fn read_pr_detail_collection(
        &self,
        query: PrDetailQuery,
    ) -> BoxFuture<'_, Result<Metered<PrDetailCollectionPage>, GithubError>> {
        Box::pin(self.read_pr_detail_collection_impl(query))
    }

    fn read_actions_job_steps(
        &self,
        job: crate::prs::ActionsJobRef,
    ) -> BoxFuture<'_, Result<Metered<Vec<crate::prs::FailedStep>>, GithubError>> {
        Box::pin(self.read_actions_job_steps_impl(job))
    }

    fn add_pr_comment(
        &self,
        pr_id: String,
        body: String,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::PrComment>, GithubError>> {
        Box::pin(self.add_pr_comment_impl(pr_id, body))
    }

    fn submit_pr_review(
        &self,
        review: NewPrReview,
    ) -> BoxFuture<'_, Result<Metered<SubmittedPrReview>, GithubError>> {
        Box::pin(self.submit_pr_review_impl(review))
    }

    fn set_pr_draft(
        &self,
        pr_id: String,
        is_draft: bool,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::RemotePullRequest>, GithubError>> {
        Box::pin(self.set_pr_draft_impl(pr_id, is_draft))
    }

    fn rerun_failed_actions_jobs(
        &self,
        repo: RepoRef,
        run_id: u64,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(self.rerun_failed_actions_jobs_impl(repo, run_id))
    }

    fn rerequest_check_suite(
        &self,
        repo: RepoRef,
        check_suite_id: u64,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(self.rerequest_check_suite_impl(repo, check_suite_id))
    }

    fn merge_pr(
        &self,
        req: MergePrRequest,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::RemotePullRequest>, GithubError>> {
        Box::pin(self.merge_pr_impl(req))
    }

    fn delete_pr_branch(
        &self,
        req: DeleteRefRequest,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(self.delete_pr_branch_impl(req))
    }

    fn request_pr_reviewer(
        &self,
        repo: RepoRef,
        number: u64,
        reviewer_login: String,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::RequestedReviewer>, GithubError>> {
        Box::pin(self.request_pr_reviewer_impl(repo, number, reviewer_login))
    }

    fn repository_access(
        &self,
        repo: RepoRef,
    ) -> BoxFuture<'_, Result<Metered<crate::github::RepoAccess>, GithubError>> {
        Box::pin(self.repository_access_impl(repo))
    }

    fn create_private_repository(
        &self,
        name: String,
    ) -> BoxFuture<'_, Result<Metered<RepoRef>, GithubError>> {
        Box::pin(self.create_private_repository_impl(name))
    }

    fn read_file(
        &self,
        query: crate::github::FileQuery,
    ) -> BoxFuture<'_, Result<Metered<crate::github::FileRead>, GithubError>> {
        Box::pin(self.read_file_impl(query))
    }

    fn write_file(
        &self,
        write: crate::github::FileWrite,
    ) -> BoxFuture<'_, Result<Metered<crate::github::FileWritten>, GithubError>> {
        Box::pin(self.write_file_impl(write))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::NewIssuePicks;
    use reqwest::header::HeaderValue;

    fn repo() -> RepoRef {
        RepoRef {
            owner: "kuxyy".into(),
            name: "pard".into(),
        }
    }

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, HeaderValue::from_static(value));
        }
        map
    }

    #[test]
    fn an_issues_page_leaves_pull_requests_out() {
        let body = r#"[
          {"node_id":"I_1","number":1,"title":"First","body":null,"state":"open",
           "labels":[{"name":"bug","color":"d73a4a"},{"name":"ui"}],
           "assignees":[{"login":"kuxyy","avatar_url":"https://avatars.githubusercontent.com/u/1?v=4"},
                        {"login":"bot"}],
           "updated_at":"2026-12-08T17:51:58Z"},
          {"node_id":"PR_2","number":2,"title":"A PR","body":"x","state":"open","labels":[],
           "updated_at":"2026-12-09T18:00:00Z","pull_request":{"url":"x"}},
          {"node_id":"I_3","number":3,"title":"Third","body":"text","state":"closed",
           "labels":[],"updated_at":"2026-12-09T09:00:00Z"}
        ]"#;
        let page = parse_issues(body, &repo()).unwrap();
        let issues = &page.issues;
        assert_eq!(issues.iter().map(|i| i.number).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(
            (page.listed, page.newest.as_deref()),
            (
                vec!["I_1".to_string(), "PR_2".into(), "I_3".into()],
                Some("2026-12-09T18:00:00Z")
            ),
            "the pull request is counted, so the page's size and `since` see it"
        );
        assert_eq!(issues[0].body, "");
        assert_eq!(
            issues[0].labels,
            [
                Label {
                    name: "bug".into(),
                    color: "d73a4a".into()
                },
                Label {
                    name: "ui".into(),
                    color: String::new()
                }
            ]
        );
        assert_eq!(
            issues[0].assignees,
            [
                Assignee {
                    login: "kuxyy".into(),
                    avatar_url: "https://avatars.githubusercontent.com/u/1?v=4".into()
                },
                Assignee {
                    login: "bot".into(),
                    avatar_url: String::new()
                }
            ]
        );
        assert_eq!(issues[1].assignees, [], "no assignees key, none assigned");
        assert_eq!(issues[1].state, IssueState::Closed);
        assert_eq!(issues[1].repo, repo());
    }

    #[test]
    fn the_issues_path_asks_for_the_oldest_update_first() {
        let query = IssuesQuery {
            repo: repo(),
            since: Some("2026-12-08T17:51:58Z".into()),
            page: 2,
            etag: None,
        };
        assert_eq!(
            issues_path(&query),
            "repos/kuxyy/pard/issues?state=all&sort=updated&direction=asc&per_page=100&page=2&since=2026-12-08T17:51:58Z"
        );
    }

    /// Shapes from GitHub's REST reference for `issues/comments`, trimmed: a comment on an
    /// issue, one on a pull request (same `issue_url` form, `/pull/` in `html_url`) and one by a
    /// deleted account.
    #[test]
    fn a_comments_page_leaves_pull_request_comments_out() {
        let body = r#"[
          {"id":11,"node_id":"IC_11","body":"First","created_at":"2026-12-09T10:00:00Z",
           "updated_at":"2026-12-09T11:00:00Z",
           "user":{"login":"kuxyy","avatar_url":"https://avatars.githubusercontent.com/u/1?v=4"},
           "issue_url":"https://api.github.com/repos/kuxyy/pard/issues/3",
           "html_url":"https://github.com/kuxyy/pard/issues/3#issuecomment-11"},
          {"id":12,"node_id":"IC_12","body":"On a PR","created_at":"2026-12-09T10:00:00Z",
           "updated_at":"2026-12-09T13:00:00Z","user":{"login":"bot"},
           "issue_url":"https://api.github.com/repos/kuxyy/pard/issues/4",
           "html_url":"https://github.com/kuxyy/pard/pull/4#issuecomment-12"},
          {"id":13,"node_id":"IC_13","body":null,"created_at":"2026-12-09T12:00:00Z",
           "updated_at":"2026-12-09T12:00:00Z","user":null,
           "issue_url":"https://api.github.com/repos/kuxyy/pard/issues/3",
           "html_url":"https://github.com/kuxyy/pard/issues/3#issuecomment-13"}
        ]"#;
        let page = parse_comments(body, &repo()).unwrap();
        let comments = &page.comments;
        assert_eq!(
            comments[0],
            Comment {
                node_id: "IC_11".into(),
                database_id: 11,
                repo: repo(),
                issue_number: 3,
                author_login: "kuxyy".into(),
                author_avatar_url: "https://avatars.githubusercontent.com/u/1?v=4".into(),
                body: "First".into(),
                created_at: "2026-12-09T10:00:00Z".into(),
                updated_at: "2026-12-09T11:00:00Z".into(),
            }
        );
        assert_eq!(comments.len(), 2, "the pull request's comment is left out");
        assert_eq!(
            (page.listed, page.newest.as_deref()),
            (
                vec!["IC_11".to_string(), "IC_12".into(), "IC_13".into()],
                Some("2026-12-09T13:00:00Z")
            ),
            "but it is counted, so the page's size and `since` see it"
        );
        assert_eq!(
            (comments[1].author_login.as_str(), comments[1].body.as_str()),
            ("ghost", "")
        );
        // An `issue_url` that names no number is an answer the adapter cannot read.
        let broken = body.replacen("/issues/3\"", "/issues/x\"", 1);
        assert!(matches!(
            parse_comments(&broken, &repo()),
            Err(GithubError::Unexpected(_))
        ));
    }

    #[test]
    fn the_comments_path_asks_for_the_oldest_update_first() {
        let query = CommentsQuery {
            repo: repo(),
            since: Some("2026-12-08T17:51:58Z".into()),
            page: 3,
            etag: None,
        };
        assert_eq!(
            comments_path(&query),
            "repos/kuxyy/pard/issues/comments?sort=updated&direction=asc&per_page=100&page=3&since=2026-12-08T17:51:58Z"
        );
    }

    #[test]
    fn the_link_header_tells_whether_a_next_page_exists() {
        let next = r#"<https://api.github.com/repositories/1/issues?page=2>; rel="next", <https://api.github.com/repositories/1/issues?page=5>; rel="last""#;
        let last = r#"<https://api.github.com/repositories/1/issues?page=1>; rel="prev", <https://api.github.com/repositories/1/issues?page=1>; rel="first""#;
        assert!(has_next_page(Some(next)));
        assert!(!has_next_page(Some(last)));
        assert!(!has_next_page(None));
        assert_eq!(last_page(Some(next)), Some(5));
        assert_eq!(
            last_page(Some(last)),
            None,
            "the last page has no rel=\"last\""
        );
        assert_eq!(last_page(None), None);
    }

    #[test]
    fn failed_statuses_become_the_ports_errors() {
        let none = HeaderMap::new();
        assert_eq!(
            error_for(StatusCode::UNAUTHORIZED, &none, "kuxyy/pard"),
            GithubError::Unauthorized
        );
        assert_eq!(
            error_for(StatusCode::NOT_FOUND, &none, "kuxyy/pard"),
            GithubError::NotFound("kuxyy/pard".into())
        );
        // A 403 without rate-limit headers is a permission problem, not a limit.
        assert!(matches!(
            error_for(StatusCode::FORBIDDEN, &none, "kuxyy/pard"),
            GithubError::Unexpected(_)
        ));
    }

    #[test]
    fn rate_limits_say_how_long_to_wait() {
        let secondary = headers(&[("retry-after", "60")]);
        assert_eq!(
            error_for(StatusCode::FORBIDDEN, &secondary, "x"),
            GithubError::RateLimited {
                retry_after_secs: Some(60),
                reset_at: None
            }
        );
        let hourly = headers(&[
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", "1796870000"),
        ]);
        assert_eq!(
            error_for(StatusCode::FORBIDDEN, &hourly, "x"),
            GithubError::RateLimited {
                retry_after_secs: None,
                reset_at: Some(Timestamp(1_796_870_000_000))
            }
        );
        assert!(matches!(
            error_for(StatusCode::TOO_MANY_REQUESTS, &HeaderMap::new(), "x"),
            GithubError::RateLimited { .. }
        ));
    }

    /// GitHub sends these headers on REST and GraphQL answers alike.
    #[test]
    fn rate_limit_headers_become_a_reading() {
        let rest = headers(&[
            ("x-ratelimit-limit", "5000"),
            ("x-ratelimit-remaining", "4987"),
            ("x-ratelimit-used", "13"),
            ("x-ratelimit-reset", "1796870000"),
            ("x-ratelimit-resource", "core"),
        ]);
        assert_eq!(
            rate_reading(&rest),
            Some(RateReading {
                resource: RateResource::Rest,
                limit: 5000,
                remaining: 4987,
                used: 13,
                reset_at: Timestamp(1_796_870_000_000),
            })
        );
        let graphql = headers(&[
            ("x-ratelimit-limit", "5000"),
            ("x-ratelimit-remaining", "4998"),
            ("x-ratelimit-used", "2"),
            ("x-ratelimit-reset", "1796870000"),
            ("x-ratelimit-resource", "graphql"),
        ]);
        assert_eq!(
            rate_reading(&graphql).map(|r| r.resource),
            Some(RateResource::Graphql)
        );
        let search = headers(&[
            ("x-ratelimit-limit", "30"),
            ("x-ratelimit-remaining", "29"),
            ("x-ratelimit-used", "1"),
            ("x-ratelimit-reset", "1796870000"),
            ("x-ratelimit-resource", "search"),
        ]);
        assert_eq!(rate_reading(&search), None, "a limit the app does not use");
        assert_eq!(rate_reading(&HeaderMap::new()), None);
    }

    #[test]
    fn the_viewer_carries_what_the_query_cost() {
        let body = r#"{"data":{"viewer":{"login":"kuxyy"},"rateLimit":{"cost":1}}}"#;
        let viewer = parse_viewer(body).unwrap();
        assert_eq!(viewer.value.login, "kuxyy");
        assert_eq!(viewer.usage, Usage::graphql(1));
    }

    #[test]
    fn a_links_page_carries_each_open_issues_links_and_the_next_cursor() {
        let body = r#"{"data":{"repository":{"issues":{
          "pageInfo":{"hasNextPage":true,"endCursor":"C1"},
          "nodes":[
            {"id":"I_1","subIssues":{"nodes":[{"id":"I_2"}]},"blockedBy":{"nodes":[{"id":"I_3"}]}},
            {"id":"I_2","subIssues":{"nodes":[]},"blockedBy":{"nodes":[]}}
          ]}},"rateLimit":{"cost":2}}}"#;
        let page = parse_links(body, &repo()).unwrap();
        assert_eq!(page.usage, Usage::graphql(2));
        assert_eq!(page.value.end_cursor.as_deref(), Some("C1"));
        assert_eq!(
            page.value.issues[0],
            RemoteIssueLinks {
                node_id: "I_1".into(),
                sub_issues: vec!["I_2".into()],
                blocked_by: vec!["I_3".into()],
            }
        );

        let last = body.replace("\"hasNextPage\":true", "\"hasNextPage\":false");
        assert_eq!(parse_links(&last, &repo()).unwrap().value.end_cursor, None);
    }

    /// GitHub's answer on 2026-12-10 for a repository that does not exist.
    #[test]
    fn a_missing_repository_in_graphql_is_not_found() {
        let body = r#"{"data":{"repository":null,"rateLimit":{"cost":1}},"errors":[{"type":"NOT_FOUND","path":["repository"],"locations":[{"line":1,"column":9}],"message":"Could not resolve to a Repository with the name 'kuxyy/pard'."}]}"#;
        assert_eq!(
            parse_links(body, &repo()).unwrap_err(),
            GithubError::NotFound("kuxyy/pard".into())
        );
    }

    fn batch_item(owner: &str, name: &str, first: u32, after: Option<&str>) -> LinksBatchItem {
        LinksBatchItem {
            repo: RepoRef::new(owner, name),
            first,
            after: after.map(str::to_string),
        }
    }

    /// Owners, names and cursors travel as variables: a name with GraphQL syntax in it cannot
    /// change the query.
    #[test]
    fn a_links_batch_aliases_each_repository_with_its_own_variables() {
        let queries = [
            batch_item("kuxyy", "pard", 20, None),
            batch_item("rust-lang", "rust\") { x }", 500, Some("C9")),
        ];
        let (query, variables) = links_batch_query(&queries);
        assert!(query.starts_with(
            "query($o0: String!, $n0: String!, $f0: Int!, $a0: String, \
             $o1: String!, $n1: String!, $f1: Int!, $a1: String) {"
        ));
        assert!(query.contains("r0: repository(owner: $o0, name: $n0)"));
        assert!(query.contains("r1: repository(owner: $o1, name: $n1)"));
        assert!(query.contains("issues(states: OPEN, first: $f1, after: $a1)"));
        assert!(query.contains("subIssues(first: 50)"));
        assert!(query.contains("blockedBy(first: 50)"));
        assert!(query.contains("rateLimit { cost }"));
        assert!(!query.contains("rust-lang") && !query.contains("{ x }"));
        assert_eq!(
            variables,
            serde_json::json!({
                "o0": "kuxyy", "n0": "pard", "f0": 20, "a0": null,
                "o1": "rust-lang", "n1": "rust\") { x }", "f1": 100, "a1": "C9",
            }),
            "first is capped at GitHub's 100"
        );
    }

    #[test]
    fn a_links_batch_answer_comes_back_per_repository_in_order() {
        let queries = [
            batch_item("kuxyy", "pard", 2, None),
            batch_item("kuxyy", "site", 1, Some("C0")),
        ];
        let body = r#"{"data":{
          "r0":{"issues":{"pageInfo":{"hasNextPage":true,"endCursor":"C2"},"nodes":[
            {"id":"I_1","subIssues":{"nodes":[{"id":"I_2"}]},"blockedBy":{"nodes":[]}},
            {"id":"I_2","subIssues":{"nodes":[]},"blockedBy":{"nodes":[{"id":"I_1"}]}}]}},
          "r1":{"issues":{"pageInfo":{"hasNextPage":false,"endCursor":"C1"},"nodes":[
            {"id":"I_9","subIssues":{"nodes":[]},"blockedBy":{"nodes":[]}}]}},
          "rateLimit":{"cost":1}}}"#;
        let answer = parse_links_batch(body, &queries).unwrap();
        assert_eq!(answer.usage, Usage::graphql(1));
        let [(pard, first), (site, second)] = answer.value.as_slice() else {
            panic!("two repositories");
        };
        assert_eq!((pard, site), (&queries[0].repo, &queries[1].repo));
        let first = first.as_ref().unwrap();
        assert_eq!(first.end_cursor.as_deref(), Some("C2"));
        assert_eq!(
            first.issues[1],
            RemoteIssueLinks {
                node_id: "I_2".into(),
                sub_issues: vec![],
                blocked_by: vec!["I_1".into()],
            }
        );
        let second = second.as_ref().unwrap();
        assert_eq!(second.end_cursor, None, "no next page");
        assert_eq!(second.issues.len(), 1);
    }

    /// GitHub answers the other aliases when one repository is gone: `rN: null` with a
    /// `NOT_FOUND` error at its path.
    #[test]
    fn a_gone_repository_in_a_links_batch_fails_alone() {
        let queries = [
            batch_item("kuxyy", "gone", 5, None),
            batch_item("kuxyy", "pard", 5, None),
        ];
        let body = r#"{"data":{"r0":null,
          "r1":{"issues":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]}},
          "rateLimit":{"cost":1}},
          "errors":[{"type":"NOT_FOUND","path":["r0"],"locations":[{"line":2,"column":3}],
            "message":"Could not resolve to a Repository with the name 'kuxyy/gone'."}]}"#;
        let answer = parse_links_batch(body, &queries).unwrap();
        assert_eq!(
            answer.value[0].1,
            Err(GithubError::NotFound("kuxyy/gone".into()))
        );
        assert!(answer.value[1].1.is_ok());
    }

    #[test]
    fn a_links_batch_without_its_cost_is_charged_by_the_issues_it_asked_for() {
        let queries = [
            batch_item("kuxyy", "pard", 60, None),
            batch_item("kuxyy", "site", 40, None),
        ];
        let body = r#"{"data":{
          "r0":{"issues":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]}},
          "r1":{"issues":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]}}}}"#;
        assert_eq!(
            parse_links_batch(body, &queries).unwrap().usage,
            Usage::graphql(2)
        );
        assert_eq!(links_batch_usage(&queries[..1]), Usage::graphql(2));
        assert_eq!(links_batch_usage(&[]), Usage::NONE);
    }

    #[test]
    fn a_rate_limit_or_an_error_outside_the_aliases_fails_the_whole_links_batch() {
        let queries = [batch_item("kuxyy", "pard", 5, None)];
        let limited = r#"{"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#;
        assert!(matches!(
            parse_links_batch(limited, &queries),
            Err(GithubError::RateLimited { .. })
        ));
        let broken = r#"{"errors":[{"message":"Parse error on \"}\""}]}"#;
        assert!(matches!(
            parse_links_batch(broken, &queries),
            Err(GithubError::Unexpected(_))
        ));
    }

    /// An empty batch asks GitHub nothing.
    #[tokio::test]
    async fn an_empty_links_batch_makes_no_call() {
        let github = RealGithub::new("token".into());
        let answer = github.list_issue_links_batch(Vec::new()).await.unwrap();
        assert_eq!(answer.value, Vec::new());
        assert_eq!(answer.usage, Usage::NONE);
    }

    /// Trimmed from GitHub's answer for the test Project on 2026-12-10, with the field names,
    /// options and iterations the query asks for.
    const LAYOUT: &str = r#"{"data":{"node":{"number":1,"title":"teste marco 0",
          "owner":{"__typename":"User","login":"kuxyy"},
          "repositories":{"nodes":[{"nameWithOwner":"kuxyy/pard"},null,{"nameWithOwner":"kuxyy/site"}]},
          "workflows":{"nodes":[
            {"id":"PWF_6","name":"Item added to project","enabled":true,
             "createdAt":"2026-12-08T18:13:24Z","updatedAt":"2026-12-08T18:13:24Z"},
            null,
            {"id":"PWF_7","name":"Auto-add to project","enabled":false,
             "createdAt":"2026-12-12T00:54:20Z","updatedAt":"2026-12-12T00:54:20Z"}]},
          "fields":{"nodes":[
            {"id":"F_title","databaseId":457776128,"name":"Title","dataType":"TITLE"},
            {"id":"F_status","databaseId":457776130,"name":"Status","dataType":"SINGLE_SELECT",
             "options":[{"id":"f75ad846","name":"Todo"},{"id":"47fc9ee4","name":"In Progress"},
                        {"id":"98236657","name":"Done"}]},
            {"id":"F_repo","databaseId":457776134,"name":"Repository","dataType":"REPOSITORY"},
            {"id":"F_prio","databaseId":457776142,"name":"Prioridade","dataType":"SINGLE_SELECT",
             "options":[{"id":"o1","name":"Urgente"},{"id":"o2","name":"Baixa"}]},
            {"id":"F_cycle","databaseId":457776151,"name":"Ciclo","dataType":"ITERATION",
             "configuration":{
               "iterations":[{"id":"c3","title":"Ciclo 3","startDate":"2026-12-21","duration":7},
                             {"id":"c2","title":"Ciclo 2","startDate":"2026-12-14","duration":7}],
               "completedIterations":[{"id":"c1","title":"Ciclo 1","startDate":"2026-12-07","duration":7}]}},
            {},
            {"id":"F_est","databaseId":457776160,"name":"Estimate","dataType":"NUMBER"}]}},
          "rateLimit":{"cost":1}}}"#;

    /// ADR-0011 decision 6: the layout query brings the Project's workflows at no extra
    /// cost (api-proof.md › Auto-add).
    #[test]
    fn a_project_layout_carries_the_workflows() {
        let project = parse_project_layout(LAYOUT, "PVT_1").unwrap().value.project;
        assert_eq!(
            project.workflows,
            [
                ProjectWorkflow {
                    id: "PWF_6".into(),
                    name: "Item added to project".into(),
                    enabled: true,
                    created_at: "2026-12-08T18:13:24Z".into(),
                    updated_at: "2026-12-08T18:13:24Z".into(),
                },
                ProjectWorkflow {
                    id: "PWF_7".into(),
                    name: "Auto-add to project".into(),
                    enabled: false,
                    created_at: "2026-12-12T00:54:20Z".into(),
                    updated_at: "2026-12-12T00:54:20Z".into(),
                },
            ]
        );
        assert_eq!(
            project
                .enabled_workflow(crate::model::ITEM_ADDED_WORKFLOW)
                .map(|w| w.id.as_str()),
            Some("PWF_6")
        );
        assert_eq!(
            project.enabled_workflow(crate::model::AUTO_ADD_WORKFLOW),
            None
        );
        assert!(
            PROJECT_QUERY
                .contains("workflows(first: 20) { nodes { id name enabled createdAt updatedAt } }")
        );
    }

    /// Issue #35: one `nodes(ids:)` query brings every chosen Project's workflows for 1 point;
    /// a Project GitHub no longer shows is left out without failing the others.
    #[test]
    fn the_workflows_of_several_projects_come_in_one_point() {
        let body = r#"{"data":{"nodes":[
            {"id":"PVT_1","workflows":{"nodes":[
              {"id":"PWF_6","name":"Item added to project","enabled":false,
               "createdAt":"2026-12-08T18:13:24Z","updatedAt":"2026-12-13T09:00:00Z"}]}},
            null,
            {"id":"PVT_3","workflows":{"nodes":[]}}],
          "rateLimit":{"cost":1}},
          "errors":[{"type":"NOT_FOUND","path":["nodes",1],
            "message":"Could not resolve to a node with the global id of 'PVT_2'."}]}"#;
        let read = parse_project_workflows(body).unwrap();
        assert_eq!(read.usage, Usage::graphql(1));
        assert_eq!(
            read.value,
            [
                (
                    "PVT_1".to_string(),
                    vec![ProjectWorkflow {
                        id: "PWF_6".into(),
                        name: "Item added to project".into(),
                        enabled: false,
                        created_at: "2026-12-08T18:13:24Z".into(),
                        updated_at: "2026-12-13T09:00:00Z".into(),
                    }]
                ),
                ("PVT_3".to_string(), Vec::new()),
            ]
        );
        assert!(PROJECT_WORKFLOWS_QUERY.contains("nodes(ids: $ids)"));
        assert!(
            PROJECT_WORKFLOWS_QUERY
                .contains("workflows(first: 20) { nodes { id name enabled createdAt updatedAt } }")
        );
        let limited = r#"{"data":null,"errors":[{"type":"RATE_LIMITED","message":"limit"}]}"#;
        assert!(matches!(
            parse_project_workflows(limited),
            Err(GithubError::RateLimited { .. })
        ));
    }

    /// Issue #35: the workflows just read replace those of the layout kept in memory, so a
    /// later `304` items read (`cached_project`) never brings back the older ones.
    #[tokio::test]
    async fn read_workflows_replace_those_of_the_remembered_layout() {
        let github = RealGithub::new("test".into());
        let layout = parse_project_layout(LAYOUT, "PVT_1").unwrap().value;
        github.remember_layout("PVT_1", Some(layout));
        let body = r#"{"data":{"nodes":[{"id":"PVT_1","workflows":{"nodes":[
              {"id":"PWF_6","name":"Item added to project","enabled":false,
               "createdAt":"2026-12-08T18:13:24Z","updatedAt":"2026-12-13T09:00:00Z"}]}}],
          "rateLimit":{"cost":1}}}"#;
        *github.script.lock().unwrap() = Some(Script {
            answers: [body.to_string()].into_iter().collect(),
            asked: Vec::new(),
        });

        let read = github
            .read_project_workflows(vec!["PVT_1".into()])
            .await
            .unwrap();

        assert_eq!(read.usage, Usage::graphql(1));
        let asked = github
            .script
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .asked
            .clone();
        assert_eq!(asked, [serde_json::json!({ "ids": ["PVT_1"] })]);
        let cached = github.cached_project("PVT_1").unwrap();
        assert_eq!(cached.workflows, read.value[0].1);
        assert_eq!(
            cached.enabled_workflow(crate::model::ITEM_ADDED_WORKFLOW),
            None
        );
    }

    /// ADR-0011 decision 9: the readme, the short description and the views, in GitHub's order.
    #[test]
    fn a_project_layout_carries_the_readme_and_the_views() {
        let body = r##"{"data":{"node":{"number":1,"title":"t","readme":"# Overview",
              "shortDescription":"","owner":{"__typename":"User","login":"kuxyy"},
              "views":{"nodes":[
                {"id":"PVTV_1","number":1,"name":"Board","layout":"BOARD_LAYOUT","filter":"is:open",
                 "groupByFields":{"nodes":[]},
                 "verticalGroupByFields":{"nodes":[{"name":"Status"}]},
                 "sortByFields":{"nodes":[{"direction":"DESC","field":{"name":"Priority"}},
                                          {"direction":"ASC","field":{"name":"Title"}}]}},
                null,
                {"id":"PVTV_2","number":2,"name":"Table","layout":"TABLE_LAYOUT","filter":null,
                 "groupByFields":{"nodes":[{"name":"Cycle"}]},
                 "verticalGroupByFields":{"nodes":[]},"sortByFields":{"nodes":[]}},
                {"id":"PVTV_3","number":3,"name":"Road","layout":"ROADMAP_LAYOUT","filter":""}
              ]}},
            "rateLimit":{"cost":1}}}"##;

        let project = parse_project_layout(body, "PVT_1").unwrap().value.project;

        assert_eq!(project.readme.as_deref(), Some("# Overview"));
        assert_eq!(project.short_description, None, "empty is unset");
        let [board, table, road] = &project.views[..] else {
            panic!("{:?}", project.views);
        };
        assert_eq!(board.layout, ViewLayout::Board);
        assert_eq!(board.filter, "is:open");
        assert_eq!(board.vertical_group_by, ["Status"]);
        assert_eq!(
            board.sort_by,
            [
                ViewSort {
                    field: "Priority".into(),
                    descending: true
                },
                ViewSort {
                    field: "Title".into(),
                    descending: false
                },
            ]
        );
        assert_eq!((table.number, table.layout), (2, ViewLayout::Table));
        assert_eq!(table.group_by, ["Cycle"]);
        assert_eq!(table.filter, "");
        assert_eq!(
            (road.name.as_str(), road.layout),
            ("Road", ViewLayout::Roadmap)
        );
        assert!(PROJECT_QUERY.contains("views(first: 20)"));
        assert!(PROJECT_QUERY.contains("readme"));
        assert!(PROJECT_QUERY.contains("shortDescription"));
    }

    /// The readme GitHub answered replaces the remembered layout's, so a later `304` items read
    /// (`cached_project`) never brings back the older one.
    #[tokio::test]
    async fn a_written_readme_replaces_that_of_the_remembered_layout() {
        let github = RealGithub::new("test".into());
        let layout = parse_project_layout(LAYOUT, "PVT_1").unwrap().value;
        github.remember_layout("PVT_1", Some(layout));
        let body = r##"{"data":{"answer":{"projectV2":{"readme":"# New"}}}}"##;
        *github.script.lock().unwrap() = Some(Script {
            answers: [body.to_string()].into_iter().collect(),
            asked: Vec::new(),
        });

        let written = github
            .set_project_readme(ReadmeChange {
                project_id: "PVT_1".into(),
                readme: "# New".into(),
            })
            .await
            .unwrap();

        assert_eq!(written.value, "# New");
        let asked = github
            .script
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .asked
            .clone();
        assert_eq!(
            asked,
            [serde_json::json!({ "project": "PVT_1", "readme": "# New" })]
        );
        let cached = github.cached_project("PVT_1").unwrap();
        assert_eq!(cached.readme.as_deref(), Some("# New"));
    }

    #[test]
    fn a_project_layout_keeps_only_the_projects_own_fields() {
        let layout = parse_project_layout(LAYOUT, "PVT_1").unwrap();
        assert_eq!(layout.usage, Usage::graphql(1));
        assert_eq!(layout.value.path, "users/kuxyy/projectsV2/1");
        assert_eq!(
            layout.value.project.url, "https://github.com/users/kuxyy/projects/1",
            "its page, where its Workflows page hangs"
        );
        assert_eq!(
            layout.value.field_ids,
            [457776130, 457776142, 457776151, 457776160]
        );
        let body = LAYOUT;
        let org = body.replace("\"User\"", "\"Organization\"");
        let org_layout = parse_project_layout(&org, "PVT_1").unwrap().value;
        assert_eq!(org_layout.path, "orgs/kuxyy/projectsV2/1");
        assert_eq!(
            org_layout.project.url,
            "https://github.com/orgs/kuxyy/projects/1"
        );
        let missing = r#"{"data":{"node":null,"rateLimit":{"cost":1}}}"#;
        assert_eq!(
            parse_project_layout(missing, "PVT_1").unwrap_err(),
            GithubError::NotFound("PVT_1".into())
        );
    }

    #[test]
    fn a_project_layout_carries_the_linked_repositories() {
        let project = parse_project_layout(LAYOUT, "PVT_1").unwrap().value.project;
        assert_eq!(
            project.repositories,
            [RepoRef::new("kuxyy", "pard"), RepoRef::new("kuxyy", "site")]
        );
        assert!(PROJECT_QUERY.contains("repositories(first: 100) { nodes { nameWithOwner } }"));
    }

    #[test]
    fn a_project_layout_carries_the_title_and_the_fields_in_project_order() {
        let project = parse_project_layout(LAYOUT, "PVT_1").unwrap().value.project;
        assert_eq!(project.id, "PVT_1");
        assert_eq!(project.title, "teste marco 0");
        let fields: Vec<(&str, &str, ProjectFieldType)> = project
            .fields
            .iter()
            .map(|f| (f.id.as_str(), f.name.as_str(), f.data_type))
            .collect();
        assert_eq!(
            fields,
            [
                ("F_status", "Status", ProjectFieldType::SingleSelect),
                ("F_prio", "Prioridade", ProjectFieldType::SingleSelect),
                ("F_cycle", "Ciclo", ProjectFieldType::Iteration),
                ("F_est", "Estimate", ProjectFieldType::Number),
            ]
        );
        let options: Vec<&str> = project.fields[0]
            .options
            .iter()
            .map(|o| o.name.as_str())
            .collect();
        assert_eq!(options, ["Todo", "In Progress", "Done"]);
        assert_eq!(
            project.fields[2].iterations,
            [
                FieldIteration {
                    id: "c1".into(),
                    title: "Ciclo 1".into(),
                    start_date: "2026-12-07".into(),
                    duration: 7
                },
                FieldIteration {
                    id: "c2".into(),
                    title: "Ciclo 2".into(),
                    start_date: "2026-12-14".into(),
                    duration: 7
                },
                FieldIteration {
                    id: "c3".into(),
                    title: "Ciclo 3".into(),
                    start_date: "2026-12-21".into(),
                    duration: 7
                },
            ],
            "completed and active, oldest first"
        );
        assert!(PROJECT_QUERY.contains("options { id name }"));
        assert!(PROJECT_QUERY.contains("completedIterations"));
    }

    #[test]
    fn the_project_fields_path_sits_under_the_project() {
        let layout = ProjectLayout {
            path: "orgs/acme/projectsV2/7".into(),
            field_ids: vec![1],
            project: RemoteProject {
                id: "PVT_7".into(),
                title: String::new(),
                fields: vec![],
                repositories: vec![],
                workflows: vec![],
                url: String::new(),
                readme: None,
                short_description: None,
                views: vec![],
            },
        };
        assert_eq!(
            project_fields_path(&layout),
            "orgs/acme/projectsV2/7/fields"
        );
    }

    #[test]
    fn the_project_items_path_asks_for_the_fields_the_day_and_the_cursor() {
        let layout = ProjectLayout {
            path: "users/kuxyy/projectsV2/1".into(),
            field_ids: vec![1, 2],
            project: RemoteProject {
                id: "PVT_1".into(),
                title: String::new(),
                fields: vec![],
                repositories: vec![],
                workflows: vec![],
                url: String::new(),
                readme: None,
                short_description: None,
                views: vec![],
            },
        };
        let query = ProjectItemsQuery {
            project_id: "PVT_1".into(),
            updated_since_day: Some("2026-12-10".into()),
            after: Some("Y3Vy%3D".into()),
            etag: None,
        };
        assert_eq!(
            project_items_path(&layout, &query),
            "users/kuxyy/projectsV2/1/items?per_page=100&fields[]=1&fields[]=2&q=updated%3A%3E%3D2026-12-10&after=Y3Vy%3D"
        );
    }

    /// The `Link` header GitHub sent for the test Project on 2026-12-10.
    #[test]
    fn the_next_cursor_comes_from_the_link_header() {
        let link = r#"<https://api.github.com/user/108819606/projectsV2/1/items?per_page=2&fields%5B%5D=457776130&after=Y3Vyc29yOnYyOpKqMDAwMDAwMDAuNc4T5mTT>; rel="next""#;
        assert_eq!(
            next_after(Some(link)).as_deref(),
            Some("Y3Vyc29yOnYyOpKqMDAwMDAwMDAuNc4T5mTT")
        );
        // From page 2 on, `prev` comes first.
        let middle = r#"<https://api.github.com/user/1/projectsV2/1/items?before=B1>; rel="prev", <https://api.github.com/user/1/projectsV2/1/items?after=A2>; rel="next""#;
        assert_eq!(next_after(Some(middle)).as_deref(), Some("A2"));
        let prev_only =
            r#"<https://api.github.com/user/1/projectsV2/1/items?before=abc>; rel="prev""#;
        assert_eq!(next_after(Some(prev_only)), None);
        assert_eq!(next_after(None), None);
    }

    /// Field shapes from GitHub on 2026-12-10, trimmed.
    #[test]
    fn project_item_fields_become_text() {
        let body = r#"[
          {"node_id":"PVTI_1","content_type":"Issue","content":{"node_id":"I_1"},
           "updated_at":"2026-12-10T03:34:21Z","fields":[
             {"id":457776130,"name":"Status","data_type":"single_select",
              "value":{"color":"YELLOW","id":"47fc9ee4","name":{"html":"In Progress","raw":"In Progress"}}},
             {"id":457776151,"name":"Ciclo","data_type":"iteration",
              "value":{"duration":7,"start_date":"2026-12-07","title":{"html":"Ciclo 1","raw":"Ciclo 1"}}},
             {"id":3,"name":"Notes","data_type":"text","value":{"html":"hello","raw":"hello"}},
             {"id":4,"name":"Estimate","data_type":"number","value":3.5},
             {"id":5,"name":"Due","data_type":"date","value":"2026-12-31T00:00:00+00:00"},
             {"id":457776142,"name":"Prioridade","data_type":"single_select","value":null}]},
          {"node_id":"PVTI_2","content_type":"DraftIssue","content":{"node_id":"DI_2"},
           "updated_at":"2026-12-09T00:00:00Z","fields":[]}
        ]"#;
        let (items, issues) = parse_project_items(body, "PVT_1").unwrap();
        assert_eq!(issues, [], "content with only a node_id carries no issue");
        let fields: Vec<(&str, &str)> = items[0]
            .fields
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            fields,
            [
                ("Ciclo", "Ciclo 1"),
                ("Due", "2026-12-31"),
                ("Estimate", "3.5"),
                ("Notes", "hello"),
                ("Status", "In Progress"),
            ]
        );
        assert_eq!(items[0].content_id.as_deref(), Some("I_1"));
        assert_eq!(items[0].project_id, "PVT_1");
        assert_eq!(items[1].content_id, None, "a draft has no issue");
    }

    /// An item's `content` as GitHub sends it for an issue (REST `projectsV2/{n}/items`),
    /// trimmed: the issue may be in a repository the user did not choose.
    #[test]
    fn an_issue_items_content_becomes_an_issue() {
        let body = r#"[
          {"node_id":"PVTI_1","content_type":"Issue","updated_at":"2026-12-10T03:34:21Z",
           "content":{"node_id":"I_9","number":12,"title":"Elsewhere","body":null,"state":"closed",
             "labels":[{"name":"bug","color":"d73a4a"}],
             "assignees":[{"login":"kuxyy","avatar_url":"https://a/u/1"}],
             "updated_at":"2026-12-10T03:00:00Z",
             "repository_url":"https://api.github.com/repos/acme/other",
             "html_url":"https://github.com/acme/other/issues/12"},
           "fields":[]},
          {"node_id":"PVTI_2","content_type":"Issue","updated_at":"2026-12-10T03:34:21Z",
           "content":{"node_id":"I_10","number":3,"title":"Only a site link","state":"open",
             "updated_at":"2026-12-10T03:00:00Z",
             "html_url":"https://github.com/acme/web/issues/3"},
           "fields":[]},
          {"node_id":"PVTI_3","content_type":"Issue","updated_at":"2026-12-10T03:34:21Z",
           "content":{"node_id":"I_11","title":"No number"},"fields":[]},
          {"node_id":"PVTI_4","content_type":"PullRequest","updated_at":"2026-12-10T03:34:21Z",
           "content":{"node_id":"PR_1","number":4,"title":"A PR","state":"open",
             "updated_at":"2026-12-10T03:00:00Z",
             "repository_url":"https://api.github.com/repos/acme/other"},"fields":[]}
        ]"#;
        let (items, issues) = parse_project_items(body, "PVT_1").unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[2].content_id.as_deref(), Some("I_11"));
        assert_eq!(
            issues[0],
            RemoteIssue {
                node_id: "I_9".into(),
                repo: RepoRef::new("acme", "other"),
                number: 12,
                title: "Elsewhere".into(),
                body: String::new(),
                state: IssueState::Closed,
                labels: vec![Label {
                    name: "bug".into(),
                    color: "d73a4a".into()
                }],
                assignees: vec![Assignee {
                    login: "kuxyy".into(),
                    avatar_url: "https://a/u/1".into()
                }],
                updated_at: "2026-12-10T03:00:00Z".into(),
                planning: IssuePlanning::default(),
            }
        );
        assert_eq!(issues[1].repo, RepoRef::new("acme", "web"), "from html_url");
        assert_eq!(
            issues.len(),
            2,
            "partial content and pull requests carry no issue"
        );
    }

    /// Trimmed from GitHub's answer on 2026-12-10, with an organization added.
    #[test]
    fn what_the_user_can_sync_comes_with_owners_and_the_next_cursor() {
        let body = r#"{"data":{"viewer":{"login":"kuxyy",
          "repositories":{"pageInfo":{"hasNextPage":true,"endCursor":"R1"},"nodes":[
            {"nameWithOwner":"kuxyy/pard","isPrivate":true,"isArchived":false},
            {"nameWithOwner":"acme/old","isPrivate":false,"isArchived":true}]},
          "projectsV2":{"nodes":[{"id":"PVT_1","title":"teste marco 0","closed":false,
            "repositories":{"nodes":[{"nameWithOwner":"kuxyy/pard"},null]}}]},
          "organizations":{"nodes":[{"login":"acme","projectsV2":{"nodes":[
            {"id":"PVT_9","title":"Roadmap","closed":true,"repositories":{"nodes":[]}}]}}]}},
          "rateLimit":{"cost":1}}}"#;
        let page = parse_available(body).unwrap();
        assert_eq!(page.usage, Usage::graphql(1));
        assert_eq!(page.value.end_cursor.as_deref(), Some("R1"));
        assert_eq!(
            page.value.repos[1],
            AvailableRepo {
                repo: RepoRef::new("acme", "old"),
                private: false,
                archived: true,
            }
        );
        assert_eq!(
            page.value
                .projects
                .iter()
                .map(|p| (p.owner.as_str(), p.title.as_str()))
                .collect::<Vec<_>>(),
            [("kuxyy", "teste marco 0"), ("acme", "Roadmap")]
        );
        assert_eq!(
            page.value.projects[0].repositories,
            [RepoRef::new("kuxyy", "pard")]
        );
        assert!(page.value.projects[1].repositories.is_empty());
        assert!(AVAILABLE_QUERY.contains("repositories(first: 20) { nodes { nameWithOwner } }"));

        // Later pages carry no Projects.
        let later = r#"{"data":{"viewer":{"login":"kuxyy",
          "repositories":{"pageInfo":{"hasNextPage":false,"endCursor":"R2"},"nodes":[]}},
          "rateLimit":{"cost":1}}}"#;
        let later = parse_available(later).unwrap().value;
        assert_eq!((later.projects.len(), later.end_cursor), (0, None));
    }

    #[test]
    fn graphql_errors_come_back_as_errors() {
        let body =
            r#"{"data":null,"errors":[{"type":"FORBIDDEN","message":"Resource not accessible"}]}"#;
        assert_eq!(
            parse_viewer(body).unwrap_err(),
            GithubError::Unexpected("Resource not accessible".into())
        );
    }

    #[test]
    fn an_exhausted_graphql_limit_is_a_rate_limit_not_a_refusal() {
        let body = r#"{"data":null,"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#;
        assert!(matches!(
            parse_viewer(body).unwrap_err(),
            GithubError::RateLimited { .. }
        ));
    }

    /// GitHub answers `200` with a `RATE_LIMITED` error when the hourly points run out; the
    /// reset is only in the headers.
    #[test]
    fn an_exhausted_graphql_limit_waits_for_the_reset_its_headers_give() {
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-resource", HeaderValue::from_static("graphql"));
        headers.insert("x-ratelimit-remaining", HeaderValue::from_static("0"));
        headers.insert("x-ratelimit-reset", HeaderValue::from_static("1796778000"));
        let answer = Answer {
            status: StatusCode::OK,
            headers,
            body: r#"{"data":null,"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#.into(),
        };
        assert_eq!(
            read_graphql(&answer, "the viewer", parse_viewer).unwrap_err(),
            GithubError::RateLimited {
                retry_after_secs: None,
                reset_at: Some(Timestamp(1_796_778_000_000)),
            }
        );
    }

    #[test]
    fn githubs_own_trouble_is_worth_trying_again() {
        let none = HeaderMap::new();
        assert!(matches!(
            error_for(StatusCode::BAD_GATEWAY, &none, "PVTI_1"),
            GithubError::Network(_)
        ));
        assert!(matches!(
            error_for(StatusCode::UNPROCESSABLE_ENTITY, &none, "PVTI_1"),
            GithubError::Unexpected(_)
        ));
    }

    #[test]
    fn a_whole_number_reads_the_same_from_rest_and_graphql() {
        let number = |json: &str| number_text(&serde_json::from_str(json).unwrap());
        assert_eq!(number("3"), "3");
        assert_eq!(number("3.0"), "3");
        assert_eq!(number("2.5"), "2.5");
        assert_eq!(number("-1"), "-1");
    }

    fn change(option: Option<&str>) -> ItemFieldChange {
        ItemFieldChange {
            project_id: "PVT_test_1".into(),
            item_id: "PVTI_1".into(),
            field_id: "PVTSSF_priority".into(),
            option_id: option.map(str::to_string),
        }
    }

    #[test]
    fn a_field_mutation_sets_an_option_or_clears_the_field() {
        let (query, variables) = item_field_mutation(&change(Some("79628723")));
        assert!(query.contains("updateProjectV2ItemFieldValue"));
        assert!(query.contains("singleSelectOptionId: $option"));
        assert!(query.contains("fragment item on ProjectV2Item"));
        assert_eq!(variables["option"], "79628723");
        assert_eq!(variables["item"], "PVTI_1");

        let (query, variables) = item_field_mutation(&change(None));
        assert!(query.contains("clearProjectV2ItemFieldValue"));
        assert!(!query.contains("$option"));
        assert_eq!(variables.get("option"), None);
    }

    /// The answer's shape, trimmed from `scripts/proof/set_item_field.rs` on the test Project.
    #[test]
    fn a_field_mutation_answers_the_item_with_the_projects_own_fields() {
        let body = r#"{"data":{"answer":{"projectV2Item":{
          "id":"PVTI_1","updatedAt":"2026-12-10T15:00:01Z",
          "content":{"__typename":"Issue","id":"I_kwDOQ"},
          "fieldValues":{"nodes":[
            {"text":"Issue 1","field":{"name":"Title","dataType":"TITLE"}},
            {},
            {"name":"In Progress","field":{"name":"Status","dataType":"SINGLE_SELECT"}},
            {"name":"Alta","field":{"name":"Prioridade","dataType":"SINGLE_SELECT"}},
            {"title":"Ciclo 1","field":{"name":"Ciclo","dataType":"ITERATION"}},
            {"text":"a note","field":{"name":"Notes","dataType":"TEXT"}},
            {"number":3.0,"field":{"name":"Estimate","dataType":"NUMBER"}},
            {"date":"2026-12-31","field":{"name":"Due","dataType":"DATE"}}
          ]}}}}}"#;
        let item = parse_item_mutation(body, &change(Some("x"))).unwrap();
        assert_eq!(item.usage, Usage::graphql(MUTATION_POINTS));
        let item = item.value;
        assert_eq!(item.node_id, "PVTI_1");
        assert_eq!(item.project_id, "PVT_test_1");
        assert_eq!(item.content_id.as_deref(), Some("I_kwDOQ"));
        assert_eq!(item.updated_at, "2026-12-10T15:00:01Z");
        let fields: Vec<(&str, &str)> = item
            .fields
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            fields,
            [
                ("Ciclo", "Ciclo 1"),
                ("Due", "2026-12-31"),
                ("Estimate", "3"),
                ("Notes", "a note"),
                ("Prioridade", "Alta"),
                ("Status", "In Progress"),
            ],
            "the title and other issue fields are left out, as in the REST read"
        );
    }

    #[test]
    fn a_refused_field_mutation_says_why() {
        let body = r#"{"data":{"answer":null},"errors":[{"type":"FORBIDDEN",
          "message":"Resource not accessible by integration"}]}"#;
        assert_eq!(
            parse_item_mutation(body, &change(None)).unwrap_err(),
            GithubError::Unexpected("Resource not accessible by integration".into())
        );
    }

    fn issue_answer(name: &str) -> String {
        format!(
            r#"{{"data":{{"answer":{{"issue":{{
                "id":"I_7","number":7,"title":"Crash","body":null,"state":"CLOSED",
                "updatedAt":"2026-12-11T10:00:00Z",
                "repository":{{"nameWithOwner":"kuxyy/pard"}},
                "labels":{{"nodes":[{{"name":"bug","color":"d73a4a"}},null]}},
                "assignees":{{"nodes":[{{"login":"octo","avatarUrl":"https://a/1"}}]}}
            }}}}}},"extensions":{{"name":"{name}"}}}}"#
        )
    }

    #[test]
    fn an_issue_mutation_answers_every_cached_field() {
        let answered = parse_issue_mutation(&issue_answer("closeIssue"), "I_7").unwrap();
        assert_eq!(answered.usage, Usage::graphql(MUTATION_POINTS));
        assert_eq!(
            answered.value,
            RemoteIssue {
                node_id: "I_7".into(),
                repo: RepoRef::new("kuxyy", "pard"),
                number: 7,
                title: "Crash".into(),
                body: String::new(),
                state: IssueState::Closed,
                labels: vec![Label {
                    name: "bug".into(),
                    color: "d73a4a".into()
                }],
                assignees: vec![Assignee {
                    login: "octo".into(),
                    avatar_url: "https://a/1".into()
                }],
                updated_at: "2026-12-11T10:00:00Z".into(),
                planning: IssuePlanning::default(),
            }
        );
        // Every issue mutation asks for the same fields.
        for (query, _) in [
            edit_issue_mutation(&IssueEdit {
                issue_id: "I_7".into(),
                title: Some("T".into()),
                body: None,
            }),
            issue_state_mutation("I_7", IssueState::Open),
            create_issue_mutation(
                "R_1",
                &NewIssue {
                    repo: RepoRef::new("kuxyy", "pard"),
                    title: "T".into(),
                    body: String::new(),
                    picks: NewIssuePicks::default(),
                },
                &[],
            ),
        ] {
            assert!(query.ends_with(ISSUE_FRAGMENT), "{query}");
        }
    }

    #[test]
    fn an_edit_sends_only_the_texts_it_changes() {
        let (_, title_only) = edit_issue_mutation(&IssueEdit {
            issue_id: "I_7".into(),
            title: Some("New".into()),
            body: None,
        });
        assert_eq!(
            title_only,
            serde_json::json!({ "input": { "id": "I_7", "title": "New" } })
        );
        let (closing, vars) = issue_state_mutation("I_7", IssueState::Closed);
        assert!(closing.contains("closeIssue"));
        assert_eq!(vars, serde_json::json!({ "id": "I_7" }));
        assert!(
            issue_state_mutation("I_7", IssueState::Open)
                .0
                .contains("reopenIssue")
        );
    }

    #[test]
    fn a_create_names_no_project() {
        let (query, vars) = create_issue_mutation(
            "R_1",
            &NewIssue {
                repo: RepoRef::new("kuxyy", "pard"),
                title: "T".into(),
                body: "B".into(),
                picks: NewIssuePicks::default(),
            },
            &[],
        );
        // api-proof.md › Issue writes: with projectV2Ids the item is added later, unseen.
        assert!(!query.contains("projectV2Ids"));
        assert_eq!(
            vars,
            serde_json::json!({ "input": { "repositoryId": "R_1", "title": "T", "body": "B" } })
        );
    }

    #[test]
    fn an_added_item_is_read_like_a_field_change() {
        let body = r#"{"data":{"answer":{"item":{
            "id":"PVTI_9","updatedAt":"2026-12-11T10:00:00Z",
            "content":{"__typename":"Issue","id":"I_7"},
            "fieldValues":{"nodes":[]}
        }}}}"#;
        let add = ProjectAdd {
            project_id: "PVT_1".into(),
            content_id: "I_7".into(),
        };
        let item = parse_add_item(body, &add).unwrap().value;
        assert_eq!(item.node_id, "PVTI_9");
        assert_eq!(item.project_id, "PVT_1");
        assert_eq!(item.content_id.as_deref(), Some("I_7"));
    }

    #[test]
    fn a_created_issue_is_found_only_by_its_exact_text_after_the_send() {
        let query = CreatedIssueQuery {
            repo: RepoRef::new("kuxyy", "pard"),
            created_since: "2026-12-11T10:00:00Z".into(),
            title: "Crash".into(),
            body: String::new(),
        };
        assert_eq!(
            created_issues_path(&query, "octo"),
            "repos/kuxyy/pard/issues?creator=octo&state=all&sort=created&direction=desc\
             &per_page=30&since=2026-12-11T10:00:00Z"
        );
        let listed = |title: &str, body: &str, created: &str, pr: bool| {
            serde_json::json!({
                "node_id": "I_7", "number": 7, "title": title, "body": body,
                "state": "open", "created_at": created, "updated_at": created,
                "labels": [], "assignees": [],
                "pull_request": if pr { serde_json::json!({}) } else { serde_json::Value::Null },
            })
        };
        let page = |item| serde_json::Value::Array(vec![item]).to_string();
        let found = |item| {
            find_created(&page(item), &query)
                .unwrap()
                .map(|i| i.node_id)
        };

        assert_eq!(
            found(listed("Crash", "", "2026-12-11T10:00:04Z", false)).as_deref(),
            Some("I_7")
        );
        let older = listed("Crash", "", "2026-12-11T09:59:59Z", false);
        assert_eq!(found(older), None, "made before the send");
        assert_eq!(
            found(listed("Crash!", "", "2026-12-11T10:00:04Z", false)),
            None
        );
        assert_eq!(
            found(listed("Crash", "x", "2026-12-11T10:00:04Z", false)),
            None
        );
        assert_eq!(
            found(listed("Crash", "", "2026-12-11T10:00:04Z", true)),
            None
        );
    }

    #[test]
    fn project_probe_title_is_extracted_from_rest_body() {
        assert_eq!(
            parse_project_probe_title(r#"{"title":"Roadmap 2027","updated_at":"2026-12-13Z"}"#)
                .as_deref(),
            Some("Roadmap 2027")
        );
        assert_eq!(parse_project_probe_title(r#"{"title":""}"#), None);
        assert_eq!(parse_project_probe_title(r#"{}"#), None);
        assert_eq!(parse_project_probe_title("not json"), None);
    }
}
