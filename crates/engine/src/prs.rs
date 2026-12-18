//! Pull requests, reviews, checks, projections, and typed facts for downstream milestones (M8/M9).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{CommentWrite, ItemWrite, Label, RepoRef};

/// Author of a PR, review, or comment. Preserves actual login even when an agent shares the
/// viewer's account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrAuthor {
    pub login: String,
    pub avatar_url: String,
    #[serde(default)]
    pub is_bot: bool,
}

/// Classification of a PR author: viewer first, then known agent, then other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorClass {
    Viewer,
    Agent,
    Other,
}

/// Classifies an author login against the signed-in viewer and known agent logins.
/// Viewer always wins first, even if the same login appears in `known_agents`.
pub fn classify_author(
    author_login: &str,
    viewer_login: Option<&str>,
    known_agents: &[String],
) -> AuthorClass {
    if let Some(viewer) = viewer_login
        && author_login.eq_ignore_ascii_case(viewer)
    {
        return AuthorClass::Viewer;
    }
    if known_agents
        .iter()
        .any(|agent| author_login.eq_ignore_ascii_case(agent))
    {
        return AuthorClass::Agent;
    }
    AuthorClass::Other
}

/// Classifies a PR author: the viewer first, then the explicit agents, then any bot account
/// GitHub marks as one (`is_bot`), so agents' PRs are known from synced data alone, before the
/// UI names any agent and after a restart.
pub fn classify_pr_author(
    author_login: &str,
    author_is_bot: bool,
    viewer_login: Option<&str>,
    known_agents: &[String],
) -> AuthorClass {
    match classify_author(author_login, viewer_login, known_agents) {
        AuthorClass::Other if author_is_bot => AuthorClass::Agent,
        class => class,
    }
}

/// Lifecycle state of a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrState {
    Open,
    Closed,
    Merged,
}

impl PrState {
    pub fn as_str(self) -> &'static str {
        match self {
            PrState::Open => "open",
            PrState::Closed => "closed",
            PrState::Merged => "merged",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "open" | "OPEN" => Some(PrState::Open),
            "closed" | "CLOSED" => Some(PrState::Closed),
            "merged" | "MERGED" => Some(PrState::Merged),
            _ => None,
        }
    }
}

/// What an open PR waits for, declared in the order the Pull requests page lists the groups.
/// `pr_group` decides which one a PR is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrGroup {
    ReadyToMerge,
    ChecksFailed,
    ChangesRequested,
    Conflicts,
    NeedsReview,
    Blocked,
    ChecksRunning,
    /// GitHub has not computed whether it can merge: never reads as ready.
    Checking,
    Draft,
}

/// Aggregated review decision from GitHub (`PullRequest.reviewDecision`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewDecision {
    Approved,
    ChangesRequested,
    ReviewRequired,
    #[default]
    None,
}

impl ReviewDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewDecision::Approved => "approved",
            ReviewDecision::ChangesRequested => "changes_requested",
            ReviewDecision::ReviewRequired => "review_required",
            ReviewDecision::None => "none",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "approved" | "APPROVED" => ReviewDecision::Approved,
            "changes_requested" | "CHANGES_REQUESTED" => ReviewDecision::ChangesRequested,
            "review_required" | "REVIEW_REQUIRED" => ReviewDecision::ReviewRequired,
            _ => ReviewDecision::None,
        }
    }
}

/// State of an individual review (`PullRequestReview.state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Approved,
    ChangesRequested,
    Commented,
    Dismissed,
    Pending,
}

impl ReviewState {
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewState::Approved => "approved",
            ReviewState::ChangesRequested => "changes_requested",
            ReviewState::Commented => "commented",
            ReviewState::Dismissed => "dismissed",
            ReviewState::Pending => "pending",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "approved" | "APPROVED" => ReviewState::Approved,
            "changes_requested" | "CHANGES_REQUESTED" => ReviewState::ChangesRequested,
            "dismissed" | "DISMISSED" => ReviewState::Dismissed,
            "pending" | "PENDING" => ReviewState::Pending,
            _ => ReviewState::Commented,
        }
    }
}

/// Review action submitted by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewEvent {
    Approve,
    RequestChanges,
}

impl ReviewEvent {
    pub fn graphql_str(self) -> &'static str {
        match self {
            ReviewEvent::Approve => "APPROVE",
            ReviewEvent::RequestChanges => "REQUEST_CHANGES",
        }
    }

    pub fn review_state(self) -> ReviewState {
        match self {
            ReviewEvent::Approve => ReviewState::Approved,
            ReviewEvent::RequestChanges => ReviewState::ChangesRequested,
        }
    }
}

/// Light check rollup state (`statusCheckRollup.state`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckRollupState {
    Success,
    Failure,
    Pending,
    Expected,
    Error,
    #[default]
    None,
}

impl CheckRollupState {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckRollupState::Success => "success",
            CheckRollupState::Failure => "failure",
            CheckRollupState::Pending => "pending",
            CheckRollupState::Expected => "expected",
            CheckRollupState::Error => "error",
            CheckRollupState::None => "none",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "success" | "SUCCESS" => CheckRollupState::Success,
            "failure" | "FAILURE" => CheckRollupState::Failure,
            "pending" | "PENDING" => CheckRollupState::Pending,
            "expected" | "EXPECTED" => CheckRollupState::Expected,
            "error" | "ERROR" => CheckRollupState::Error,
            _ => CheckRollupState::None,
        }
    }

    pub fn is_failing(self) -> bool {
        matches!(self, CheckRollupState::Failure | CheckRollupState::Error)
    }

    pub fn is_pending(self) -> bool {
        matches!(self, CheckRollupState::Pending | CheckRollupState::Expected)
    }
}

/// Merge eligibility derived from GitHub's `mergeable` and `mergeStateStatus`.
/// `Unknown` never implies ready to merge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeEligibility {
    Mergeable,
    Conflicting,
    Blocked,
    #[default]
    Unknown,
}

impl MergeEligibility {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeEligibility::Mergeable => "mergeable",
            MergeEligibility::Conflicting => "conflicting",
            MergeEligibility::Blocked => "blocked",
            MergeEligibility::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "mergeable" | "CLEAN" | "HAS_HOOKS" => MergeEligibility::Mergeable,
            "conflicting" | "CONFLICTING" | "DIRTY" => MergeEligibility::Conflicting,
            // `UNSTABLE`: non-required checks fail or wait. GitHub would merge, but it is not ready.
            "blocked" | "BLOCKED" | "BEHIND" | "DRAFT" | "UNSTABLE" => MergeEligibility::Blocked,
            _ => MergeEligibility::Unknown,
        }
    }
}

/// Repository default merge method (`mergePullRequest.mergeMethod`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeMethod {
    #[default]
    Merge,
    Squash,
    Rebase,
}

impl MergeMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeMethod::Merge => "merge",
            MergeMethod::Squash => "squash",
            MergeMethod::Rebase => "rebase",
        }
    }

    pub fn graphql_str(self) -> &'static str {
        match self {
            MergeMethod::Merge => "MERGE",
            MergeMethod::Squash => "SQUASH",
            MergeMethod::Rebase => "REBASE",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "squash" | "SQUASH" => MergeMethod::Squash,
            "rebase" | "REBASE" => MergeMethod::Rebase,
            _ => MergeMethod::Merge,
        }
    }
}

/// A user or team requested to review a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestedReviewer {
    pub login: String,
    pub avatar_url: String,
    #[serde(default)]
    pub is_team: bool,
}

/// A PR as returned by GitHub Readers or mutations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemotePullRequest {
    pub node_id: String,
    pub repo: RepoRef,
    #[serde(default)]
    pub repo_id: String,
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub body: String,
    pub author: PrAuthor,
    #[serde(default)]
    pub labels: Vec<Label>,
    pub state: PrState,
    pub is_draft: bool,
    pub head_oid: String,
    #[serde(default)]
    pub head_ref_name: String,
    #[serde(default)]
    pub head_ref_id: Option<String>,
    #[serde(default)]
    pub head_repo: Option<RepoRef>,
    #[serde(default)]
    pub head_repo_id: Option<String>,
    #[serde(default)]
    pub base_ref_name: String,
    #[serde(default)]
    pub is_head_default_branch: bool,
    #[serde(default)]
    pub head_branch_deleted: bool,
    #[serde(default)]
    pub default_merge_method: MergeMethod,
    #[serde(default)]
    pub review_decision: ReviewDecision,
    #[serde(default)]
    pub requested_reviewers: Vec<RequestedReviewer>,
    #[serde(default)]
    pub check_rollup: CheckRollupState,
    #[serde(default)]
    pub merge_eligibility: MergeEligibility,
    #[serde(default)]
    pub closing_issue_ids: Vec<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub merged_at: Option<String>,
    #[serde(default)]
    pub closed_at: Option<String>,
}

/// What GitHub answers a title or body edit of a pull request (`updatePullRequest`): the two
/// texts as they are now, kept as GitHub holds them, and the PR's new `updatedAt`. The cache takes
/// them as they are, an empty body included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditedPullRequest {
    pub edited_pr_id: String,
    pub title: String,
    pub body: String,
    pub updated_at: String,
}

/// Summary of a PR for the UI store (`Snapshot` / `fetch`) and issue detail joins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestSummary {
    pub node_id: String,
    pub repo: RepoRef,
    pub repo_id: String,
    pub number: u64,
    pub title: String,
    pub author: PrAuthor,
    pub labels: Vec<Label>,
    pub state: PrState,
    pub is_draft: bool,
    pub head_oid: String,
    pub head_ref_name: String,
    pub head_ref_id: Option<String>,
    pub head_repo: Option<RepoRef>,
    pub head_repo_id: Option<String>,
    pub base_ref_name: String,
    pub is_head_default_branch: bool,
    pub head_branch_deleted: bool,
    pub default_merge_method: MergeMethod,
    pub review_decision: ReviewDecision,
    pub requested_reviewers: Vec<RequestedReviewer>,
    pub check_rollup: CheckRollupState,
    pub merge_eligibility: MergeEligibility,
    pub closing_issue_ids: Vec<String>,
    pub url: String,
    pub created_at: String,
    pub updated_at: String,
    pub merged_at: Option<String>,
    pub closed_at: Option<String>,
    /// The description, in the list's snapshot so a pull request opens with it on the first frame
    /// (ADR-0006, amendment of 2026-12-17).
    pub body: String,
    pub write: Option<ItemWrite>,
}

/// What an open PR waits for, first match wins:
/// Draft, ChecksFailed, ChangesRequested, Conflicts, ChecksRunning, NeedsReview, then by merge
/// eligibility: ReadyToMerge, Blocked, Checking. Closed and merged PRs have none.
pub fn pr_group(pr: &PullRequestSummary) -> Option<PrGroup> {
    if pr.state != PrState::Open {
        return None;
    }
    if pr.is_draft {
        return Some(PrGroup::Draft);
    }
    if pr.check_rollup.is_failing() {
        return Some(PrGroup::ChecksFailed);
    }
    if pr.review_decision == ReviewDecision::ChangesRequested {
        return Some(PrGroup::ChangesRequested);
    }
    if pr.merge_eligibility == MergeEligibility::Conflicting {
        return Some(PrGroup::Conflicts);
    }
    if pr.check_rollup.is_pending() {
        return Some(PrGroup::ChecksRunning);
    }
    // A repository that requires no review has `ReviewDecision::None`: it needs one only when
    // someone was asked and nobody approved yet.
    let review_missing = pr.review_decision == ReviewDecision::ReviewRequired
        || (pr.review_decision != ReviewDecision::Approved && !pr.requested_reviewers.is_empty());
    if review_missing {
        return Some(PrGroup::NeedsReview);
    }
    Some(match pr.merge_eligibility {
        MergeEligibility::Mergeable => PrGroup::ReadyToMerge,
        MergeEligibility::Blocked => PrGroup::Blocked,
        // Conflicting returned above; Unknown is GitHub not having computed it yet.
        MergeEligibility::Conflicting | MergeEligibility::Unknown => PrGroup::Checking,
    })
}

/// Filters for the PR list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrFilter {
    pub author_class: Option<AuthorClass>,
    pub repo: Option<RepoRef>,
    pub label: Option<String>,
    pub text: Option<String>,
}

/// Returns whether `pr` matches `filter`.
pub fn matches_pr_filter(
    pr: &PullRequestSummary,
    filter: &PrFilter,
    viewer_login: Option<&str>,
    known_agents: &[String],
) -> bool {
    if let Some(want_class) = filter.author_class
        && classify_pr_author(
            &pr.author.login,
            pr.author.is_bot,
            viewer_login,
            known_agents,
        ) != want_class
    {
        return false;
    }
    if let Some(repo) = &filter.repo
        && &pr.repo != repo
    {
        return false;
    }
    if let Some(label) = &filter.label
        && !pr.labels.iter().any(|l| l.name.eq_ignore_ascii_case(label))
    {
        return false;
    }
    if let Some(text) = &filter.text {
        let needle = text.trim().to_lowercase();
        if !needle.is_empty() {
            let haystack = format!(
                "{}#{} {} {}",
                pr.repo.full_name(),
                pr.number,
                pr.title,
                pr.author.login
            )
            .to_lowercase();
            if !needle
                .split_whitespace()
                .all(|word| haystack.contains(word))
            {
                return false;
            }
        }
    }
    true
}

/// Typed Actions job reference passed to Milestone 9 (Actions) when known.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ActionsJobRef {
    pub repo: RepoRef,
    pub run_id: u64,
    pub job_id: u64,
    pub check_suite_id: Option<u64>,
}

/// A failed step inside a GitHub Actions job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedStep {
    pub name: String,
    pub number: u32,
    pub conclusion: String,
}

/// Kind of check context on a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    CheckRun,
    StatusContext,
}

impl CheckKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckKind::CheckRun => "check_run",
            CheckKind::StatusContext => "status_context",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "status_context" => CheckKind::StatusContext,
            _ => CheckKind::CheckRun,
        }
    }
}

/// Step-level inspection state for a check context. Keeps external status, provider link,
/// and missing step information distinct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CheckStepInfo {
    /// External status or non-Actions check where Actions job steps do not exist.
    NotApplicableExternal,
    /// Actions job was inspected and failed step names were found.
    Available { failed_steps: Vec<FailedStep> },
    /// Actions job was inspected (or check failed), but no failed step name was reported.
    MissingSteps,
    /// Actions job lookup is queued or in progress.
    Pending,
    /// Actions job lookup failed; previous cached check stays readable.
    Failed { error: String },
}

/// Whether a failed check context can be retried from pard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CheckRetryCapability {
    /// GitHub Actions run: retry failed jobs once per run.
    ActionsRun { run_id: u64 },
    /// Supported check suite re-request (`POST /check-suites/{id}/rerequest`).
    CheckSuite { check_suite_id: u64 },
    /// External commit status or unsupported provider check.
    Unsupported,
}

/// Builds the stable context key for a `CheckRun` (by ID).
pub fn check_run_context_key(id: &str) -> String {
    format!("check_run:{id}")
}

/// Builds the stable context key for a `StatusContext` (by name and source/creator).
pub fn status_context_key(name: &str, source: &str) -> String {
    format!("status:{name}:{source}")
}

/// A single check context on a PR's head commit, keyed by `(repo, head_oid, context_key)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckContext {
    pub repo: RepoRef,
    pub head_oid: String,
    pub context_key: String,
    pub kind: CheckKind,
    pub name: String,
    /// Raw status (e.g. `completed`, `in_progress`, `queued`, `pending`).
    pub status: String,
    /// Normalized conclusion or state (e.g. `success`, `failure`, `cancelled`, `skipped`, `pending`).
    pub conclusion: String,
    pub details_url: Option<String>,
    /// External provider / app name (e.g. `GitHub Actions`, `Codecov`, `Vercel`).
    pub provider: String,
    pub check_run_id: Option<u64>,
    pub check_suite_id: Option<u64>,
    /// Populated when this check corresponds to a GitHub Actions job (interface for M9).
    pub actions_job: Option<ActionsJobRef>,
    pub step_info: CheckStepInfo,
    pub retry_capability: CheckRetryCapability,
    pub updated_at: String,
    /// When the check run started (ISO 8601), if GitHub said; status contexts have none.
    #[serde(default)]
    pub started_at: Option<String>,
    /// When the check run completed (ISO 8601), if it has.
    #[serde(default)]
    pub completed_at: Option<String>,
}

impl CheckContext {
    pub fn is_failed(&self) -> bool {
        matches!(
            self.conclusion.to_ascii_lowercase().as_str(),
            "failure" | "error" | "timed_out" | "startup_failure" | "action_required"
        )
    }
}

/// A review on a PR, tied to its reviewed commit OID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrReview {
    pub node_id: String,
    pub pr_id: String,
    pub author: PrAuthor,
    pub state: ReviewState,
    pub body: String,
    pub commit_oid: String,
    pub submitted_at: String,
    #[serde(default)]
    pub write: Option<ItemWrite>,
}

/// A conversation comment on a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrComment {
    pub node_id: String,
    pub database_id: u64,
    pub pr_id: String,
    pub repo: RepoRef,
    pub pr_number: u64,
    pub author_login: String,
    pub author_avatar_url: String,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub write: Option<CommentWrite>,
}

/// A timeline event on a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrTimelineEvent {
    pub node_id: String,
    pub pr_id: String,
    pub kind: String,
    pub actor_login: String,
    pub detail: String,
    pub created_at: String,
}

/// A changed file on a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrFile {
    pub pr_id: String,
    pub path: String,
    pub additions: u32,
    pub deletions: u32,
    pub status: String,
}

/// Which detail collection of a PR is being paged or inspected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrDetailCollection {
    Reviews,
    Comments,
    Timeline,
    Files,
    Checks,
}

impl PrDetailCollection {
    pub const ALL: [PrDetailCollection; 5] = [
        PrDetailCollection::Reviews,
        PrDetailCollection::Comments,
        PrDetailCollection::Timeline,
        PrDetailCollection::Files,
        PrDetailCollection::Checks,
    ];
}

/// Explicit read state per PR detail collection (shared M7–M10 contract).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CollectionLoadState {
    #[default]
    Idle,
    Loading,
    Partial {
        next_cursor: Option<String>,
    },
    Complete,
    Failed {
        error: String,
    },
}

/// On-demand demand request for a PR detail collection.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrDetailDemand {
    pub pr_id: String,
    pub collection: PrDetailCollection,
    pub cursor: Option<String>,
    /// Head OID at the time of demand, so late pages for a superseded head are discarded.
    pub expected_head_oid: String,
}

/// Full detail view of a PR assembled from `cache.db` and the write overlay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestDetail {
    pub summary: PullRequestSummary,
    pub body: String,
    pub reviews: Vec<PrReview>,
    pub comments: Vec<PrComment>,
    pub timeline: Vec<PrTimelineEvent>,
    pub files: Vec<PrFile>,
    pub checks: Vec<CheckContext>,
    pub load_states: BTreeMap<PrDetailCollection, CollectionLoadState>,
    /// The whole detail was read at the PR's current `updated_at`: opening it needs no read.
    pub fresh: bool,
}

/// Typed facts emitted by Milestone 7 for Milestone 8 (Inbox) with stable source IDs. Every
/// fact names the PR's stable repository id and its title, which the Inbox rows show; older
/// stored payloads without them read as empty. The failed step of a `CheckFailed` is read from
/// `Engine::pr_checks(repo, head_oid)` by `context_key`, since its lookup lands after the fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PrFact {
    PrOpened {
        pr_id: String,
        repo: RepoRef,
        #[serde(default)]
        repo_id: String,
        number: u64,
        author_login: String,
        title: String,
        occurred_at: String,
    },
    ReviewRequested {
        pr_id: String,
        repo: RepoRef,
        #[serde(default)]
        repo_id: String,
        number: u64,
        #[serde(default)]
        title: String,
        reviewer_login: String,
        occurred_at: String,
    },
    ReviewReceived {
        pr_id: String,
        review_id: String,
        repo: RepoRef,
        #[serde(default)]
        repo_id: String,
        number: u64,
        #[serde(default)]
        title: String,
        author_login: String,
        state: ReviewState,
        commit_oid: String,
        occurred_at: String,
    },
    CheckFailed {
        pr_id: String,
        repo: RepoRef,
        #[serde(default)]
        repo_id: String,
        number: u64,
        #[serde(default)]
        title: String,
        head_oid: String,
        context_key: String,
        check_name: String,
        actions_job: Option<ActionsJobRef>,
        occurred_at: String,
    },
}

/// Target for retrying a failed check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RetryCheckTarget {
    ActionsRun { run_id: u64 },
    CheckSuite { check_suite_id: u64 },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pr() -> PullRequestSummary {
        PullRequestSummary {
            node_id: "PR_1".into(),
            repo: RepoRef::new("kuxyy", "pard"),
            repo_id: "R_1".into(),
            number: 1,
            title: "Add PRs".into(),
            author: PrAuthor {
                login: "codex-bot".into(),
                avatar_url: String::new(),
                is_bot: true,
            },
            labels: Vec::new(),
            state: PrState::Open,
            is_draft: false,
            head_oid: "abc123".into(),
            head_ref_name: "feat/prs".into(),
            head_ref_id: Some("REF_1".into()),
            head_repo: Some(RepoRef::new("kuxyy", "pard")),
            head_repo_id: Some("R_1".into()),
            base_ref_name: "main".into(),
            is_head_default_branch: false,
            head_branch_deleted: false,
            default_merge_method: MergeMethod::Squash,
            review_decision: ReviewDecision::None,
            requested_reviewers: Vec::new(),
            check_rollup: CheckRollupState::Success,
            merge_eligibility: MergeEligibility::Unknown,
            closing_issue_ids: Vec::new(),
            url: "https://github.com/kuxyy/pard/pull/1".into(),
            created_at: "2026-12-12T10:00:00Z".into(),
            updated_at: "2026-12-12T10:00:00Z".into(),
            merged_at: None,
            closed_at: None,
            body: String::new(),
            write: None,
        }
    }

    #[test]
    fn unstable_and_unknown_merge_states_are_never_mergeable() {
        assert_eq!(
            MergeEligibility::parse("UNSTABLE"),
            MergeEligibility::Blocked
        );
        assert_eq!(
            MergeEligibility::parse("UNKNOWN"),
            MergeEligibility::Unknown
        );
        assert_eq!(
            MergeEligibility::parse("CLEAN"),
            MergeEligibility::Mergeable
        );
        assert_eq!(
            MergeEligibility::parse("HAS_HOOKS"),
            MergeEligibility::Mergeable
        );
    }

    #[test]
    fn the_agent_filter_matches_a_bot_author_that_is_not_a_known_agent() {
        let mut pr = sample_pr();
        pr.author.login = "renovate[bot]".into();
        pr.author.is_bot = true;
        let filter = PrFilter {
            author_class: Some(AuthorClass::Agent),
            ..PrFilter::default()
        };
        assert!(matches_pr_filter(&pr, &filter, Some("kuxyy"), &[]));
        let others = PrFilter {
            author_class: Some(AuthorClass::Other),
            ..PrFilter::default()
        };
        assert!(!matches_pr_filter(&pr, &others, Some("kuxyy"), &[]));
    }

    #[test]
    fn classify_author_prioritizes_viewer_then_agent_then_other() {
        let agents = vec!["codex-bot".to_string(), "kuxyy".to_string()];
        assert_eq!(
            classify_author("kuxyy", Some("kuxyy"), &agents),
            AuthorClass::Viewer
        );
        assert_eq!(
            classify_author("CODEX-BOT", Some("kuxyy"), &agents),
            AuthorClass::Agent
        );
        assert_eq!(
            classify_author("octocat", Some("kuxyy"), &agents),
            AuthorClass::Other
        );
    }

    fn group_of(edit: impl FnOnce(&mut PullRequestSummary)) -> Option<PrGroup> {
        let mut pr = sample_pr();
        edit(&mut pr);
        pr_group(&pr)
    }

    fn asked() -> Vec<RequestedReviewer> {
        vec![RequestedReviewer {
            login: "reviewer".into(),
            avatar_url: String::new(),
            is_team: false,
        }]
    }

    #[test]
    fn each_group_is_reached_by_its_own_state() {
        assert_eq!(group_of(|p| p.is_draft = true), Some(PrGroup::Draft));
        assert_eq!(
            group_of(|p| p.check_rollup = CheckRollupState::Failure),
            Some(PrGroup::ChecksFailed)
        );
        assert_eq!(
            group_of(|p| p.check_rollup = CheckRollupState::Error),
            Some(PrGroup::ChecksFailed)
        );
        assert_eq!(
            group_of(|p| p.review_decision = ReviewDecision::ChangesRequested),
            Some(PrGroup::ChangesRequested)
        );
        assert_eq!(
            group_of(|p| p.merge_eligibility = MergeEligibility::Conflicting),
            Some(PrGroup::Conflicts)
        );
        assert_eq!(
            group_of(|p| p.check_rollup = CheckRollupState::Pending),
            Some(PrGroup::ChecksRunning)
        );
        assert_eq!(
            group_of(|p| p.check_rollup = CheckRollupState::Expected),
            Some(PrGroup::ChecksRunning)
        );
        assert_eq!(
            group_of(|p| p.review_decision = ReviewDecision::ReviewRequired),
            Some(PrGroup::NeedsReview)
        );
        assert_eq!(
            group_of(|p| p.merge_eligibility = MergeEligibility::Mergeable),
            Some(PrGroup::ReadyToMerge)
        );
        assert_eq!(
            group_of(|p| p.merge_eligibility = MergeEligibility::Blocked),
            Some(PrGroup::Blocked)
        );
        assert_eq!(group_of(|_| {}), Some(PrGroup::Checking));
    }

    #[test]
    fn a_draft_wins_over_everything_else() {
        assert_eq!(
            group_of(|p| {
                p.is_draft = true;
                p.check_rollup = CheckRollupState::Failure;
                p.review_decision = ReviewDecision::ChangesRequested;
                p.merge_eligibility = MergeEligibility::Conflicting;
            }),
            Some(PrGroup::Draft)
        );
    }

    #[test]
    fn failed_checks_win_over_changes_requested_and_conflicts() {
        assert_eq!(
            group_of(|p| {
                p.check_rollup = CheckRollupState::Failure;
                p.review_decision = ReviewDecision::ChangesRequested;
                p.merge_eligibility = MergeEligibility::Conflicting;
            }),
            Some(PrGroup::ChecksFailed)
        );
    }

    #[test]
    fn changes_requested_win_over_conflicts_and_running_checks() {
        assert_eq!(
            group_of(|p| {
                p.check_rollup = CheckRollupState::Pending;
                p.review_decision = ReviewDecision::ChangesRequested;
                p.merge_eligibility = MergeEligibility::Conflicting;
            }),
            Some(PrGroup::ChangesRequested)
        );
        assert_eq!(
            group_of(|p| {
                p.check_rollup = CheckRollupState::Pending;
                p.review_decision = ReviewDecision::ChangesRequested;
            }),
            Some(PrGroup::ChangesRequested)
        );
    }

    #[test]
    fn conflicts_win_over_running_checks_and_a_missing_review() {
        assert_eq!(
            group_of(|p| {
                p.check_rollup = CheckRollupState::Pending;
                p.review_decision = ReviewDecision::ReviewRequired;
                p.merge_eligibility = MergeEligibility::Conflicting;
            }),
            Some(PrGroup::Conflicts)
        );
    }

    #[test]
    fn approved_with_running_checks_shows_the_checks() {
        assert_eq!(
            group_of(|p| {
                p.review_decision = ReviewDecision::Approved;
                p.check_rollup = CheckRollupState::Pending;
                p.merge_eligibility = MergeEligibility::Mergeable;
            }),
            Some(PrGroup::ChecksRunning)
        );
    }

    #[test]
    fn running_checks_win_over_a_missing_review() {
        assert_eq!(
            group_of(|p| {
                p.review_decision = ReviewDecision::ReviewRequired;
                p.check_rollup = CheckRollupState::Pending;
            }),
            Some(PrGroup::ChecksRunning)
        );
    }

    #[test]
    fn approved_but_blocked_is_blocked_not_ready() {
        assert_eq!(
            group_of(|p| {
                p.review_decision = ReviewDecision::Approved;
                p.merge_eligibility = MergeEligibility::Blocked;
            }),
            Some(PrGroup::Blocked)
        );
    }

    #[test]
    fn a_required_review_that_is_missing_needs_review_even_when_mergeable() {
        assert_eq!(
            group_of(|p| {
                p.review_decision = ReviewDecision::ReviewRequired;
                p.merge_eligibility = MergeEligibility::Mergeable;
            }),
            Some(PrGroup::NeedsReview)
        );
    }

    #[test]
    fn a_repository_that_requires_no_review_needs_one_only_when_someone_was_asked() {
        // No required review and nobody asked: ready, never "Needs review".
        assert_eq!(
            group_of(|p| {
                p.review_decision = ReviewDecision::None;
                p.merge_eligibility = MergeEligibility::Mergeable;
            }),
            Some(PrGroup::ReadyToMerge)
        );
        // Someone was asked and nobody approved yet.
        assert_eq!(
            group_of(|p| {
                p.review_decision = ReviewDecision::None;
                p.requested_reviewers = asked();
                p.merge_eligibility = MergeEligibility::Mergeable;
            }),
            Some(PrGroup::NeedsReview)
        );
        // The same once approved.
        assert_eq!(
            group_of(|p| {
                p.review_decision = ReviewDecision::Approved;
                p.requested_reviewers = asked();
                p.merge_eligibility = MergeEligibility::Mergeable;
            }),
            Some(PrGroup::ReadyToMerge)
        );
    }

    #[test]
    fn no_checks_at_all_is_not_running() {
        assert_eq!(
            group_of(|p| {
                p.check_rollup = CheckRollupState::None;
                p.merge_eligibility = MergeEligibility::Mergeable;
            }),
            Some(PrGroup::ReadyToMerge)
        );
    }

    #[test]
    fn unknown_eligibility_never_reads_as_ready() {
        assert_eq!(
            group_of(|p| {
                p.review_decision = ReviewDecision::Approved;
                p.merge_eligibility = MergeEligibility::Unknown;
            }),
            Some(PrGroup::Checking)
        );
    }

    #[test]
    fn closed_and_merged_pull_requests_have_no_group() {
        assert_eq!(group_of(|p| p.state = PrState::Merged), None);
        assert_eq!(group_of(|p| p.state = PrState::Closed), None);
    }
}
