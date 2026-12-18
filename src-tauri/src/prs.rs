//! Tauri IPC views and commands for Milestone 7 (PRs and checks).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};

use crate::comments::CommentWriteView;
use crate::{App, ItemWriteView, LabelView, emit_changed};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PrAuthorView {
    pub login: String,
    pub avatar_url: String,
    pub is_bot: bool,
}

impl From<engine::prs::PrAuthor> for PrAuthorView {
    fn from(a: engine::prs::PrAuthor) -> Self {
        Self {
            login: a.login,
            avatar_url: a.avatar_url,
            is_bot: a.is_bot,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct RequestedReviewerView {
    pub login: String,
    pub avatar_url: String,
    pub is_team: bool,
}

impl From<engine::prs::RequestedReviewer> for RequestedReviewerView {
    fn from(r: engine::prs::RequestedReviewer) -> Self {
        Self {
            login: r.login,
            avatar_url: r.avatar_url,
            is_team: r.is_team,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum MergeMethodView {
    Merge,
    Squash,
    Rebase,
}

impl MergeMethodView {
    pub(crate) fn from_engine(m: engine::prs::MergeMethod) -> Self {
        match m {
            engine::prs::MergeMethod::Merge => Self::Merge,
            engine::prs::MergeMethod::Squash => Self::Squash,
            engine::prs::MergeMethod::Rebase => Self::Rebase,
        }
    }

    pub(crate) fn to_engine(self) -> engine::prs::MergeMethod {
        match self {
            Self::Merge => engine::prs::MergeMethod::Merge,
            Self::Squash => engine::prs::MergeMethod::Squash,
            Self::Rebase => engine::prs::MergeMethod::Rebase,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum ReviewEventView {
    Approve,
    RequestChanges,
}

impl ReviewEventView {
    fn to_engine(self) -> engine::prs::ReviewEvent {
        match self {
            Self::Approve => engine::prs::ReviewEvent::Approve,
            Self::RequestChanges => engine::prs::ReviewEvent::RequestChanges,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum PrDetailCollectionView {
    Reviews,
    Comments,
    Timeline,
    Files,
    Checks,
}

impl PrDetailCollectionView {
    fn to_engine(self) -> engine::prs::PrDetailCollection {
        match self {
            Self::Reviews => engine::prs::PrDetailCollection::Reviews,
            Self::Comments => engine::prs::PrDetailCollection::Comments,
            Self::Timeline => engine::prs::PrDetailCollection::Timeline,
            Self::Files => engine::prs::PrDetailCollection::Files,
            Self::Checks => engine::prs::PrDetailCollection::Checks,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind")]
pub enum RetryCheckTargetView {
    /// `run_id` in decimal: Actions ids are past `u32::MAX` and JavaScript numbers lose them.
    ActionsRun {
        run_id: String,
    },
    CheckSuite {
        check_suite_id: String,
    },
}

/// A GitHub id the UI sent back, in decimal. GitHub's ids fit in SQLite's signed 64-bit
/// integers; a larger one would collide with every other oversized id in the cache, so it is
/// refused here (as `actions::parse_u64` does).
fn parse_id(id: &str) -> Result<u64, String> {
    id.parse::<u64>()
        .ok()
        .filter(|n| i64::try_from(*n).is_ok())
        .ok_or_else(|| format!("invalid GitHub id: {id} (must be a decimal number up to 2^63-1)"))
}

impl RetryCheckTargetView {
    fn to_engine(&self) -> Result<engine::prs::RetryCheckTarget, String> {
        Ok(match self {
            Self::ActionsRun { run_id } => engine::prs::RetryCheckTarget::ActionsRun {
                run_id: parse_id(run_id)?,
            },
            Self::CheckSuite { check_suite_id } => engine::prs::RetryCheckTarget::CheckSuite {
                check_suite_id: parse_id(check_suite_id)?,
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PullRequestSummaryView {
    pub node_id: String,
    pub repo: String,
    pub repo_id: String,
    pub number: u32,
    pub title: String,
    pub author: PrAuthorView,
    pub labels: Vec<LabelView>,
    pub state: String,
    pub is_draft: bool,
    pub head_oid: String,
    pub head_ref_name: String,
    pub head_ref_id: Option<String>,
    pub head_repo: Option<String>,
    pub head_repo_id: Option<String>,
    pub base_ref_name: String,
    pub is_head_default_branch: bool,
    pub head_branch_deleted: bool,
    pub default_merge_method: MergeMethodView,
    pub review_decision: String,
    pub requested_reviewers: Vec<RequestedReviewerView>,
    pub check_rollup: String,
    pub merge_eligibility: String,
    /// The open group, by the engine's first-match order; `None` once closed or merged.
    pub group: Option<PrGroupView>,
    pub closing_issue_ids: Vec<String>,
    pub url: String,
    pub created_at: String,
    pub updated_at: String,
    pub merged_at: Option<String>,
    pub closed_at: Option<String>,
    /// The description: with the list, so a pull request opens with it on the first frame.
    pub body: String,
    pub write: Option<ItemWriteView>,
}

/// The PR list's groups, in the order the list shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum PrGroupView {
    ReadyToMerge,
    ChecksFailed,
    ChangesRequested,
    Conflicts,
    NeedsReview,
    Blocked,
    ChecksRunning,
    Checking,
    Draft,
}

impl PrGroupView {
    fn from_engine(group: engine::prs::PrGroup) -> Self {
        match group {
            engine::prs::PrGroup::ReadyToMerge => Self::ReadyToMerge,
            engine::prs::PrGroup::ChecksFailed => Self::ChecksFailed,
            engine::prs::PrGroup::ChangesRequested => Self::ChangesRequested,
            engine::prs::PrGroup::Conflicts => Self::Conflicts,
            engine::prs::PrGroup::NeedsReview => Self::NeedsReview,
            engine::prs::PrGroup::Blocked => Self::Blocked,
            engine::prs::PrGroup::ChecksRunning => Self::ChecksRunning,
            engine::prs::PrGroup::Checking => Self::Checking,
            engine::prs::PrGroup::Draft => Self::Draft,
        }
    }
}

impl PullRequestSummaryView {
    pub(crate) fn from_engine(pr: engine::prs::PullRequestSummary) -> Self {
        let group = engine::prs::pr_group(&pr).map(PrGroupView::from_engine);
        Self {
            group,
            node_id: pr.node_id,
            repo: pr.repo.full_name(),
            repo_id: pr.repo_id,
            number: u32::try_from(pr.number).unwrap_or(u32::MAX),
            title: pr.title,
            author: pr.author.into(),
            labels: pr
                .labels
                .into_iter()
                .map(|l| LabelView {
                    name: l.name,
                    color: l.color,
                })
                .collect(),
            state: pr.state.as_str().to_string(),
            is_draft: pr.is_draft,
            head_oid: pr.head_oid,
            head_ref_name: pr.head_ref_name,
            head_ref_id: pr.head_ref_id,
            head_repo: pr.head_repo.map(|r| r.full_name()),
            head_repo_id: pr.head_repo_id,
            base_ref_name: pr.base_ref_name,
            is_head_default_branch: pr.is_head_default_branch,
            head_branch_deleted: pr.head_branch_deleted,
            default_merge_method: MergeMethodView::from_engine(pr.default_merge_method),
            review_decision: pr.review_decision.as_str().to_string(),
            requested_reviewers: pr.requested_reviewers.into_iter().map(Into::into).collect(),
            check_rollup: pr.check_rollup.as_str().to_string(),
            merge_eligibility: pr.merge_eligibility.as_str().to_string(),
            closing_issue_ids: pr.closing_issue_ids,
            url: pr.url,
            created_at: pr.created_at,
            updated_at: pr.updated_at,
            merged_at: pr.merged_at,
            closed_at: pr.closed_at,
            body: pr.body,
            write: pr.write.map(ItemWriteView::from_engine),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ActionsJobRefView {
    pub repo: String,
    /// Ids in decimal: Actions ids are past `u32::MAX` and JavaScript numbers lose them.
    pub run_id: String,
    pub job_id: String,
    pub check_suite_id: Option<String>,
}

impl From<engine::prs::ActionsJobRef> for ActionsJobRefView {
    fn from(j: engine::prs::ActionsJobRef) -> Self {
        Self {
            repo: j.repo.full_name(),
            run_id: j.run_id.to_string(),
            job_id: j.job_id.to_string(),
            check_suite_id: j.check_suite_id.map(|v| v.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FailedStepView {
    pub name: String,
    pub number: u32,
    pub conclusion: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind")]
pub enum CheckStepInfoView {
    NotApplicableExternal,
    Available { failed_steps: Vec<FailedStepView> },
    MissingSteps,
    Pending,
    Failed { error: String },
}

impl From<engine::prs::CheckStepInfo> for CheckStepInfoView {
    fn from(s: engine::prs::CheckStepInfo) -> Self {
        match s {
            engine::prs::CheckStepInfo::NotApplicableExternal => Self::NotApplicableExternal,
            engine::prs::CheckStepInfo::Available { failed_steps } => Self::Available {
                failed_steps: failed_steps
                    .into_iter()
                    .map(|f| FailedStepView {
                        name: f.name,
                        number: f.number,
                        conclusion: f.conclusion,
                    })
                    .collect(),
            },
            engine::prs::CheckStepInfo::MissingSteps => Self::MissingSteps,
            engine::prs::CheckStepInfo::Pending => Self::Pending,
            engine::prs::CheckStepInfo::Failed { error } => Self::Failed { error },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind")]
pub enum CheckRetryCapabilityView {
    ActionsRun { run_id: String },
    CheckSuite { check_suite_id: String },
    Unsupported,
}

impl From<engine::prs::CheckRetryCapability> for CheckRetryCapabilityView {
    fn from(c: engine::prs::CheckRetryCapability) -> Self {
        match c {
            engine::prs::CheckRetryCapability::ActionsRun { run_id } => Self::ActionsRun {
                run_id: run_id.to_string(),
            },
            engine::prs::CheckRetryCapability::CheckSuite { check_suite_id } => Self::CheckSuite {
                check_suite_id: check_suite_id.to_string(),
            },
            engine::prs::CheckRetryCapability::Unsupported => Self::Unsupported,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CheckContextView {
    pub repo: String,
    pub head_oid: String,
    pub context_key: String,
    pub kind: String,
    pub name: String,
    pub status: String,
    pub conclusion: String,
    pub details_url: Option<String>,
    pub provider: String,
    pub actions_job: Option<ActionsJobRefView>,
    pub step_info: CheckStepInfoView,
    pub retry_capability: CheckRetryCapabilityView,
    pub updated_at: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}

impl From<engine::prs::CheckContext> for CheckContextView {
    fn from(c: engine::prs::CheckContext) -> Self {
        Self {
            repo: c.repo.full_name(),
            head_oid: c.head_oid,
            context_key: c.context_key,
            kind: c.kind.as_str().to_string(),
            name: c.name,
            status: c.status,
            conclusion: c.conclusion,
            details_url: c.details_url,
            provider: c.provider,
            actions_job: c.actions_job.map(Into::into),
            step_info: c.step_info.into(),
            retry_capability: c.retry_capability.into(),
            updated_at: c.updated_at,
            started_at: c.started_at,
            completed_at: c.completed_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PrReviewView {
    pub node_id: String,
    pub pr_id: String,
    pub author: PrAuthorView,
    pub state: String,
    pub body: String,
    pub commit_oid: String,
    pub submitted_at: String,
    pub write: Option<ItemWriteView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PrCommentView {
    pub node_id: String,
    pub pr_id: String,
    pub repo: String,
    pub pr_number: u32,
    pub author_login: String,
    pub author_avatar_url: String,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
    pub write: Option<CommentWriteView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PrTimelineEventView {
    pub node_id: String,
    pub kind: String,
    pub actor_login: String,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PrFileView {
    pub path: String,
    pub additions: u32,
    pub deletions: u32,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "state")]
pub enum CollectionLoadStateView {
    Idle,
    Loading,
    Partial { next_cursor: Option<String> },
    Complete,
    Failed { error: String },
}

impl From<engine::prs::CollectionLoadState> for CollectionLoadStateView {
    fn from(s: engine::prs::CollectionLoadState) -> Self {
        match s {
            engine::prs::CollectionLoadState::Idle => Self::Idle,
            engine::prs::CollectionLoadState::Loading => Self::Loading,
            engine::prs::CollectionLoadState::Partial { next_cursor } => {
                Self::Partial { next_cursor }
            }
            engine::prs::CollectionLoadState::Complete => Self::Complete,
            engine::prs::CollectionLoadState::Failed { error } => Self::Failed { error },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PullRequestDetailView {
    pub summary: PullRequestSummaryView,
    pub body: String,
    pub reviews: Vec<PrReviewView>,
    pub comments: Vec<PrCommentView>,
    pub timeline: Vec<PrTimelineEventView>,
    pub files: Vec<PrFileView>,
    pub checks: Vec<CheckContextView>,
    pub load_states: BTreeMap<String, CollectionLoadStateView>,
    /// Read whole at the PR's current `updated_at`: opening it asks for nothing.
    pub fresh: bool,
}

impl PullRequestDetailView {
    fn from_engine(d: engine::prs::PullRequestDetail) -> Self {
        Self {
            summary: PullRequestSummaryView::from_engine(d.summary),
            body: d.body,
            reviews: d
                .reviews
                .into_iter()
                .map(|r| PrReviewView {
                    node_id: r.node_id,
                    pr_id: r.pr_id,
                    author: r.author.into(),
                    state: r.state.as_str().to_string(),
                    body: r.body,
                    commit_oid: r.commit_oid,
                    submitted_at: r.submitted_at,
                    write: r.write.map(ItemWriteView::from_engine),
                })
                .collect(),
            comments: d
                .comments
                .into_iter()
                .map(|c| PrCommentView {
                    node_id: c.node_id,
                    pr_id: c.pr_id,
                    repo: c.repo.full_name(),
                    pr_number: u32::try_from(c.pr_number).unwrap_or(u32::MAX),
                    author_login: c.author_login,
                    author_avatar_url: c.author_avatar_url,
                    body: c.body,
                    created_at: c.created_at,
                    updated_at: c.updated_at,
                    write: c.write.map(CommentWriteView::from_engine),
                })
                .collect(),
            timeline: d
                .timeline
                .into_iter()
                .map(|t| PrTimelineEventView {
                    node_id: t.node_id,
                    kind: t.kind,
                    actor_login: t.actor_login,
                    detail: t.detail,
                    created_at: t.created_at,
                })
                .collect(),
            files: d
                .files
                .into_iter()
                .map(|f| PrFileView {
                    path: f.path,
                    additions: f.additions,
                    deletions: f.deletions,
                    status: f.status,
                })
                .collect(),
            checks: d.checks.into_iter().map(Into::into).collect(),
            load_states: d
                .load_states
                .into_iter()
                .map(|(k, v)| {
                    let key = match k {
                        engine::prs::PrDetailCollection::Reviews => "reviews",
                        engine::prs::PrDetailCollection::Comments => "comments",
                        engine::prs::PrDetailCollection::Timeline => "timeline",
                        engine::prs::PrDetailCollection::Files => "files",
                        engine::prs::PrDetailCollection::Checks => "checks",
                    };
                    (key.to_string(), v.into())
                })
                .collect(),
            fresh: d.fresh,
        }
    }
}

#[tauri::command]
pub(crate) async fn pr_detail(
    state: State<'_, App>,
    pr_id: String,
) -> Result<Option<PullRequestDetailView>, String> {
    state
        .engine
        .pr_detail(&pr_id)
        .await
        .map(|opt| opt.map(PullRequestDetailView::from_engine))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn request_pr_detail(
    state: State<'_, App>,
    pr_id: String,
    collection: PrDetailCollectionView,
    cursor: Option<String>,
) -> Result<(), String> {
    state
        .engine
        .request_pr_detail(pr_id, collection.to_engine(), cursor)
        .await
        .map_err(|e| e.to_string())?;
    state.demand_wake.notify_one();
    Ok(())
}

/// Asks for the whole detail of a PR in one read, unless it is already fresh (`force` reads it
/// anyway). Served at once by the demand loop, not behind a cycle of `advance`.
#[tauri::command]
pub(crate) async fn request_pr_detail_all(
    state: State<'_, App>,
    pr_id: String,
    force: bool,
) -> Result<(), String> {
    state
        .engine
        .request_pr_detail_all(pr_id, force)
        .await
        .map_err(|e| e.to_string())?;
    state.demand_wake.notify_one();
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_visible_prs(
    state: State<'_, App>,
    pr_ids: Vec<String>,
) -> Result<(), String> {
    state.engine.set_visible_prs(pr_ids).await;
    // Newly visible PRs get their head checks on the short interval: let `advance` see them now.
    state.wake.notify_one();
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_known_agents(
    state: State<'_, App>,
    agents: Vec<String>,
) -> Result<(), String> {
    state.engine.set_known_agents(agents).await;
    // Pending PR facts and head-check targets depend on the agents: re-evaluate them now.
    state.wake.notify_one();
    Ok(())
}

#[tauri::command]
pub(crate) async fn pr_checks(
    state: State<'_, App>,
    repo: String,
    head_oid: String,
) -> Result<Vec<CheckContextView>, String> {
    let (owner, name) = repo
        .split_once('/')
        .ok_or_else(|| format!("invalid repo: {repo}"))?;
    let repo_ref = engine::model::RepoRef::new(owner, name);
    state
        .engine
        .pr_checks(&repo_ref, &head_oid)
        .map(|list| list.into_iter().map(Into::into).collect())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn pr_comment_draft(
    state: State<'_, App>,
    pr_id: String,
) -> Result<String, String> {
    state
        .engine
        .pr_comment_draft(&pr_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn set_pr_comment_draft(
    state: State<'_, App>,
    pr_id: String,
    body: String,
) -> Result<(), String> {
    state
        .engine
        .set_pr_comment_draft(&pr_id, body)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn pr_review_draft(
    state: State<'_, App>,
    pr_id: String,
) -> Result<String, String> {
    state
        .engine
        .pr_review_draft(&pr_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn set_pr_review_draft(
    state: State<'_, App>,
    pr_id: String,
    body: String,
) -> Result<(), String> {
    state
        .engine
        .set_pr_review_draft(&pr_id, body)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn post_pr_comment(
    app: AppHandle,
    state: State<'_, App>,
    pr_id: String,
    local_id: String,
    body: String,
) -> Result<(), String> {
    state.engine.viewer().await.map_err(|e| e.to_string())?;
    let changed = state
        .engine
        .execute(engine::Action::PostPrComment {
            pr_id,
            local_id,
            body,
        })
        .map_err(|e| e.to_string())?;
    if !changed.is_empty() {
        emit_changed(&app, &changed);
        state.wake.notify_one();
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn submit_pr_review(
    app: AppHandle,
    state: State<'_, App>,
    pr_id: String,
    local_id: String,
    head_oid: String,
    event: ReviewEventView,
    body: String,
) -> Result<(), String> {
    state.engine.viewer().await.map_err(|e| e.to_string())?;
    let changed = state
        .engine
        .execute(engine::Action::SubmitPrReview {
            pr_id,
            local_id,
            head_oid,
            event: event.to_engine(),
            body,
        })
        .map_err(|e| e.to_string())?;
    if !changed.is_empty() {
        emit_changed(&app, &changed);
        state.wake.notify_one();
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_pr_draft(
    app: AppHandle,
    state: State<'_, App>,
    pr_id: String,
    is_draft: bool,
) -> Result<bool, String> {
    let changed = state
        .engine
        .execute(engine::Action::SetPrDraft { pr_id, is_draft })
        .map_err(|e| e.to_string())?;
    if changed.is_empty() {
        return Ok(false);
    }
    emit_changed(&app, &changed);
    state.wake.notify_one();
    Ok(true)
}

/// Changes a pull request's title, body or both (`null` leaves one as it is). Like
/// `set_pr_draft`: never waits on GitHub, and answers whether a change was queued.
#[tauri::command]
pub(crate) async fn edit_pr(
    app: AppHandle,
    state: State<'_, App>,
    pr_id: String,
    title: Option<String>,
    body: Option<String>,
) -> Result<bool, String> {
    let changed = state
        .engine
        .execute(engine::Action::EditPr { pr_id, title, body })
        .map_err(|e| e.to_string())?;
    if changed.is_empty() {
        return Ok(false);
    }
    emit_changed(&app, &changed);
    state.wake.notify_one();
    Ok(true)
}

#[tauri::command]
pub(crate) async fn retry_failed_check(
    app: AppHandle,
    state: State<'_, App>,
    pr_id: String,
    head_oid: String,
    target: RetryCheckTargetView,
) -> Result<bool, String> {
    let changed = state
        .engine
        .execute(engine::Action::RetryFailedCheck {
            pr_id,
            head_oid,
            target: target.to_engine()?,
        })
        .map_err(|e| e.to_string())?;
    if changed.is_empty() {
        return Ok(false);
    }
    emit_changed(&app, &changed);
    state.wake.notify_one();
    Ok(true)
}

#[tauri::command]
pub(crate) async fn merge_pr(
    app: AppHandle,
    state: State<'_, App>,
    pr_id: String,
    expected_head_oid: String,
    method: Option<MergeMethodView>,
) -> Result<bool, String> {
    let changed = state
        .engine
        .execute(engine::Action::MergePr {
            pr_id,
            expected_head_oid,
            method: method.map(MergeMethodView::to_engine),
        })
        .map_err(|e| e.to_string())?;
    if changed.is_empty() {
        return Ok(false);
    }
    emit_changed(&app, &changed);
    state.wake.notify_one();
    Ok(true)
}

#[tauri::command]
pub(crate) async fn delete_pr_branch(
    app: AppHandle,
    state: State<'_, App>,
    pr_id: String,
    head_repo: String,
    head_ref_id: String,
    head_ref_name: String,
    expected_head_oid: String,
) -> Result<bool, String> {
    let (owner, name) = head_repo
        .split_once('/')
        .ok_or_else(|| format!("invalid head_repo: {head_repo}"))?;
    let changed = state
        .engine
        .execute(engine::Action::DeletePrBranch {
            pr_id,
            head_repo: engine::model::RepoRef::new(owner, name),
            head_ref_id,
            head_ref_name,
            expected_head_oid,
        })
        .map_err(|e| e.to_string())?;
    if changed.is_empty() {
        return Ok(false);
    }
    emit_changed(&app, &changed);
    state.wake.notify_one();
    Ok(true)
}

/// Requests a review from one GitHub user on an open pull request. `false` when nothing was
/// queued (already requested).
#[tauri::command]
pub(crate) async fn request_pr_reviewer(
    app: AppHandle,
    state: State<'_, App>,
    pr_id: String,
    reviewer_login: String,
) -> Result<bool, String> {
    let changed = state
        .engine
        .execute(engine::Action::RequestPrReviewer {
            pr_id,
            reviewer_login,
        })
        .map_err(|e| e.to_string())?;
    if changed.is_empty() {
        return Ok(false);
    }
    emit_changed(&app, &changed);
    state.wake.notify_one();
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_group_reaches_the_ui_under_its_own_name() {
        use engine::prs::PrGroup as G;
        let all = [
            (G::ReadyToMerge, PrGroupView::ReadyToMerge),
            (G::ChecksFailed, PrGroupView::ChecksFailed),
            (G::ChangesRequested, PrGroupView::ChangesRequested),
            (G::Conflicts, PrGroupView::Conflicts),
            (G::NeedsReview, PrGroupView::NeedsReview),
            (G::Blocked, PrGroupView::Blocked),
            (G::ChecksRunning, PrGroupView::ChecksRunning),
            (G::Checking, PrGroupView::Checking),
            (G::Draft, PrGroupView::Draft),
        ];
        for (engine_group, view) in all {
            assert_eq!(PrGroupView::from_engine(engine_group), view);
        }
    }

    #[test]
    fn an_id_past_i64_max_is_refused_with_a_clear_message() {
        assert_eq!(parse_id("9223372036854775807"), Ok(i64::MAX as u64));
        let err = parse_id("9223372036854775808").unwrap_err();
        assert!(err.contains("9223372036854775808"), "{err}");
        assert!(parse_id("not-a-number").is_err());
        let target = RetryCheckTargetView::CheckSuite {
            check_suite_id: u64::MAX.to_string(),
        };
        assert!(target.to_engine().is_err());
    }

    /// GitHub Actions run, job and check suite ids are already past `u32::MAX`: a retry built
    /// from what the UI was shown must reach the same run.
    #[test]
    fn actions_ids_past_u32_cross_the_ipc_unchanged() {
        let run_id: u64 = 20_123_456_789;
        let job_id: u64 = 57_000_000_001;
        let view = ActionsJobRefView::from(engine::prs::ActionsJobRef {
            repo: engine::model::RepoRef::new("kuxyy", "pard"),
            run_id,
            job_id,
            check_suite_id: Some(48_000_000_002),
        });
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["run_id"], "20123456789");
        assert_eq!(json["job_id"], "57000000001");
        assert_eq!(json["check_suite_id"], "48000000002");

        let shown = CheckRetryCapabilityView::from(engine::prs::CheckRetryCapability::ActionsRun {
            run_id,
        });
        let sent: RetryCheckTargetView =
            serde_json::from_value(serde_json::to_value(&shown).unwrap()).unwrap();
        assert_eq!(
            sent.to_engine(),
            Ok(engine::prs::RetryCheckTarget::ActionsRun { run_id })
        );
    }
}
