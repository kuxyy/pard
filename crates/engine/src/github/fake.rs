//! An in-memory GitHub for tests and the simulated day. No network, no real rate limit:
//! it charges each call what GitHub would and keeps the total.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use super::{
    AvailablePage, AvailableRepo, BatchIssueMutation, BatchIssueResults, BoxFuture,
    COMMENTS_PER_PAGE, CommentEdit, CommentsPage, CommentsQuery, Conditional, CreatedIssueQuery,
    Github, GithubError, ISSUES_PER_PAGE, IssueAssigneeChange, IssueCommentsQuery, IssueEdit,
    IssueLabelChange, IssuesPage, IssuesQuery, LinksBatch, LinksBatchItem, LinksPage,
    MUTATION_POINTS, Metered, NewComment, NewIssue, PostedComment, RateReading, RateResource,
    Usage, Viewer,
};
use super::{
    CopyAnswer, CopyQuery, CopyableProjects, FileQuery, FileRead, FileWrite, FileWritten,
    RepoAccess,
};
use super::{
    DeleteRefRequest, MergePrRequest, NewPrReview, PrDetailAll, PrDetailAllQuery,
    PrDetailCollectionPage, PrDetailQuery, PrDetailsBatch, PrEdit, PrHeadChecks, PullRequestsPage,
    PullRequestsQuery, SubmittedPrReview,
};
use crate::clock::Clock;
use crate::model::{
    Assignee, Comment, IssueState, Label, RemoteIssue, RemoteIssueLinks, RepoIssueOptions, RepoRef,
};

pub mod actions;
mod copy;
pub mod files;
mod notifications;
pub mod planning;
mod prs;
mod releases;

#[derive(Default)]
pub struct FakeGithub {
    state: Mutex<State>,
}

impl std::fmt::Debug for FakeGithub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeGithub").finish_non_exhaustive()
    }
}

/// A held call: it tells the test it arrived, then waits for the test to release it.
type Gate = (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

#[derive(Default)]
struct State {
    /// Stamps the `updated_at` of what a write changes, as GitHub's clock would.
    clock: Option<Arc<dyn Clock>>,
    /// The next writes fail with these errors, in order; then writes work again.
    write_failures: VecDeque<GithubError>,
    /// Per-alias failures for the next `batch_issue_writes` call, keyed by alias index.
    batch_alias_failures: VecDeque<BTreeMap<usize, GithubError>>,
    /// What `take_unreported_usage` hands out next.
    unreported: Usage,
    /// Lowercase logins GitHub leaves out of an add without an error.
    unassignable: std::collections::BTreeSet<String>,
    /// The `node_id` of every issue a read returned, in order: what was read of each object (ADR-0005 point 3: a confirmed write is never read again).
    read_ids: Vec<String>,
    viewer: Option<Viewer>,
    /// Calls held until a test lets them go, per method: a request that takes its time.
    gates: BTreeMap<&'static str, VecDeque<Gate>>,
    /// Every call of these methods fails with the error, until a test clears it.
    failing_calls: BTreeMap<&'static str, GithubError>,
    calls: Vec<(&'static str, Usage)>,
    repos: BTreeMap<RepoRef, Repo>,
    /// Pages of `list_available` hold this many repositories (GitHub: 100).
    available_page: Option<usize>,
    /// Pages of `list_repo_options` hold this many labels/assignees each (GitHub: 100).
    repo_options_page: Option<usize>,
    /// What `rate_limits` answers, as set by the test.
    rates: BTreeMap<RateResource, RateReading>,
    /// Readings that take effect once this many writes went through, as a write's headers
    /// would bring them.
    rates_after_writes: Vec<(usize, RateReading)>,
    /// Writes that went through.
    writes_done: usize,
    /// Repositories whose issues and links reads fail with this error until cleared.
    failing: BTreeMap<RepoRef, GithubError>,
    /// The next this many writes are carried out, but their answer is lost: the client gets
    /// `NoAnswer`, as after a timeout (api-proof.md › Issue writes).
    lost_answers: usize,
    /// Counts the comments writes created, for their ids.
    last_comment_id: u64,
    /// When each issue created through `create_issue` was created, by `node_id`, and by whom.
    created: BTreeMap<String, (crate::clock::Timestamp, String)>,
    /// A new issue shows in `find_created_issue` only this long after its create, as GitHub's
    /// list lags (api-proof.md › Issue writes).
    lookup_lag_ms: i64,
    clock_behind_ms: i64,
    /// What each repository offers to plan with, when a test set it (`fake::planning`).
    planning_defs: BTreeMap<RepoRef, crate::planning::RepoPlanning>,
    /// Repositories whose definitions GitHub does not show (an owner the token cannot read).
    planning_hidden: std::collections::BTreeSet<RepoRef>,
    /// Every planning write that went through, single or in a batch, in order.
    planning_writes: Vec<crate::github::IssuePlanningChange>,
    /// How many mutations each `batch_issue_writes` call carried.
    issue_batch_sizes: Vec<usize>,
    /// Projects the planning copy reads (`fake::copy`).
    copy: copy::FakeCopy,
    /// Notification threads (`fake::notifications`).
    notifications: notifications::FakeNotifications,
    /// Repositories with files (`fake::files`).
    files: files::FakeFiles,
    /// Release, tag, milestone, comparison and notes state (`fake::releases`).
    releases: BTreeMap<RepoRef, releases::RepoReleases>,
    /// Actions state (`fake::actions`).
    actions: actions::ActionsState,
    /// Pull requests, reviews, checks, and Actions job steps (`fake::prs`).
    prs: prs::PrStateStore,
    /// How the next `read_pr_head_checks` calls answer, in order: `None` as usual, `Some` fails
    /// with that error. Then they answer as usual.
    head_checks_script: VecDeque<Option<GithubError>>,
    /// Monotonic revisions for O(1) 304 ETag caching across unchanged polls.
    write_rev: u64,
}

type PageEtagCache = std::collections::HashMap<(Option<String>, u32), ((u64, u64), String)>;

#[derive(Debug, Default)]
struct Repo {
    issues: BTreeMap<u64, RemoteIssue>,
    /// Issue `node_id` → its sub-issues and the issues blocking it.
    links: BTreeMap<String, RemoteIssueLinks>,
    /// Pull requests by number: GitHub lists them with the issues, and the adapter leaves them
    /// out.
    pull_requests: BTreeMap<u64, RemoteIssue>,
    /// Issue comments by `node_id`.
    comments: BTreeMap<String, Comment>,
    /// Comments on pull requests by `node_id`: GitHub lists them with the issue comments, and the
    /// adapter leaves them out.
    pull_request_comments: BTreeMap<String, Comment>,
    /// Optional catalog of labels in the repository (for `list_repo_options` and write lookup).
    labels: Vec<Label>,
    /// Optional catalog of assignable users in the repository.
    assignees: Vec<Assignee>,
    issues_rev: u64,
    comments_rev: u64,
    issues_etags: PageEtagCache,
    comments_etags: PageEtagCache,
}

impl FakeGithub {
    /// A GitHub where the token belongs to `login`.
    pub fn signed_in(login: &str) -> FakeGithub {
        let fake = FakeGithub::default();
        fake.lock().viewer = Some(Viewer {
            login: login.to_string(),
        });
        fake
    }

    fn require_signed_in(&self) -> Result<Viewer, GithubError> {
        self.lock().viewer.clone().ok_or(GithubError::Unauthorized)
    }

    /// A repository with no issues yet.
    pub fn put_repo(&self, repo: RepoRef) {
        self.lock().repos.entry(repo).or_default();
    }

    /// Sets the catalog of labels in `repo`, for `list_repo_options` and label validation.
    pub fn put_repo_labels(&self, repo: RepoRef, labels: Vec<Label>) {
        self.lock().repos.entry(repo).or_default().labels = labels;
    }

    /// Sets the catalog of assignable users in `repo`, for `list_repo_options` and validation.
    pub fn put_repo_assignees(&self, repo: RepoRef, assignees: Vec<Assignee>) {
        self.lock().repos.entry(repo).or_default().assignees = assignees;
    }

    /// Inserts or replaces a pull request in `FakeGithub`.
    pub fn put_pr(&self, pr: crate::prs::RemotePullRequest) {
        let mut s = self.lock();
        s.repos.entry(pr.repo.clone()).or_default();
        s.prs.prs.insert(pr.node_id.clone(), pr);
    }

    /// Sets check contexts for `(repo, head_oid)`.
    pub fn put_pr_checks(
        &self,
        repo: RepoRef,
        head_oid: &str,
        checks: Vec<crate::prs::CheckContext>,
    ) {
        self.lock()
            .prs
            .checks
            .insert((repo.full_name(), head_oid.to_string()), checks);
    }

    /// Sets reviews for a PR.
    pub fn put_pr_reviews(&self, pr_id: &str, reviews: Vec<crate::prs::PrReview>) {
        self.lock().prs.reviews.insert(pr_id.to_string(), reviews);
    }

    /// Sets conversation comments for a PR.
    pub fn put_pr_comments(&self, pr_id: &str, comments: Vec<crate::prs::PrComment>) {
        self.lock().prs.comments.insert(pr_id.to_string(), comments);
    }

    /// Sets timeline events for a PR.
    pub fn put_pr_timeline(&self, pr_id: &str, events: Vec<crate::prs::PrTimelineEvent>) {
        self.lock().prs.timeline.insert(pr_id.to_string(), events);
    }

    /// Sets changed files for a PR.
    pub fn put_pr_files(&self, pr_id: &str, files: Vec<crate::prs::PrFile>) {
        self.lock().prs.files.insert(pr_id.to_string(), files);
    }

    /// Sets failed steps returned by `read_actions_job_steps` for `job_id`.
    pub fn put_actions_job_steps(&self, job_id: u64, steps: Vec<crate::prs::FailedStep>) {
        self.lock().prs.job_steps.insert(job_id, steps);
    }

    /// Makes `list_pull_requests` return `GatewayTimeout` whenever `per_page > max_per_page`.
    pub fn fail_pr_page_over(&self, repo: RepoRef, max_per_page: u32) {
        self.lock().prs.max_page_size.insert(repo, max_per_page);
    }

    /// Sets the page size for PR detail collections in tests.
    pub fn set_pr_detail_page_size(&self, size: usize) {
        self.lock().prs.detail_page_size = Some(size);
    }

    /// Scripts a merge refusal for `pr_id`.
    pub fn set_pr_merge_refusal(&self, pr_id: &str, reason: &str) {
        self.lock()
            .prs
            .merge_refusals
            .insert(pr_id.to_string(), reason.to_string());
    }

    /// Scripts a branch deletion refusal for `ref_id`.
    pub fn set_pr_branch_delete_refusal(&self, ref_id: &str, reason: &str) {
        self.lock()
            .prs
            .branch_delete_refusals
            .insert(ref_id.to_string(), reason.to_string());
    }

    /// Scripts a refusal of review requests for `login` (any pull request), as GitHub's `422`.
    pub fn set_pr_reviewer_refusal(&self, login: &str, reason: &str) {
        self.lock()
            .prs
            .reviewer_refusals
            .insert(login.to_ascii_lowercase(), reason.to_string());
    }

    /// Clears a scripted branch deletion refusal for `ref_id`.
    pub fn clear_pr_branch_delete_refusal(&self, ref_id: &str) {
        self.lock().prs.branch_delete_refusals.remove(ref_id);
    }

    /// Makes the next `read_pr_detail_collection(Checks)` call for `pr_id` return checks for
    /// `head_oid` instead of the PR's current head, simulating a late old-head response.
    pub fn return_stale_pr_checks_head_once(&self, pr_id: &str, head_oid: &str) {
        self.lock()
            .prs
            .stale_checks_head_once
            .insert(pr_id.to_string(), head_oid.to_string());
    }

    /// Recorded `rerequest_check_suite` calls `(repo, check_suite_id)`.
    pub fn rerequest_suite_calls(&self) -> Vec<(RepoRef, u64)> {
        self.lock().prs.rerequest_suite_calls.clone()
    }

    /// Current PR comments stored in `FakeGithub` for `pr_id`.
    pub fn pr_comments(&self, pr_id: &str) -> Vec<crate::prs::PrComment> {
        self.lock()
            .prs
            .comments
            .get(pr_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Current PR stored in `FakeGithub` by `pr_id`.
    pub fn pr(&self, pr_id: &str) -> Option<crate::prs::RemotePullRequest> {
        self.lock().prs.prs.get(pr_id).cloned()
    }

    /// Makes `list_available` page every `size` repositories, to test paging.
    #[cfg(test)]
    pub(crate) fn set_available_page(&self, size: usize) {
        self.lock().available_page = Some(size);
    }

    /// Makes `list_repo_options` page every `size` labels/assignees, to test independent paging
    /// and budget accounting.
    #[cfg(test)]
    pub(crate) fn set_repo_options_page(&self, size: usize) {
        self.lock().repo_options_page = Some(size);
    }

    /// Sets what the `x-ratelimit-*` headers say about one limit from now on.
    pub fn set_rate_limit(&self, reading: RateReading) {
        self.lock().rates.insert(reading.resource, reading);
    }

    /// Sets what the headers say about one limit once `writes` writes in all went through.
    #[cfg(test)]
    pub(crate) fn set_rate_limit_after_writes(&self, writes: usize, reading: RateReading) {
        self.lock().rates_after_writes.push((writes, reading));
    }

    /// Makes every issues, comments and links read of `repo` fail with `error` (a rate limit, say), or
    /// work again with `None`. A failed call is charged nothing.
    pub fn fail_reads_of(&self, repo: &RepoRef, error: Option<GithubError>) {
        let mut state = self.lock();
        match error {
            Some(error) => state.failing.insert(repo.clone(), error),
            None => state.failing.remove(repo),
        };
    }

    /// Holds the next call of `name` (a `Github` method, as its recorded call name): it signals
    /// the first receiver when it arrives and waits for the sender before it answers. For tests
    /// that need a request in flight, deterministically.
    pub fn gate_next_call(
        &self,
        name: &'static str,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        self.lock()
            .gates
            .entry(name)
            .or_default()
            .push_back((entered_tx, release_rx));
        (entered_rx, release_tx)
    }

    /// Makes every call of `name` fail with `error` (`None` clears it), whatever the repository.
    pub fn fail_calls_of(&self, name: &'static str, error: Option<GithubError>) {
        let mut state = self.lock();
        match error {
            Some(error) => state.failing_calls.insert(name, error),
            None => state.failing_calls.remove(name),
        };
    }

    /// The error set for every call of `name`, charged as a free call.
    fn failing_call(&self, name: &'static str) -> Result<(), GithubError> {
        let mut state = self.lock();
        match state.failing_calls.get(name).cloned() {
            Some(error) => {
                state.calls.push((name, Usage::NONE));
                Err(error)
            }
            None => Ok(()),
        }
    }

    /// Waits at the gate set for `name`, if any.
    async fn pass_gate(&self, name: &'static str) {
        let gate = self
            .lock()
            .gates
            .get_mut(name)
            .and_then(VecDeque::pop_front);
        if let Some((entered, release)) = gate {
            let _ = entered.send(());
            let _ = release.await;
        }
    }

    /// The error scripted for `repo`, if any, charged as a free call named `name`.
    fn scripted_failure(&self, name: &'static str, repo: &RepoRef) -> Result<(), GithubError> {
        let mut state = self.lock();
        match state.failing.get(repo).cloned() {
            Some(error) => {
                state.calls.push((name, Usage::NONE));
                Err(error)
            }
            None => Ok(()),
        }
    }

    /// Creates or replaces an issue, as if someone edited it on GitHub.
    pub fn put_issue(&self, issue: RemoteIssue) {
        let mut state = self.lock();
        let repo = state.repos.entry(issue.repo.clone()).or_default();
        repo.issues_rev += 1;
        repo.issues.insert(issue.number, issue);
    }

    /// Creates or replaces a pull request. GitHub lists it among the repository's issues, where
    /// it takes room on a page; the adapter leaves it out.
    #[cfg(test)]
    pub(crate) fn put_pull_request(&self, pull_request: RemoteIssue) {
        let mut state = self.lock();
        let repo = state.repos.entry(pull_request.repo.clone()).or_default();
        repo.issues_rev += 1;
        repo.pull_requests.insert(pull_request.number, pull_request);
    }

    /// Creates or replaces a comment, as if someone wrote or edited it on GitHub. Like GitHub,
    /// the comment's issue keeps its `updated_at`: a test that models a new comment moves the
    /// issue itself.
    pub fn put_comment(&self, comment: Comment) {
        let mut state = self.lock();
        let repo = state.repos.entry(comment.repo.clone()).or_default();
        repo.comments_rev += 1;
        repo.comments.insert(comment.node_id.clone(), comment);
    }

    /// Creates or replaces a comment on a pull request. GitHub lists it among the repository's
    /// issue comments, where it takes room on a page; the adapter leaves it out.
    #[cfg(test)]
    pub(crate) fn put_pull_request_comment(&self, comment: Comment) {
        let mut state = self.lock();
        let repo = state.repos.entry(comment.repo.clone()).or_default();
        repo.comments_rev += 1;
        repo.pull_request_comments
            .insert(comment.node_id.clone(), comment);
    }

    /// Deletes a comment, as if someone deleted it on GitHub.
    #[cfg(test)]
    pub(crate) fn remove_comment(&self, repo: &RepoRef, node_id: &str) {
        let mut state = self.lock();
        if let Some(repo) = state.repos.get_mut(repo) {
            repo.comments_rev += 1;
            repo.comments.remove(node_id);
        }
    }

    /// Sets an issue's links, as if someone linked a sub-issue or a dependency on GitHub.
    /// Links carry no date: the issue's `updated_at` does not move.
    pub fn put_links(&self, repo: &RepoRef, links: RemoteIssueLinks) {
        let mut state = self.lock();
        let repo = state.repos.entry(repo.clone()).or_default();
        repo.links.insert(links.node_id.clone(), links);
    }

    /// Writes stamp `updated_at` with this clock's time, as GitHub does with its own.
    pub fn set_clock(&self, clock: Arc<dyn Clock>) {
        self.lock().clock = Some(clock);
    }

    /// Makes the next writes fail with `errors`, one each, in order (a network failure, a
    /// refusal). A failed write changes nothing and is charged nothing.
    pub fn fail_next_writes(&self, errors: Vec<GithubError>) {
        self.lock().write_failures.extend(errors);
    }

    /// Makes specific aliases (by 0-based index) fail inside the next `batch_issue_writes` call
    /// while the other aliases in the same batch still run.
    #[cfg(test)]
    pub(crate) fn fail_next_batch_aliases(
        &self,
        failures: impl IntoIterator<Item = (usize, GithubError)>,
    ) {
        self.lock()
            .batch_alias_failures
            .push_back(failures.into_iter().collect());
    }

    /// Makes GitHub leave `login` out of every assignee add, answering no error.
    pub fn ignore_assignee(&self, login: &str) {
        self.lock().unassignable.insert(login.to_lowercase());
    }

    /// Adds to what calls that failed spent, for `take_unreported_usage`.
    pub fn leave_unreported(&self, usage: Usage) {
        let mut state = self.lock();
        state.unreported = state.unreported.plus(usage);
    }

    /// Makes the next `count` writes go through on GitHub while their answer is lost: the client
    /// gets `NoAnswer`, as after a timeout. Charged like a write that answered.
    pub fn lose_next_answers(&self, count: usize) {
        self.lock().lost_answers += count;
    }

    /// A created issue shows in `find_created_issue` only `ms` after its create.
    pub fn set_lookup_lag(&self, ms: i64) {
        self.lock().lookup_lag_ms = ms;
    }

    /// GitHub's clock is `ms` behind pard's: a created issue's `created_at` is that much earlier
    /// than the time pard sent it.
    pub fn set_clock_behind(&self, ms: i64) {
        self.lock().clock_behind_ms = ms;
    }

    /// An issue as GitHub holds it now, by `node_id`.
    pub fn issue_by_id(&self, node_id: &str) -> Option<RemoteIssue> {
        self.lock()
            .repos
            .values()
            .flat_map(|r| r.issues.values())
            .find(|i| i.node_id == node_id)
            .cloned()
    }

    /// Every issue of `repo` with this title, as GitHub holds them now.
    pub fn issues_titled(&self, repo: &RepoRef, title: &str) -> Vec<RemoteIssue> {
        self.lock()
            .repos
            .get(repo)
            .map(|r| {
                r.issues
                    .values()
                    .filter(|i| i.title == title)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The issue comments GitHub holds on `repo#issue`, oldest first.
    pub fn comments_on(&self, repo: &RepoRef, issue: u64) -> Vec<Comment> {
        let state = self.lock();
        let mut comments: Vec<Comment> = state
            .repos
            .get(repo)
            .map(|r| {
                r.comments
                    .values()
                    .filter(|c| c.issue_number == issue)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        comments
            .sort_by(|a, b| (&a.created_at, a.database_id).cmp(&(&b.created_at, b.database_id)));
        comments
    }

    /// An issue as GitHub holds it now.
    pub fn issue(&self, repo: &RepoRef, number: u64) -> Option<RemoteIssue> {
        self.lock().repos.get(repo)?.issues.get(&number).cloned()
    }

    /// How many times a read returned the issue `node_id`.
    pub fn reads_of(&self, node_id: &str) -> usize {
        self.lock()
            .read_ids
            .iter()
            .filter(|id| *id == node_id)
            .count()
    }

    /// Everything spent so far.
    pub fn spent(&self) -> Usage {
        self.lock()
            .calls
            .iter()
            .fold(Usage::NONE, |total, (_, usage)| total.plus(*usage))
    }

    /// The calls made so far, in order, by name.
    pub fn calls(&self) -> Vec<&'static str> {
        self.lock().calls.iter().map(|(name, _)| *name).collect()
    }

    /// The calls recorded from index `since` on, each with what it spent.
    pub fn call_log_since(&self, since: usize) -> Vec<(&'static str, Usage)> {
        self.lock().calls.get(since..).unwrap_or_default().to_vec()
    }

    /// Number of calls recorded so far, without cloning the call log.
    pub fn calls_len(&self) -> usize {
        self.lock().calls.len()
    }

    /// Count calls recorded from index `since` matching `predicate`, without cloning the log.
    pub fn count_calls_since(
        &self,
        since: usize,
        predicate: impl Fn(&'static str) -> bool,
    ) -> usize {
        self.lock()
            .calls
            .get(since..)
            .unwrap_or(&[])
            .iter()
            .filter(|(name, _)| predicate(name))
            .count()
    }

    /// What the calls recorded from index `since` matching `predicate` spent.
    pub fn spent_since(&self, since: usize, predicate: impl Fn(&'static str) -> bool) -> Usage {
        self.lock()
            .calls
            .get(since..)
            .unwrap_or(&[])
            .iter()
            .filter(|(name, _)| predicate(name))
            .fold(Usage::NONE, |total, (_, usage)| total.plus(*usage))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // A panic inside a fake call poisons the lock; the state is still usable for the test.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn charge(&self, name: &'static str, usage: Usage) {
        self.lock().calls.push((name, usage));
    }
}

impl Github for FakeGithub {
    fn take_unreported_usage(&self) -> Usage {
        std::mem::replace(&mut self.lock().unreported, Usage::NONE)
    }

    fn viewer(&self) -> BoxFuture<'_, Result<Metered<Viewer>, GithubError>> {
        Box::pin(async move {
            let viewer = self.lock().viewer.clone();
            match viewer {
                Some(value) => {
                    let usage = Usage::graphql(1);
                    self.charge("viewer", usage);
                    Ok(Metered { value, usage })
                }
                // A refused token is not charged to the user's limit.
                None => {
                    self.charge("viewer", Usage::NONE);
                    Err(GithubError::Unauthorized)
                }
            }
        })
    }

    fn list_issues(
        &self,
        query: IssuesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<IssuesPage>>, GithubError>> {
        Box::pin(async move {
            self.scripted_failure("list_issues", &query.repo)?;
            self.pass_gate("list_issues").await;
            let answer = {
                let mut state = self.lock();
                let write_rev = state.write_rev;
                state.repos.get_mut(&query.repo).map(|repo| {
                    let rev = (repo.issues_rev, write_rev);
                    let cache_key = (query.since.clone(), query.page);
                    if let Some(req_etag) = query.etag.as_deref()
                        && repo
                            .issues_etags
                            .get(&cache_key)
                            .is_some_and(|(r, e)| *r == rev && e == req_etag)
                    {
                        return Conditional::NotModified;
                    }
                    // `true` for a pull request.
                    let mut matching: Vec<(&RemoteIssue, bool)> = repo
                        .issues
                        .values()
                        .map(|i| (i, false))
                        .chain(repo.pull_requests.values().map(|p| (p, true)))
                        .filter(|(i, _)| {
                            query
                                .since
                                .as_deref()
                                .is_none_or(|s| i.updated_at.as_str() >= s)
                        })
                        .collect();
                    matching.sort_by(|(a, _), (b, _)| {
                        (&a.updated_at, a.number).cmp(&(&b.updated_at, b.number))
                    });
                    let page = usize::try_from(query.page.max(1) - 1).unwrap_or(usize::MAX);
                    let start = page.saturating_mul(ISSUES_PER_PAGE);
                    let listed: Vec<(&RemoteIssue, bool)> = matching
                        .iter()
                        .skip(start)
                        .take(ISSUES_PER_PAGE)
                        .copied()
                        .collect();
                    // Like GitHub, the ETag hashes what the page holds, nothing behind it.
                    let current = listed_etag(&listed);
                    let issues = if query.etag.as_deref() == Some(current.as_str()) {
                        None
                    } else {
                        Some((
                            listed
                                .iter()
                                .filter(|(_, pull_request)| !pull_request)
                                .map(|(i, _)| (*i).clone())
                                .collect::<Vec<_>>(),
                            listed
                                .iter()
                                .map(|(i, _)| i.node_id.clone())
                                .collect::<Vec<_>>(),
                            listed.iter().map(|(i, _)| i.updated_at.clone()).max(),
                            matching.len(),
                        ))
                    };
                    repo.issues_etags.insert(cache_key, (rev, current.clone()));
                    let Some((issues, listed_ids, newest, total)) = issues else {
                        return Conditional::NotModified;
                    };
                    let has_next = total > start.saturating_add(ISSUES_PER_PAGE);
                    let last_page = has_next
                        .then(|| u32::try_from(total.div_ceil(ISSUES_PER_PAGE)).ok())
                        .flatten();
                    Conditional::Modified {
                        value: IssuesPage {
                            issues,
                            listed: listed_ids,
                            newest,
                            has_next,
                            last_page,
                        },
                        etag: Some(current),
                    }
                })
            };
            match answer {
                // GitHub answers 404 for a repository the token cannot see; it still counts.
                None => {
                    self.charge("list_issues", Usage::rest(1));
                    Err(GithubError::NotFound(query.repo.full_name()))
                }
                Some(Conditional::NotModified) => {
                    self.charge("list_issues", Usage::NONE);
                    Ok(Metered {
                        value: Conditional::NotModified,
                        usage: Usage::NONE,
                    })
                }
                Some(modified) => {
                    let usage = Usage::rest(1);
                    self.charge("list_issues", usage);
                    if let Conditional::Modified { value, .. } = &modified {
                        let ids = value.issues.iter().map(|i| i.node_id.clone());
                        self.lock().read_ids.extend(ids);
                    }
                    Ok(Metered {
                        value: modified,
                        usage,
                    })
                }
            }
        })
    }

    fn list_issue_comments(
        &self,
        query: CommentsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<CommentsPage>>, GithubError>> {
        Box::pin(async move {
            self.scripted_failure("list_issue_comments", &query.repo)?;
            let answer = {
                let mut state = self.lock();
                let write_rev = state.write_rev;
                state.repos.get_mut(&query.repo).map(|repo| {
                    let rev = (repo.comments_rev, write_rev);
                    let cache_key = (query.since.clone(), query.page);
                    if let Some(req_etag) = query.etag.as_deref()
                        && repo
                            .comments_etags
                            .get(&cache_key)
                            .is_some_and(|(r, e)| *r == rev && e == req_etag)
                    {
                        return Conditional::NotModified;
                    }
                    // `true` for a comment on a pull request.
                    let mut matching: Vec<(&Comment, bool)> = repo
                        .comments
                        .values()
                        .map(|c| (c, false))
                        .chain(repo.pull_request_comments.values().map(|c| (c, true)))
                        .filter(|(c, _)| {
                            query
                                .since
                                .as_deref()
                                .is_none_or(|s| c.updated_at.as_str() >= s)
                        })
                        .collect();
                    matching.sort_by(|(a, _), (b, _)| {
                        (&a.updated_at, a.database_id).cmp(&(&b.updated_at, b.database_id))
                    });
                    let page = usize::try_from(query.page.max(1) - 1).unwrap_or(usize::MAX);
                    let start = page.saturating_mul(COMMENTS_PER_PAGE);
                    let listed: Vec<(&Comment, bool)> = matching
                        .iter()
                        .skip(start)
                        .take(COMMENTS_PER_PAGE)
                        .copied()
                        .collect();
                    // Like GitHub, the ETag hashes what the page holds, nothing behind it.
                    let current = listed_etag(&listed);
                    let payload = if query.etag.as_deref() == Some(current.as_str()) {
                        None
                    } else {
                        Some((
                            listed
                                .iter()
                                .filter(|(_, on_pull_request)| !on_pull_request)
                                .map(|(c, _)| (*c).clone())
                                .collect::<Vec<_>>(),
                            listed
                                .iter()
                                .map(|(c, _)| c.node_id.clone())
                                .collect::<Vec<_>>(),
                            listed.iter().map(|(c, _)| c.updated_at.clone()).max(),
                            matching.len(),
                        ))
                    };
                    repo.comments_etags
                        .insert(cache_key, (rev, current.clone()));
                    let Some((comments, listed_ids, newest, total)) = payload else {
                        return Conditional::NotModified;
                    };
                    let has_next = total > start.saturating_add(COMMENTS_PER_PAGE);
                    let last_page = has_next
                        .then(|| u32::try_from(total.div_ceil(COMMENTS_PER_PAGE)).ok())
                        .flatten();
                    Conditional::Modified {
                        value: CommentsPage {
                            comments,
                            listed: listed_ids,
                            newest,
                            has_next,
                            last_page,
                        },
                        etag: Some(current),
                    }
                })
            };
            match answer {
                None => {
                    self.charge("list_issue_comments", Usage::rest(1));
                    Err(GithubError::NotFound(query.repo.full_name()))
                }
                Some(Conditional::NotModified) => {
                    self.charge("list_issue_comments", Usage::NONE);
                    Ok(Metered {
                        value: Conditional::NotModified,
                        usage: Usage::NONE,
                    })
                }
                Some(modified) => {
                    let usage = Usage::rest(1);
                    self.charge("list_issue_comments", usage);
                    Ok(Metered {
                        value: modified,
                        usage,
                    })
                }
            }
        })
    }

    fn list_issue_links_batch(
        &self,
        queries: Vec<LinksBatchItem>,
    ) -> BoxFuture<'_, Result<Metered<LinksBatch>, GithubError>> {
        Box::pin(async move {
            const NAME: &str = "list_issue_links_batch";
            if queries.is_empty() {
                return Ok(Metered {
                    value: Vec::new(),
                    usage: Usage::NONE,
                });
            }
            // A rate limit or a refused token fails the whole query on GitHub, free; a gone or
            // hidden repository fails only its own alias.
            let whole = {
                let state = self.lock();
                queries
                    .iter()
                    .filter_map(|q| state.failing.get(&q.repo))
                    .find(|error| fails_the_whole_query(error))
                    .cloned()
            };
            if let Some(error) = whole {
                self.charge(NAME, Usage::NONE);
                return Err(error);
            }
            let usage = super::links_batch_usage(&queries);
            self.charge(NAME, usage);
            let value = queries
                .into_iter()
                .map(|q| {
                    let failing = self.lock().failing.get(&q.repo).cloned();
                    let page = match failing {
                        Some(error) => Err(error),
                        None => self
                            .links_page(&q.repo, q.after.as_deref(), q.page_size() as usize)
                            .ok_or_else(|| GithubError::NotFound(q.repo.full_name())),
                    };
                    (q.repo, page)
                })
                .collect();
            Ok(Metered { value, usage })
        })
    }

    fn list_available(
        &self,
        after: Option<String>,
    ) -> BoxFuture<'_, Result<Metered<AvailablePage>, GithubError>> {
        Box::pin(async move {
            let usage = Usage::graphql(1);
            self.charge("list_available", usage);
            let state = self.lock();
            let size = state.available_page.unwrap_or(100);
            let start: usize = after.as_deref().and_then(|a| a.parse().ok()).unwrap_or(0);
            let end = start.saturating_add(size);
            let repos: Vec<AvailableRepo> = state
                .repos
                .keys()
                .skip(start)
                .take(size)
                .map(|repo| AvailableRepo {
                    repo: repo.clone(),
                    private: false,
                    archived: false,
                })
                .collect();
            Ok(Metered {
                value: AvailablePage {
                    repos,
                    end_cursor: (state.repos.len() > end).then(|| end.to_string()),
                },
                usage,
            })
        })
    }

    fn list_copyable_projects(
        &self,
    ) -> BoxFuture<'_, Result<Metered<CopyableProjects>, GithubError>> {
        Box::pin(async move { self.copyable_projects() })
    }

    fn read_project_for_copy(
        &self,
        query: CopyQuery,
    ) -> BoxFuture<'_, Result<Metered<CopyAnswer>, GithubError>> {
        Box::pin(async move { self.copy_page(&query) })
    }

    fn rate_limits(&self) -> Vec<RateReading> {
        self.lock().rates.values().copied().collect()
    }

    fn edit_issue(
        &self,
        edit: IssueEdit,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let now = state.begin_write("edit_issue")?;
            let issue = state
                .issue_mut(&edit.issue_id)
                .ok_or_else(|| GithubError::NotFound(edit.issue_id.clone()))?;
            if let Some(title) = edit.title {
                issue.title = title;
            }
            if let Some(body) = edit.body {
                issue.body = body;
            }
            issue.updated_at = now;
            let issue = issue.clone();
            state.answer(issue)
        })
    }

    fn set_issue_state(
        &self,
        issue_id: String,
        to: IssueState,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let now = state.begin_write("set_issue_state")?;
            let issue = state
                .issue_mut(&issue_id)
                .ok_or_else(|| GithubError::NotFound(issue_id.clone()))?;
            issue.state = to;
            issue.updated_at = now;
            let mut issue = issue.clone();
            // GitHub's answer already shows the status closing or reopening gives.
            state.follow_state(&mut issue);
            if let Some(stored) = state.issue_mut(&issue_id) {
                stored.planning = issue.planning.clone();
            }
            state.answer(issue)
        })
    }

    fn list_repo_options(
        &self,
        repo: RepoRef,
    ) -> BoxFuture<'_, Result<Metered<RepoIssueOptions>, GithubError>> {
        Box::pin(async move {
            self.scripted_failure("list_repo_options", &repo)?;
            let mut state = self.lock();
            let page_size = state.repo_options_page;
            let Some(repo_state) = state.repos.get(&repo) else {
                state.calls.push(("list_repo_options", Usage::graphql(1)));
                return Err(GithubError::NotFound(repo.full_name()));
            };
            let mut labels = repo_state.labels.clone();
            for issue in repo_state.issues.values() {
                for label in &issue.labels {
                    if !labels
                        .iter()
                        .any(|l| l.name.eq_ignore_ascii_case(&label.name))
                    {
                        labels.push(label.clone());
                    }
                }
            }
            labels.sort_by_key(|a| a.name.to_lowercase());

            let mut assignees = repo_state.assignees.clone();
            for issue in repo_state.issues.values() {
                for assignee in &issue.assignees {
                    if !assignees
                        .iter()
                        .any(|a| a.login.eq_ignore_ascii_case(&assignee.login))
                    {
                        assignees.push(assignee.clone());
                    }
                }
            }
            if let Some(viewer) = &state.viewer
                && !assignees
                    .iter()
                    .any(|a| a.login.eq_ignore_ascii_case(&viewer.login))
            {
                assignees.push(Assignee {
                    login: viewer.login.clone(),
                    avatar_url: String::new(),
                });
            }
            assignees.sort_by_key(|a| a.login.to_lowercase());

            let pages = match page_size.filter(|&s| s > 0) {
                Some(size) => {
                    let label_pages = labels.len().div_ceil(size).max(1);
                    let assignee_pages = assignees.len().div_ceil(size).max(1);
                    label_pages.max(assignee_pages)
                }
                None => 1,
            };
            let usage = Usage::graphql(pages as u32);
            state.calls.push(("list_repo_options", usage));

            Ok(Metered {
                value: RepoIssueOptions {
                    repo,
                    labels,
                    assignees,
                },
                usage,
            })
        })
    }

    fn add_issue_labels(
        &self,
        change: IssueLabelChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let now = state.begin_write("add_issue_labels")?;
            let issue = state.apply_add_labels(&change, &now)?;
            state.answer(issue)
        })
    }

    fn remove_issue_labels(
        &self,
        change: IssueLabelChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let now = state.begin_write("remove_issue_labels")?;
            let issue = state.apply_remove_labels(&change, &now)?;
            state.answer(issue)
        })
    }

    fn add_issue_assignees(
        &self,
        change: IssueAssigneeChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let now = state.begin_write("add_issue_assignees")?;
            let issue = state.apply_add_assignees(&change, &now)?;
            state.answer(issue)
        })
    }

    fn remove_issue_assignees(
        &self,
        change: IssueAssigneeChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let now = state.begin_write("remove_issue_assignees")?;
            let issue = state.apply_remove_assignees(&change, &now)?;
            state.answer(issue)
        })
    }

    fn batch_issue_writes(
        &self,
        mutations: Vec<BatchIssueMutation>,
    ) -> BoxFuture<'_, Result<Metered<BatchIssueResults>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let now = state.begin_write("batch_issue_writes")?;
            state.issue_batch_sizes.push(mutations.len());
            let mut alias_failures = state.batch_alias_failures.pop_front().unwrap_or_default();
            let mut results = Vec::with_capacity(mutations.len());
            for (i, mutation) in mutations.iter().enumerate() {
                if let Some(error) = alias_failures.remove(&i) {
                    results.push(Err(error));
                    continue;
                }
                let result = match mutation {
                    BatchIssueMutation::SetPlanning(change) => state.apply_planning(change, &now),
                    BatchIssueMutation::AddLabels(change) => state.apply_add_labels(change, &now),
                    BatchIssueMutation::RemoveLabels(change) => {
                        state.apply_remove_labels(change, &now)
                    }
                    BatchIssueMutation::AddAssignees(change) => {
                        state.apply_add_assignees(change, &now)
                    }
                    BatchIssueMutation::RemoveAssignees(change) => {
                        state.apply_remove_assignees(change, &now)
                    }
                };
                results.push(result);
            }
            state.answer(results)
        })
    }

    fn set_issue_planning(
        &self,
        change: super::IssuePlanningChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move { self.do_set_issue_planning(&change) })
    }

    fn list_planning(
        &self,
        repos: Vec<RepoRef>,
    ) -> BoxFuture<'_, Result<Metered<Vec<crate::planning::RepoPlanning>>, GithubError>> {
        Box::pin(async move { self.do_list_planning(&repos) })
    }

    fn create_issue(
        &self,
        new: NewIssue,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let now = state.begin_write("create_issue")?;
            let at = state
                .clock
                .as_ref()
                .map_or(crate::clock::Timestamp(0), |c| c.now());
            let login = state
                .viewer
                .as_ref()
                .map(|v| v.login.clone())
                .unwrap_or_default();
            let Some(repo) = state.repos.get_mut(&new.repo) else {
                return Err(GithubError::NotFound(new.repo.full_name()));
            };
            let number = repo
                .issues
                .keys()
                .chain(repo.pull_requests.keys())
                .max()
                .copied()
                .unwrap_or(0)
                + 1;
            // Like the scenario's issues; enough while a test creates in one repository.
            let issue = RemoteIssue {
                node_id: format!("I_{number}"),
                repo: new.repo.clone(),
                number,
                title: new.title,
                body: new.body,
                state: IssueState::Open,
                labels: vec![],
                assignees: vec![],
                updated_at: now.clone(),
                planning: Default::default(),
            };
            let mut issue = issue;
            state.apply_picks(&mut issue, &new.picks)?;
            // The repository was found above; the lookup again is for the borrow.
            if let Some(repo) = state.repos.get_mut(&new.repo) {
                repo.issues.insert(number, issue.clone());
            }
            let at = crate::clock::Timestamp(at.0 - state.clock_behind_ms);
            state.created.insert(issue.node_id.clone(), (at, login));
            state.answer(issue)
        })
    }

    fn find_created_issue(
        &self,
        query: CreatedIssueQuery,
    ) -> BoxFuture<'_, Result<Metered<Option<RemoteIssue>>, GithubError>> {
        Box::pin(async move {
            self.scripted_failure("find_created_issue", &query.repo)?;
            let mut state = self.lock();
            let usage = Usage::rest(1);
            state.calls.push(("find_created_issue", usage));
            let now = state.clock.as_ref().map(|c| c.now());
            let login = state
                .viewer
                .as_ref()
                .map(|v| v.login.clone())
                .unwrap_or_default();
            let lag = state.lookup_lag_ms;
            let shown =
                |created: crate::clock::Timestamp| now.is_none_or(|now| created.0 + lag <= now.0);
            let found = state.repos.get(&query.repo).and_then(|repo| {
                repo.issues
                    .values()
                    .filter(|i| i.title == query.title && i.body == query.body)
                    .find(|i| {
                        state.created.get(&i.node_id).is_some_and(|(created, by)| {
                            *by == login
                                && created.to_iso() >= query.created_since
                                && shown(*created)
                        })
                    })
                    .cloned()
            });
            if let Some(issue) = &found {
                state.read_ids.push(issue.node_id.clone());
            }
            Ok(Metered {
                value: found,
                usage,
            })
        })
    }

    fn add_comment(
        &self,
        new: NewComment,
    ) -> BoxFuture<'_, Result<Metered<PostedComment>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let (usage, lost) = state.begin_comment_write("add_comment")?;
            let now = state.now()?;
            let viewer = state.viewer.clone().ok_or(GithubError::Unauthorized)?;
            state.last_comment_id += 1;
            let id = 9_000 + state.last_comment_id;
            let repo = state
                .repos
                .get_mut(&new.repo)
                .ok_or_else(|| GithubError::NotFound(new.repo.full_name()))?;
            let issue = repo
                .issues
                .get_mut(&new.issue_number)
                .filter(|i| i.node_id == new.issue_id)
                .ok_or_else(|| GithubError::NotFound(new.issue_id.clone()))?;
            // A comment moves its issue's `updatedAt` (api-proof.md › Issue writes).
            issue.updated_at.clone_from(&now);
            let comment = Comment {
                node_id: format!("IC_{id}"),
                database_id: id,
                repo: new.repo.clone(),
                issue_number: new.issue_number,
                author_login: viewer.login,
                author_avatar_url: "https://avatars.githubusercontent.com/u/2".into(),
                body: new.body,
                created_at: now.clone(),
                updated_at: now.clone(),
            };
            repo.comments
                .insert(comment.node_id.clone(), comment.clone());
            if lost {
                return Err(GithubError::NoAnswer("timed out".into()));
            }
            Ok(Metered {
                value: PostedComment {
                    comment,
                    issue_id: new.issue_id,
                    issue_updated_at: now,
                },
                usage,
            })
        })
    }

    fn update_comment(
        &self,
        edit: CommentEdit,
    ) -> BoxFuture<'_, Result<Metered<Comment>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let (usage, lost) = state.begin_comment_write("update_comment")?;
            let now = state.now()?;
            // A pull request's conversation comments are issue comments on GitHub: one call
            // edits either kind.
            let comment = state
                .repos
                .values_mut()
                .find_map(|r| {
                    r.comments
                        .get_mut(&edit.comment_id)
                        .or_else(|| r.pull_request_comments.get_mut(&edit.comment_id))
                })
                .ok_or_else(|| GithubError::NotFound(edit.comment_id.clone()))?;
            comment.body = edit.body;
            // Like GitHub's: a comment's issue keeps its `updatedAt` on an edit.
            comment.updated_at.clone_from(&now);
            let comment = comment.clone();
            state
                .prs
                .edit_comment(&comment.node_id, &comment.body, &now);
            if lost {
                return Err(GithubError::NoAnswer("timed out".into()));
            }
            Ok(Metered {
                value: comment,
                usage,
            })
        })
    }

    fn delete_comment(
        &self,
        comment_id: String,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let (usage, lost) = state.begin_comment_write("delete_comment")?;
            let now = state.now()?;
            let repo = state
                .repos
                .values_mut()
                .find(|r| {
                    r.comments.contains_key(&comment_id)
                        || r.pull_request_comments.contains_key(&comment_id)
                })
                .ok_or_else(|| GithubError::NotFound(comment_id.clone()))?;
            let gone = repo
                .comments
                .remove(&comment_id)
                .or_else(|| repo.pull_request_comments.remove(&comment_id))
                .ok_or_else(|| GithubError::NotFound(comment_id.clone()))?;
            // A delete moves the issue's `updatedAt` (api-proof.md › Issue writes).
            if let Some(issue) = repo.issues.get_mut(&gone.issue_number) {
                issue.updated_at = now;
            }
            state.prs.delete_comment(&comment_id);
            if lost {
                return Err(GithubError::NoAnswer("timed out".into()));
            }
            Ok(Metered { value: (), usage })
        })
    }

    fn delete_issue(&self, issue_id: String) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let (usage, lost) = state.begin_comment_write("delete_issue")?;
            let repo = state
                .repos
                .values_mut()
                .find(|r| r.issues.values().any(|i| i.node_id == issue_id))
                .ok_or_else(|| GithubError::NotFound(issue_id.clone()))?;
            let number = repo
                .issues
                .iter()
                .find(|(_, i)| i.node_id == issue_id)
                .map(|(n, _)| *n)
                .ok_or_else(|| GithubError::NotFound(issue_id.clone()))?;
            repo.issues.remove(&number);
            repo.links.remove(&issue_id);
            repo.comments.retain(|_, c| c.issue_number != number);
            if lost {
                return Err(GithubError::NoAnswer("timed out".into()));
            }
            Ok(Metered { value: (), usage })
        })
    }

    fn list_comments_of_issue(
        &self,
        query: IssueCommentsQuery,
    ) -> BoxFuture<'_, Result<Metered<Vec<Comment>>, GithubError>> {
        Box::pin(async move {
            self.scripted_failure("list_comments_of_issue", &query.repo)?;
            let usage = Usage::rest(1);
            self.charge("list_comments_of_issue", usage);
            let mut comments: Vec<Comment> = self
                .comments_on(&query.repo, query.issue_number)
                .into_iter()
                .filter(|c| {
                    query
                        .since
                        .as_deref()
                        .is_none_or(|s| c.updated_at.as_str() >= s)
                })
                .collect();
            {
                let s = self.lock();
                if let Some(repo) = s.repos.get(&query.repo) {
                    for c in repo.pull_request_comments.values() {
                        if c.issue_number == query.issue_number
                            && query
                                .since
                                .as_deref()
                                .is_none_or(|since| c.updated_at.as_str() >= since)
                        {
                            comments.push(c.clone());
                        }
                    }
                }
            }
            self.lock()
                .read_ids
                .extend(comments.iter().map(|c| c.node_id.clone()));
            Ok(Metered {
                value: comments,
                usage,
            })
        })
    }

    fn list_notifications(
        &self,
        query: super::NotificationsQuery,
    ) -> BoxFuture<'_, Result<Metered<super::NotificationsResponse>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let result = state.notifications.list(&query);
            if let Ok(metered) = &result {
                state.calls.push(("list_notifications", metered.usage));
            }
            result
        })
    }

    fn mark_notification_read(
        &self,
        thread_id: &str,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        let thread_id = thread_id.to_string();
        Box::pin(async move {
            let mut state = self.lock();
            let result = state.notifications.mark_read(&thread_id);
            if let Ok(metered) = &result {
                state.calls.push(("mark_notification_read", metered.usage));
            }
            result
        })
    }

    fn mark_notification_done(
        &self,
        thread_id: &str,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        let thread_id = thread_id.to_string();
        Box::pin(async move {
            let mut state = self.lock();
            let result = state.notifications.mark_done(&thread_id);
            if let Ok(metered) = &result {
                state.calls.push(("mark_notification_done", metered.usage));
            }
            result
        })
    }

    fn list_releases(
        &self,
        query: super::ReleasesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::ReleasesPage>>, GithubError>> {
        Box::pin(async move { releases::list_releases(self, query) })
    }

    fn list_tags(
        &self,
        query: super::TagsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::TagsPage>>, GithubError>> {
        Box::pin(async move { releases::list_tags(self, query) })
    }

    fn list_milestones(
        &self,
        query: super::MilestonesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::MilestonesPage>>, GithubError>> {
        Box::pin(async move { releases::list_milestones(self, query) })
    }

    fn compare_release_commits(
        &self,
        query: super::CompareCommitsQuery,
    ) -> BoxFuture<'_, Result<Metered<super::CompareCommitsResult>, GithubError>> {
        Box::pin(async move { releases::compare_release_commits(self, query) })
    }

    fn list_milestone_candidates(
        &self,
        query: super::MilestoneCandidatesQuery,
    ) -> BoxFuture<'_, Result<Metered<Vec<crate::releases::MilestoneCandidate>>, GithubError>> {
        Box::pin(async move { releases::list_milestone_candidates(self, query) })
    }

    fn generate_release_notes(
        &self,
        input: super::GenerateNotesInput,
    ) -> BoxFuture<'_, Result<Metered<super::GeneratedNotesResponse>, GithubError>> {
        Box::pin(async move {
            if let Some((entered, release)) = self.take_notes_gate(&input.repo) {
                let _ = entered.send(());
                let _ = release.await;
            }
            releases::generate_release_notes(self, input)
        })
    }

    fn create_release_draft(
        &self,
        draft: super::NewReleaseDraft,
    ) -> BoxFuture<'_, Result<Metered<crate::releases::RemoteRelease>, GithubError>> {
        Box::pin(async move { releases::create_release_draft(self, draft) })
    }

    fn update_release(
        &self,
        patch: super::ReleasePatch,
    ) -> BoxFuture<'_, Result<Metered<crate::releases::RemoteRelease>, GithubError>> {
        Box::pin(async move { releases::update_release(self, patch) })
    }

    fn get_release(
        &self,
        repo: RepoRef,
        database_id: u64,
    ) -> BoxFuture<'_, Result<Metered<Option<crate::releases::RemoteRelease>>, GithubError>> {
        Box::pin(async move { releases::get_release(self, repo, database_id) })
    }

    fn list_workflows(
        &self,
        query: super::WorkflowsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::WorkflowsPage>>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let result = state.actions.list_workflows(query)?;
            state.calls.push(("list_workflows", result.usage));
            Ok(result)
        })
    }

    fn list_workflow_runs(
        &self,
        query: super::WorkflowRunsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::WorkflowRunsPage>>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let result = state.actions.list_runs(query)?;
            state.calls.push(("list_workflow_runs", result.usage));
            Ok(result)
        })
    }

    fn get_workflow_run(
        &self,
        repo: RepoRef,
        run_id: u64,
    ) -> BoxFuture<'_, Result<Metered<crate::actions::model::WorkflowRun>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let result = state.actions.get_run(&repo, run_id)?;
            state.calls.push(("get_workflow_run", result.usage));
            Ok(result)
        })
    }

    fn list_run_jobs(
        &self,
        query: super::RunJobsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<super::RunJobsPage>>, GithubError>> {
        Box::pin(async move {
            self.pass_gate("list_run_jobs").await;
            let mut state = self.lock();
            let result = state.actions.list_jobs(query)?;
            state.calls.push(("list_run_jobs", result.usage));
            Ok(result)
        })
    }

    fn get_workflow_file(
        &self,
        repo: RepoRef,
        path: String,
        git_ref: String,
    ) -> BoxFuture<'_, Result<Metered<String>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let result = state.actions.get_workflow_file(&repo, &path, &git_ref)?;
            state.calls.push(("get_workflow_file", result.usage));
            Ok(result)
        })
    }

    fn dispatch_workflow(
        &self,
        dispatch: super::WorkflowDispatchCall,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let result = state.actions.dispatch_workflow(dispatch)?;
            state.calls.push(("dispatch_workflow", result.usage));
            Ok(result)
        })
    }

    fn rerun_workflow_run(
        &self,
        rerun: super::RerunWorkflowCall,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            // A pull request's retry of failed jobs is a write of the queue like the others: a
            // test fails or loses its answer with `fail_next_writes`.
            if let Some(error) = state.write_failures.pop_front() {
                state.calls.push(("rerun_workflow_run", Usage::NONE));
                return Err(error);
            }
            let result = state.actions.rerun_workflow_run(rerun)?;
            state.calls.push(("rerun_workflow_run", result.usage));
            Ok(result)
        })
    }

    fn cancel_workflow_run(
        &self,
        repo: RepoRef,
        run_id: u64,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let result = state.actions.cancel_workflow_run(repo, run_id)?;
            state.calls.push(("cancel_workflow_run", result.usage));
            Ok(result)
        })
    }

    fn get_job_log_redirect(
        &self,
        repo: RepoRef,
        job_id: u64,
    ) -> BoxFuture<'_, Result<Metered<String>, GithubError>> {
        Box::pin(async move {
            let mut state = self.lock();
            let result = state.actions.get_job_log_redirect(repo, job_id)?;
            state.calls.push(("get_job_log_redirect", result.usage));
            Ok(result)
        })
    }

    fn head_signed_url(
        &self,
        signed_url: String,
    ) -> BoxFuture<'_, Result<super::SignedHeadResponse, GithubError>> {
        Box::pin(async move { self.lock().actions.head_signed_url(&signed_url) })
    }

    fn get_signed_url_range(
        &self,
        signed_url: String,
        start: u64,
        end: u64,
        max_bytes: u64,
    ) -> BoxFuture<'_, Result<super::SignedRangeResponse, GithubError>> {
        Box::pin(async move {
            self.lock()
                .actions
                .get_signed_url_range(signed_url, start, end, max_bytes)
        })
    }

    fn probe_pull_requests(
        &self,
        repo: RepoRef,
        etag: Option<String>,
    ) -> BoxFuture<'_, Result<Metered<Conditional<()>>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            self.scripted_failure("probe_pull_requests", &repo)?;
            // GitHub answers 404 for a repository the token cannot see; it still counts.
            if !self.lock().repos.contains_key(&repo) {
                self.charge("probe_pull_requests", Usage::rest(1));
                return Err(GithubError::NotFound(repo.full_name()));
            }
            let now = self.lock().prs.probe_etag(&repo);
            if etag.as_deref() == Some(now.as_str()) {
                self.charge("probe_pull_requests", Usage::NONE);
                return Ok(Metered {
                    value: Conditional::NotModified,
                    usage: Usage::NONE,
                });
            }
            self.charge("probe_pull_requests", Usage::rest(1));
            Ok(Metered {
                value: Conditional::Modified {
                    value: (),
                    etag: Some(now),
                },
                usage: Usage::rest(1),
            })
        })
    }

    fn list_pull_requests(
        &self,
        query: PullRequestsQuery,
    ) -> BoxFuture<'_, Result<Metered<PullRequestsPage>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            self.scripted_failure("list_pull_requests", &query.repo)?;
            // GitHub answers 404 for a repository the token cannot see; it still counts.
            if !self.lock().repos.contains_key(&query.repo) {
                self.charge("list_pull_requests", Usage::graphql(1));
                return Err(GithubError::NotFound(query.repo.full_name()));
            }
            let res = self.lock().prs.list_pull_requests(&query)?;
            self.charge("list_pull_requests", res.usage);
            Ok(res)
        })
    }

    fn read_pr_head_checks(
        &self,
        pr_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<Metered<Vec<PrHeadChecks>>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            {
                let mut state = self.lock();
                if let Some(Some(error)) = state.head_checks_script.pop_front() {
                    state.calls.push(("read_pr_head_checks", Usage::NONE));
                    return Err(error);
                }
            }
            let res = self.lock().prs.read_pr_head_checks(&pr_ids)?;
            self.charge("read_pr_head_checks", res.usage);
            Ok(res)
        })
    }

    fn read_pr_detail_collection(
        &self,
        query: PrDetailQuery,
    ) -> BoxFuture<'_, Result<Metered<PrDetailCollectionPage>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            self.scripted_failure("read_pr_detail_collection", &query.repo)?;
            self.pass_gate("read_pr_detail_collection").await;
            let res = self.lock().prs.read_pr_detail_collection(&query)?;
            self.charge("read_pr_detail_collection", res.usage);
            Ok(res)
        })
    }

    fn read_pr_detail_all(
        &self,
        query: PrDetailAllQuery,
    ) -> BoxFuture<'_, Result<Metered<PrDetailAll>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            self.scripted_failure("read_pr_detail_all", &query.repo)?;
            self.pass_gate("read_pr_detail_all").await;
            let res = {
                let mut inner = self.lock();
                let mut pages = Vec::new();
                let mut usage = Usage::NONE;
                for collection in crate::prs::PrDetailCollection::ALL {
                    let one = PrDetailQuery {
                        pr_id: query.pr_id.clone(),
                        repo: query.repo.clone(),
                        pr_number: query.pr_number,
                        collection,
                        after: None,
                    };
                    let metered = inner.prs.read_pr_detail_collection(&one)?;
                    if pages.is_empty() {
                        usage = metered.usage;
                    }
                    pages.push((collection, metered.value));
                }
                Metered {
                    value: PrDetailAll { pages },
                    usage,
                }
            };
            self.charge("read_pr_detail_all", res.usage);
            Ok(res)
        })
    }

    fn read_pr_details_batch(
        &self,
        queries: Vec<PrDetailAllQuery>,
    ) -> BoxFuture<'_, Result<Metered<PrDetailsBatch>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            self.failing_call("read_pr_details_batch")?;
            if let Some(first) = queries.first() {
                self.scripted_failure("read_pr_details_batch", &first.repo)?;
            }
            self.pass_gate("read_pr_details_batch").await;
            let res = {
                let mut inner = self.lock();
                let mut out = Vec::new();
                for query in &queries {
                    let mut pages = Vec::new();
                    for collection in crate::prs::PrDetailCollection::ALL {
                        let one = PrDetailQuery {
                            pr_id: query.pr_id.clone(),
                            repo: query.repo.clone(),
                            pr_number: query.pr_number,
                            collection,
                            after: None,
                        };
                        match inner.prs.read_pr_detail_collection(&one) {
                            Ok(metered) => pages.push((collection, metered.value)),
                            // Gone from GitHub: left out, as the real answer's `null`.
                            Err(GithubError::NotFound(_)) => break,
                            Err(error) => return Err(error),
                        }
                    }
                    if pages.len() == crate::prs::PrDetailCollection::ALL.len() {
                        out.push((query.pr_id.clone(), PrDetailAll { pages }));
                    }
                }
                // One query, one point for up to the batch size.
                Metered {
                    value: out,
                    usage: Usage::graphql(1),
                }
            };
            self.charge("read_pr_details_batch", res.usage);
            Ok(res)
        })
    }

    fn read_actions_job_steps(
        &self,
        job: crate::prs::ActionsJobRef,
    ) -> BoxFuture<'_, Result<Metered<Vec<crate::prs::FailedStep>>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            let res = self.lock().prs.read_actions_job_steps(&job)?;
            self.charge("read_actions_job_steps", res.usage);
            Ok(res)
        })
    }

    fn add_pr_comment(
        &self,
        pr_id: String,
        body: String,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::PrComment>, GithubError>> {
        Box::pin(async move {
            let viewer = self.require_signed_in()?.login;
            let mut s = self.lock();
            let now = s.begin_write("add_pr_comment")?;
            let (pr_comment, issue_comment) = s.prs.add_pr_comment(&pr_id, body, &viewer, now)?;
            s.repos
                .entry(issue_comment.repo.clone())
                .or_default()
                .pull_request_comments
                .insert(issue_comment.node_id.clone(), issue_comment);
            s.answer(pr_comment)
        })
    }

    fn submit_pr_review(
        &self,
        review: NewPrReview,
    ) -> BoxFuture<'_, Result<Metered<SubmittedPrReview>, GithubError>> {
        Box::pin(async move {
            let viewer = self.require_signed_in()?.login;
            let mut s = self.lock();
            let now = s.begin_write("submit_pr_review")?;
            let res = s.prs.submit_pr_review(review, &viewer, now)?;
            s.answer(res.value)
        })
    }

    fn edit_pr(
        &self,
        edit: PrEdit,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::EditedPullRequest>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            let mut s = self.lock();
            let now = s.begin_write("edit_pr")?;
            let res = s.prs.edit_pr(edit, now)?;
            s.answer(res.value)
        })
    }

    fn set_pr_draft(
        &self,
        pr_id: String,
        is_draft: bool,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::RemotePullRequest>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            let mut s = self.lock();
            let now = s.begin_write("set_pr_draft")?;
            let res = s.prs.set_pr_draft(&pr_id, is_draft, now)?;
            s.answer(res.value)
        })
    }

    fn rerequest_check_suite(
        &self,
        repo: RepoRef,
        check_suite_id: u64,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            let mut s = self.lock();
            if let Some(error) = s.write_failures.pop_front() {
                s.calls.push(("rerequest_check_suite", Usage::NONE));
                return Err(error);
            }
            let res = s.prs.rerequest_check_suite(repo, check_suite_id)?;
            s.calls.push(("rerequest_check_suite", res.usage));
            Ok(res)
        })
    }

    fn merge_pr(
        &self,
        req: MergePrRequest,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::RemotePullRequest>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            let mut s = self.lock();
            let now = s.begin_write("merge_pr")?;
            let res = s.prs.merge_pr(req, now)?;
            s.answer(res.value)
        })
    }

    fn delete_pr_branch(
        &self,
        req: DeleteRefRequest,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            let mut s = self.lock();
            let _ = s.begin_write("delete_pr_branch")?;
            s.prs.delete_pr_branch(req)?;
            s.answer(())
        })
    }

    fn request_pr_reviewer(
        &self,
        repo: RepoRef,
        number: u64,
        reviewer_login: String,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::RequestedReviewer>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            let mut s = self.lock();
            let now = s.begin_write("request_pr_reviewer")?;
            // A REST write: one request, no GraphQL points.
            if let Some(last) = s.calls.last_mut() {
                last.1 = Usage::rest(1);
            }
            let res = s
                .prs
                .request_pr_reviewer(&repo, number, &reviewer_login, now)?;
            let answered = s.answer(res.value)?;
            Ok(Metered {
                value: answered.value,
                usage: res.usage,
            })
        })
    }

    fn repository_access(
        &self,
        repo: RepoRef,
    ) -> BoxFuture<'_, Result<Metered<RepoAccess>, GithubError>> {
        self.repository_access_impl(repo)
    }

    fn create_private_repository(
        &self,
        name: String,
    ) -> BoxFuture<'_, Result<Metered<RepoRef>, GithubError>> {
        self.create_private_repository_impl(name)
    }

    fn read_file(&self, query: FileQuery) -> BoxFuture<'_, Result<Metered<FileRead>, GithubError>> {
        self.read_file_impl(query)
    }

    fn write_file(
        &self,
        write: FileWrite,
    ) -> BoxFuture<'_, Result<Metered<FileWritten>, GithubError>> {
        self.write_file_impl(write)
    }
}

impl FakeGithub {
    pub fn put_notification(&self, thread: crate::inbox::RemoteNotification) {
        self.lock().notifications.put(thread);
    }

    pub fn set_notifications_poll_interval(&self, secs: Option<u64>) {
        self.lock().notifications.set_poll_interval(secs);
    }

    pub fn set_notifications_page_size(&self, size: usize) {
        self.lock().notifications.set_page_size(size);
    }

    pub fn set_notifications_error(&self, error: Option<GithubError>) {
        self.lock().notifications.set_read_error(error);
    }

    /// The next request for notifications page `page` fails with `error`, once.
    pub fn fail_notifications_page_once(&self, page: u32, error: GithubError) {
        self.lock().notifications.fail_page_once(page, error);
    }

    pub fn fail_mark_notification_read(&self, error: GithubError) {
        self.lock().notifications.push_mark_read_failure(error);
    }

    /// The next `DELETE /notifications/threads/{id}` fails with `error`, once.
    pub fn fail_mark_notification_done(&self, error: GithubError) {
        self.lock().notifications.push_mark_done_failure(error);
    }

    pub fn notification(&self, thread_id: &str) -> Option<crate::inbox::RemoteNotification> {
        self.lock().notifications.get(thread_id).cloned()
    }

    pub fn add_repo(&self, repo: RepoRef) {
        self.lock().repos.entry(repo).or_default();
    }

    pub fn put_workflow(&self, workflow: crate::actions::model::Workflow) {
        self.lock().actions.put_workflow(workflow);
    }

    pub fn put_workflow_file(&self, repo: RepoRef, path: &str, git_ref: &str, yaml: &str) {
        self.lock().actions.put_workflow_file(
            repo,
            path.to_string(),
            git_ref.to_string(),
            yaml.to_string(),
        );
    }

    pub fn put_run(&self, run: crate::actions::model::WorkflowRun) {
        self.lock().actions.put_run(run);
    }

    pub fn put_job(&self, job: crate::actions::model::WorkflowJob) {
        self.lock().actions.put_job(job);
    }

    pub fn put_job_log(&self, repo: RepoRef, job_id: u64, log: actions::FakeJobLog) {
        self.lock().actions.put_job_log(repo, job_id, log);
    }

    pub fn set_actions_runs_page_size(&self, size: usize) {
        self.lock().actions.runs_page_size = Some(size);
    }

    pub fn fail_next_actions_command(&self, error: GithubError) {
        self.lock().actions.next_command_errors.push_back(error);
    }

    pub fn fail_next_actions_read(&self, error: GithubError) {
        self.lock().actions.next_read_errors.push_back(error);
    }

    /// Scripts the next `read_pr_head_checks` calls, in order: `None` answers as usual,
    /// `Some(error)` fails with it, counted as a call that cost nothing.
    pub fn script_head_checks(&self, outcomes: Vec<Option<GithubError>>) {
        self.lock().head_checks_script.extend(outcomes);
    }

    pub fn actions_dispatches(&self) -> Vec<super::WorkflowDispatchCall> {
        self.lock().actions.dispatches.clone()
    }

    pub fn actions_reruns(&self) -> Vec<super::RerunWorkflowCall> {
        self.lock().actions.reruns.clone()
    }

    pub fn actions_cancels(&self) -> Vec<(RepoRef, u64)> {
        self.lock().actions.cancels.clone()
    }

    pub fn actions_range_requests(&self) -> Vec<(String, u64, u64, u64)> {
        self.lock().actions.range_requests.clone()
    }
}

impl State {
    /// The repository's labels called `names`, as the fake's catalog (or its issues) knows them.
    pub(super) fn resolve_labels(
        &self,
        repo_ref: &RepoRef,
        names: &[String],
    ) -> Result<Vec<Label>, GithubError> {
        let repo = self
            .repos
            .get(repo_ref)
            .ok_or_else(|| GithubError::NotFound(repo_ref.full_name()))?;
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            if let Some(found) = repo
                .labels
                .iter()
                .find(|l| l.name.eq_ignore_ascii_case(name))
            {
                out.push(found.clone());
            } else if !repo.labels.is_empty() {
                return Err(GithubError::NotFound(format!(
                    "label {name} in {}",
                    repo_ref.full_name()
                )));
            } else {
                let from_issues = repo
                    .issues
                    .values()
                    .flat_map(|i| &i.labels)
                    .find(|l| l.name.eq_ignore_ascii_case(name))
                    .cloned();
                out.push(from_issues.unwrap_or_else(|| Label {
                    name: name.clone(),
                    color: String::new(),
                }));
            }
        }
        Ok(out)
    }
}

impl State {
    fn apply_add_labels(
        &mut self,
        change: &IssueLabelChange,
        now: &str,
    ) -> Result<RemoteIssue, GithubError> {
        let resolved = self.resolve_labels(&change.repo, &change.labels)?;
        let repo = self
            .repos
            .get_mut(&change.repo)
            .ok_or_else(|| GithubError::NotFound(change.repo.full_name()))?;
        let issue = repo
            .issues
            .values_mut()
            .find(|i| i.node_id == change.issue_id)
            .ok_or_else(|| GithubError::NotFound(change.issue_id.clone()))?;
        for label in resolved {
            if !issue
                .labels
                .iter()
                .any(|l| l.name.eq_ignore_ascii_case(&label.name))
            {
                issue.labels.push(label);
            }
        }
        issue.updated_at = now.to_string();
        let issue = issue.clone();
        repo.issues_rev += 1;
        Ok(issue)
    }

    fn apply_remove_labels(
        &mut self,
        change: &IssueLabelChange,
        now: &str,
    ) -> Result<RemoteIssue, GithubError> {
        if let Some(repo) = self.repos.get(&change.repo)
            && !repo.labels.is_empty()
        {
            for name in &change.labels {
                if !repo
                    .labels
                    .iter()
                    .any(|l| l.name.eq_ignore_ascii_case(name))
                {
                    return Err(GithubError::NotFound(format!(
                        "label {name} in {}",
                        change.repo.full_name()
                    )));
                }
            }
        }
        let repo = self
            .repos
            .get_mut(&change.repo)
            .ok_or_else(|| GithubError::NotFound(change.repo.full_name()))?;
        let issue = repo
            .issues
            .values_mut()
            .find(|i| i.node_id == change.issue_id)
            .ok_or_else(|| GithubError::NotFound(change.issue_id.clone()))?;
        issue
            .labels
            .retain(|l| !change.labels.iter().any(|r| l.name.eq_ignore_ascii_case(r)));
        issue.updated_at = now.to_string();
        let issue = issue.clone();
        repo.issues_rev += 1;
        Ok(issue)
    }

    fn apply_add_assignees(
        &mut self,
        change: &IssueAssigneeChange,
        now: &str,
    ) -> Result<RemoteIssue, GithubError> {
        let resolved: Vec<Assignee> = {
            let repo = self
                .repos
                .get(&change.repo)
                .ok_or_else(|| GithubError::NotFound(change.repo.full_name()))?;
            let viewer_login = self.viewer.as_ref().map(|v| v.login.as_str());
            let mut out = Vec::with_capacity(change.assignees.len());
            for login in &change.assignees {
                if let Some(found) = repo
                    .assignees
                    .iter()
                    .find(|a| a.login.eq_ignore_ascii_case(login))
                {
                    out.push(found.clone());
                } else if !repo.assignees.is_empty()
                    && !viewer_login.is_some_and(|v| v.eq_ignore_ascii_case(login))
                {
                    return Err(GithubError::NotFound(format!("user {login}")));
                } else {
                    let from_issues = repo
                        .issues
                        .values()
                        .flat_map(|i| &i.assignees)
                        .find(|a| a.login.eq_ignore_ascii_case(login))
                        .cloned();
                    out.push(from_issues.unwrap_or_else(|| Assignee {
                        login: login.clone(),
                        avatar_url: String::new(),
                    }));
                }
            }
            out
        };
        let repo = self
            .repos
            .get_mut(&change.repo)
            .ok_or_else(|| GithubError::NotFound(change.repo.full_name()))?;
        let issue = repo
            .issues
            .values_mut()
            .find(|i| i.node_id == change.issue_id)
            .ok_or_else(|| GithubError::NotFound(change.issue_id.clone()))?;
        for assignee in resolved {
            if self.unassignable.contains(&assignee.login.to_lowercase()) {
                continue;
            }
            if !issue
                .assignees
                .iter()
                .any(|a| a.login.eq_ignore_ascii_case(&assignee.login))
            {
                issue.assignees.push(assignee);
            }
        }
        issue.updated_at = now.to_string();
        let issue = issue.clone();
        repo.issues_rev += 1;
        Ok(issue)
    }

    fn apply_remove_assignees(
        &mut self,
        change: &IssueAssigneeChange,
        now: &str,
    ) -> Result<RemoteIssue, GithubError> {
        let repo = self
            .repos
            .get_mut(&change.repo)
            .ok_or_else(|| GithubError::NotFound(change.repo.full_name()))?;
        let issue = repo
            .issues
            .values_mut()
            .find(|i| i.node_id == change.issue_id)
            .ok_or_else(|| GithubError::NotFound(change.issue_id.clone()))?;
        issue.assignees.retain(|a| {
            !change
                .assignees
                .iter()
                .any(|r| a.login.eq_ignore_ascii_case(r))
        });
        issue.updated_at = now.to_string();
        let issue = issue.clone();
        repo.issues_rev += 1;
        Ok(issue)
    }

    /// A comment write starts ([`State::begin_write`]). Returns what it costs and whether its
    /// answer is to be lost.
    fn begin_comment_write(&mut self, name: &'static str) -> Result<(Usage, bool), GithubError> {
        self.begin_write(name)?;
        let lost = self.lost_answers > 0;
        self.lost_answers = self.lost_answers.saturating_sub(1);
        Ok((Usage::graphql(MUTATION_POINTS), lost))
    }

    /// GitHub's time, for what a write stamps.
    fn now(&self) -> Result<String, GithubError> {
        self.clock
            .as_ref()
            .map(|c| c.now().to_iso())
            .ok_or_else(|| GithubError::Unexpected("the fake has no clock to write".into()))
    }
}

/// Whether a scripted read failure fails a whole aliased GraphQL query, as GitHub does for a
/// rate limit, a refused token or a lost connection, rather than one repository's alias.
fn fails_the_whole_query(error: &GithubError) -> bool {
    matches!(
        error,
        GithubError::RateLimited { .. }
            | GithubError::Unauthorized
            | GithubError::Network(_)
            | GithubError::NoAnswer(_)
            | GithubError::GatewayTimeout(_)
    )
}

/// A weak ETag over what a page of issues or comments listed, stable across runs.
fn hash_issue(h: &mut impl std::hash::Hasher, i: &RemoteIssue) {
    use std::hash::Hash;
    i.node_id.hash(h);
    i.repo.owner.hash(h);
    i.repo.name.hash(h);
    i.number.hash(h);
    i.title.hash(h);
    i.body.hash(h);
    (i.state == IssueState::Open).hash(h);
    i.labels.len().hash(h);
    for l in &i.labels {
        l.name.hash(h);
        l.color.hash(h);
    }
    i.assignees.len().hash(h);
    for a in &i.assignees {
        a.login.hash(h);
        a.avatar_url.hash(h);
    }
    i.updated_at.hash(h);
    i.planning
        .status
        .as_ref()
        .map(|s| (&s.name, s.category))
        .hash(h);
    i.planning.priority.hash(h);
    i.planning.effort.hash(h);
    i.planning
        .milestone
        .as_ref()
        .map(|m| (m.number, &m.title))
        .hash(h);
}

fn hash_comment(h: &mut impl std::hash::Hasher, c: &Comment) {
    use std::hash::Hash;
    c.node_id.hash(h);
    c.database_id.hash(h);
    c.repo.owner.hash(h);
    c.repo.name.hash(h);
    c.issue_number.hash(h);
    c.author_login.hash(h);
    c.author_avatar_url.hash(h);
    c.body.hash(h);
    c.created_at.hash(h);
    c.updated_at.hash(h);
}

trait HashListed {
    fn hash_listed(&self, h: &mut impl std::hash::Hasher);
}

impl HashListed for (&Comment, bool) {
    fn hash_listed(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        hash_comment(h, self.0);
        self.1.hash(h);
    }
}

impl HashListed for (&RemoteIssue, bool) {
    fn hash_listed(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        hash_issue(h, self.0);
        self.1.hash(h);
    }
}

fn listed_etag<T: HashListed>(listed: &[T]) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    listed.len().hash(&mut hasher);
    for entry in listed {
        entry.hash_listed(&mut hasher);
    }
    format!("W/\"{:016x}\"", hasher.finish())
}

impl State {
    /// The start of every write: a scripted failure, else the write is charged and counted, and
    /// the readings due after it take effect. Returns GitHub's time for `updatedAt`.
    fn begin_write(&mut self, name: &'static str) -> Result<String, GithubError> {
        if let Some(error) = self.write_failures.pop_front() {
            self.calls.push((name, Usage::NONE));
            return Err(error);
        }
        self.calls.push((name, Usage::graphql(MUTATION_POINTS)));
        self.write_rev += 1;
        self.writes_done += 1;
        let done = self.writes_done;
        let now_due: Vec<RateReading> = self
            .rates_after_writes
            .iter()
            .filter(|(after, _)| *after == done)
            .map(|(_, reading)| *reading)
            .collect();
        for reading in now_due {
            self.rates.insert(reading.resource, reading);
        }
        self.clock
            .as_ref()
            .map(|c| c.now().to_iso())
            .ok_or_else(|| GithubError::Unexpected("the fake has no clock to write".into()))
    }

    /// The end of a write that went through: its answer, or `NoAnswer` when the test lost it.
    fn answer<T>(&mut self, value: T) -> Result<Metered<T>, GithubError> {
        if self.lost_answers > 0 {
            self.lost_answers -= 1;
            return Err(GithubError::NoAnswer("timed out waiting for GitHub".into()));
        }
        Ok(Metered {
            value,
            usage: Usage::graphql(MUTATION_POINTS),
        })
    }

    fn issue_mut(&mut self, node_id: &str) -> Option<&mut RemoteIssue> {
        self.repos
            .values_mut()
            .flat_map(|r| r.issues.values_mut())
            .find(|i| i.node_id == node_id)
    }
}

impl FakeGithub {
    /// `size` open issues of `repo` with their links, from the cursor `after` (an index).
    fn links_page(&self, repo: &RepoRef, after: Option<&str>, size: usize) -> Option<LinksPage> {
        let state = self.lock();
        let repo = state.repos.get(repo)?;
        let open: Vec<&RemoteIssue> = repo
            .issues
            .values()
            .filter(|i| i.state == IssueState::Open)
            .collect();
        let start: usize = after.and_then(|a| a.parse().ok()).unwrap_or(0);
        let end = start.saturating_add(size);
        Some(LinksPage {
            issues: open
                .iter()
                .skip(start)
                .take(size)
                .map(|i| {
                    repo.links
                        .get(&i.node_id)
                        .cloned()
                        .unwrap_or(RemoteIssueLinks {
                            node_id: i.node_id.clone(),
                            sub_issues: vec![],
                            blocked_by: vec![],
                        })
                })
                .collect(),
            end_cursor: (open.len() > end).then(|| end.to_string()),
        })
    }
}

/// Builders for test scenarios.
#[cfg(test)]
pub(crate) mod scenario {
    use crate::model::{Comment, IssueState, RemoteIssue, RemoteIssueLinks, RepoRef};
    use crate::planning_copy::{FieldIteration, FieldOption, ProjectField, ProjectFieldType};

    /// Issue `n` has the given sub-issues and blockers, by number.
    pub(crate) fn links(n: u64, sub_issues: &[u64], blocked_by: &[u64]) -> RemoteIssueLinks {
        let ids = |ns: &[u64]| ns.iter().map(|m| format!("I_{m}")).collect();
        RemoteIssueLinks {
            node_id: format!("I_{n}"),
            sub_issues: ids(sub_issues),
            blocked_by: ids(blocked_by),
        }
    }

    pub(crate) fn repo() -> RepoRef {
        RepoRef::new("kuxyy", "pard")
    }

    /// Issue `number`, updated `minute` minutes after 2026-12-09 00:00 UTC.
    pub(crate) fn issue(number: u64, minute: u32) -> RemoteIssue {
        RemoteIssue {
            node_id: format!("I_{number}"),
            repo: repo(),
            number,
            title: format!("Issue {number}"),
            body: String::new(),
            state: IssueState::Open,
            labels: vec![],
            assignees: vec![],
            updated_at: at(minute),
            planning: Default::default(),
        }
    }

    /// Comment `id` on issue `issue` of kuxyy/pard by `octo`, written and updated at `minute`.
    pub(crate) fn comment(id: u64, issue: u64, minute: u32) -> Comment {
        Comment {
            node_id: format!("IC_{id}"),
            database_id: id,
            repo: repo(),
            issue_number: issue,
            author_login: "octo".into(),
            author_avatar_url: "https://avatars.githubusercontent.com/u/2".into(),
            body: format!("Comment {id}"),
            created_at: at(minute),
            updated_at: at(minute),
        }
    }

    /// A single-select field `F_<name>` whose options are `O_<name>`.
    pub(crate) fn single_select(name: &str, options: &[&str]) -> ProjectField {
        ProjectField {
            id: format!("F_{name}"),
            name: name.to_string(),
            data_type: ProjectFieldType::SingleSelect,
            options: options
                .iter()
                .map(|o| FieldOption {
                    id: format!("O_{o}"),
                    name: (*o).to_string(),
                })
                .collect(),
            iterations: vec![],
        }
    }

    /// An iteration field `F_<name>` with weekly iterations `It 1`, `It 2`... from 2026-12-07.
    pub(crate) fn iteration(name: &str, count: u32) -> ProjectField {
        ProjectField {
            id: format!("F_{name}"),
            name: name.to_string(),
            data_type: ProjectFieldType::Iteration,
            options: vec![],
            iterations: (1..=count)
                .map(|n| FieldIteration {
                    id: format!("IT_{n}"),
                    title: format!("It {n}"),
                    start_date: format!("2026-12-{:02}", 7 * n),
                    duration: 7,
                })
                .collect(),
        }
    }

    /// A field of another type, with no options.
    pub(crate) fn plain(name: &str, data_type: ProjectFieldType) -> ProjectField {
        ProjectField {
            id: format!("F_{name}"),
            name: name.to_string(),
            data_type,
            options: vec![],
            iterations: vec![],
        }
    }

    pub(crate) fn at(minute: u32) -> String {
        format!("2026-12-09T{:02}:{:02}:00Z", minute / 60, minute % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn viewer_returns_the_login_and_costs_one_point() {
        let github = FakeGithub::signed_in("octo");
        let viewer = github.viewer().await.unwrap();
        assert_eq!(viewer.value.login, "octo");
        assert_eq!(viewer.usage, Usage::graphql(1));
    }

    #[tokio::test]
    async fn spent_adds_up_every_call() {
        let github = FakeGithub::signed_in("octo");
        for _ in 0..3 {
            github.viewer().await.unwrap();
        }
        assert_eq!(github.spent(), Usage::graphql(3));
        assert_eq!(github.calls(), ["viewer", "viewer", "viewer"]);
    }

    #[tokio::test]
    async fn without_a_valid_token_the_call_is_refused_and_free() {
        let github = FakeGithub::default();
        assert_eq!(
            github.viewer().await.unwrap_err(),
            GithubError::Unauthorized
        );
        assert_eq!(github.spent(), Usage::NONE);
        assert_eq!(github.calls(), ["viewer"]);
    }

    fn query(since: Option<&str>, page: u32, etag: Option<String>) -> IssuesQuery {
        IssuesQuery {
            repo: scenario::repo(),
            since: since.map(str::to_string),
            page,
            etag,
        }
    }

    fn modified(answer: Conditional<IssuesPage>) -> (IssuesPage, Option<String>) {
        match answer {
            Conditional::Modified { value, etag } => (value, etag),
            Conditional::NotModified => panic!("expected a page"),
        }
    }

    #[tokio::test]
    async fn list_issues_pages_oldest_update_first_and_filters_by_since() {
        let github = FakeGithub::signed_in("octo");
        for n in 1..=150 {
            github.put_issue(scenario::issue(n, 200 - u32::try_from(n).unwrap()));
        }
        let first = github.list_issues(query(None, 1, None)).await.unwrap();
        let (page, _) = modified(first.value);
        assert_eq!(page.issues.len(), 100);
        assert!(page.has_next);
        assert_eq!(page.last_page, Some(2), "like GitHub's Link rel=\"last\"");
        assert_eq!(page.issues[0].number, 150, "oldest update first");
        assert_eq!(first.usage, Usage::rest(1));

        let (page, _) = modified(
            github
                .list_issues(query(None, 2, None))
                .await
                .unwrap()
                .value,
        );
        assert_eq!((page.issues.len(), page.has_next), (50, false));
        assert_eq!(page.last_page, None);

        let since = scenario::at(195);
        let (page, _) = modified(
            github
                .list_issues(query(Some(&since), 1, None))
                .await
                .unwrap()
                .value,
        );
        let numbers: Vec<u64> = page.issues.iter().map(|i| i.number).collect();
        assert_eq!(numbers, [5, 4, 3, 2, 1], "since is inclusive");
    }

    #[tokio::test]
    async fn a_matching_etag_is_free_until_something_changes() {
        let github = FakeGithub::signed_in("octo");
        github.put_issue(scenario::issue(1, 0));
        let (_, etag) = modified(
            github
                .list_issues(query(None, 1, None))
                .await
                .unwrap()
                .value,
        );

        let again = github
            .list_issues(query(None, 1, etag.clone()))
            .await
            .unwrap();
        assert_eq!(again.value, Conditional::NotModified);
        assert_eq!(again.usage, Usage::NONE);

        github.put_issue(scenario::issue(1, 5));
        let after = github.list_issues(query(None, 1, etag)).await.unwrap();
        assert!(matches!(after.value, Conditional::Modified { .. }));
        assert_eq!(github.spent(), Usage::rest(2));
    }

    #[tokio::test]
    async fn an_unknown_repository_is_not_found() {
        let github = FakeGithub::signed_in("octo");
        let error = github.list_issues(query(None, 1, None)).await.unwrap_err();
        assert_eq!(error, GithubError::NotFound("kuxyy/pard".into()));
    }
}
