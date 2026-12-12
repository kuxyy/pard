//! Releases IPC commands, views and events (Milestone 10).
//!
//! No business rules or SQL here: every decision lives in `crates/engine`.

use engine::model::RepoRef;
use engine::releases::{
    CandidateKind, ComparisonCoverage, ComparisonKey, ComparisonRequest, DemandStatus,
    GeneratedNotes, IncludedIssue, IncludedPr, LocalReleaseDraft, MilestoneCandidate, NotesRequest,
    Release, ReleaseCommit, ReleaseComparison, ReleaseConflict, ReleaseNotesState,
    ReleaseTransition, ReleaseWrite, RepoMilestone, Tag,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::{App, queued};

fn parse_repo(full: &str) -> Result<RepoRef, String> {
    let (owner, name) = full
        .split_once('/')
        .filter(|(o, n)| !o.is_empty() && !n.is_empty())
        .ok_or_else(|| format!("expected owner/name, got {full}"))?;
    Ok(RepoRef::new(owner, name))
}

/// Conflicting remote edit on a draft release, carrying both versions for resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ReleaseConflictView {
    pub fields: Vec<String>,
    pub remote_tag_name: String,
    pub remote_target_commitish: String,
    pub remote_name: String,
    pub remote_body: String,
    pub remote_prerelease: bool,
    pub remote_updated_at: String,
    pub local_tag_name: String,
    pub local_target_commitish: String,
    pub local_name: String,
    pub local_body: String,
    pub local_prerelease: bool,
}

impl From<ReleaseConflict> for ReleaseConflictView {
    fn from(c: ReleaseConflict) -> Self {
        Self {
            fields: c.fields,
            remote_tag_name: c.remote_tag_name,
            remote_target_commitish: c.remote_target_commitish,
            remote_name: c.remote_name,
            remote_body: c.remote_body,
            remote_prerelease: c.remote_prerelease,
            remote_updated_at: c.remote_updated_at,
            local_tag_name: c.local_tag_name,
            local_target_commitish: c.local_target_commitish,
            local_name: c.local_name,
            local_body: c.local_body,
            local_prerelease: c.local_prerelease,
        }
    }
}

/// Where the latest write to a release draft stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "state")]
pub enum ReleaseWriteView {
    Pending,
    Publishing,
    Retrying { error: String },
    Unconfirmed { reason: String },
    Rejected { reason: String },
    Conflict(Box<ReleaseConflictView>),
}

impl From<ReleaseWrite> for ReleaseWriteView {
    fn from(w: ReleaseWrite) -> Self {
        match w {
            ReleaseWrite::Pending => Self::Pending,
            ReleaseWrite::Publishing => Self::Publishing,
            ReleaseWrite::Retrying { error } => Self::Retrying { error },
            ReleaseWrite::Unconfirmed { reason } => Self::Unconfirmed { reason },
            ReleaseWrite::Rejected { reason } => Self::Rejected { reason },
            ReleaseWrite::Conflict(c) => Self::Conflict(Box::new((*c).into())),
        }
    }
}

/// A GitHub release (draft or published) in the UI's store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ReleaseView {
    pub node_id: String,
    pub database_id: String,
    pub repo: String,
    pub tag_name: String,
    pub target_commitish: String,
    pub name: String,
    pub body: String,
    pub draft: bool,
    pub prerelease: bool,
    pub author_login: String,
    pub author_avatar_url: String,
    pub created_at: String,
    pub published_at: Option<String>,
    pub updated_at: String,
    pub html_url: String,
    pub write: Option<ReleaseWriteView>,
}

impl From<Release> for ReleaseView {
    fn from(r: Release) -> Self {
        Self {
            node_id: r.node_id,
            database_id: r.database_id.to_string(),
            repo: r.repo.full_name(),
            tag_name: r.tag_name,
            target_commitish: r.target_commitish,
            name: r.name,
            body: r.body,
            draft: r.draft,
            prerelease: r.prerelease,
            author_login: r.author_login,
            author_avatar_url: r.author_avatar_url,
            created_at: r.created_at,
            published_at: r.published_at,
            updated_at: r.updated_at,
            html_url: r.html_url,
            write: r.write.map(ReleaseWriteView::from),
        }
    }
}

/// A git tag resolved to its commit OID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TagView {
    pub key: String,
    pub repo: String,
    pub name: String,
    pub commit_oid: String,
}

impl From<Tag> for TagView {
    fn from(t: Tag) -> Self {
        let key = t.key();
        Self {
            key,
            repo: t.repo.full_name(),
            name: t.name,
            commit_oid: t.commit_oid,
        }
    }
}

/// A repository milestone, used as a starting path for drafting a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct RepoMilestoneView {
    pub node_id: String,
    pub repo: String,
    pub number: u32,
    pub title: String,
    pub description: String,
    pub state: String,
    pub due_on: Option<String>,
    pub open_issues: u32,
    pub closed_issues: u32,
    pub updated_at: String,
}

impl From<RepoMilestone> for RepoMilestoneView {
    fn from(m: RepoMilestone) -> Self {
        Self {
            node_id: m.node_id,
            repo: m.repo.full_name(),
            number: u32::try_from(m.number).unwrap_or(u32::MAX),
            title: m.title,
            description: m.description,
            state: m.state,
            due_on: m.due_on,
            open_issues: m.open_issues,
            closed_issues: m.closed_issues,
            updated_at: m.updated_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ReleaseCommitView {
    pub oid: String,
    pub headline: String,
    pub author_login: String,
    pub committed_at: String,
}

impl From<ReleaseCommit> for ReleaseCommitView {
    fn from(c: ReleaseCommit) -> Self {
        Self {
            oid: c.oid,
            headline: c.headline,
            author_login: c.author_login,
            committed_at: c.committed_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct IncludedPrView {
    pub node_id: String,
    pub number: u32,
    pub title: String,
    pub author_login: String,
    pub merged_at: String,
    pub html_url: String,
}

impl From<IncludedPr> for IncludedPrView {
    fn from(p: IncludedPr) -> Self {
        Self {
            node_id: p.node_id,
            number: u32::try_from(p.number).unwrap_or(u32::MAX),
            title: p.title,
            author_login: p.author_login,
            merged_at: p.merged_at,
            html_url: p.html_url,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct IncludedIssueView {
    pub node_id: String,
    pub number: u32,
    pub title: String,
    pub state: String,
    pub html_url: String,
}

impl From<IncludedIssue> for IncludedIssueView {
    fn from(i: IncludedIssue) -> Self {
        Self {
            node_id: i.node_id,
            number: u32::try_from(i.number).unwrap_or(u32::MAX),
            title: i.title,
            state: i.state,
            html_url: i.html_url,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MilestoneCandidateView {
    pub node_id: String,
    pub number: u32,
    pub title: String,
    pub kind: String,
    pub state: String,
    pub merged: bool,
    pub html_url: String,
}

impl From<MilestoneCandidate> for MilestoneCandidateView {
    fn from(c: MilestoneCandidate) -> Self {
        Self {
            node_id: c.node_id,
            number: u32::try_from(c.number).unwrap_or(u32::MAX),
            title: c.title,
            kind: match c.kind {
                CandidateKind::Issue => "issue".to_string(),
                CandidateKind::PullRequest => "pull_request".to_string(),
            },
            state: c.state,
            merged: c.merged,
            html_url: c.html_url,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind")]
pub enum ComparisonCoverageView {
    Complete,
    Incomplete { reasons: Vec<String> },
}

impl From<ComparisonCoverage> for ComparisonCoverageView {
    fn from(c: ComparisonCoverage) -> Self {
        match c {
            ComparisonCoverage::Complete => Self::Complete,
            ComparisonCoverage::Incomplete { reasons } => Self::Incomplete { reasons },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "state")]
pub enum DemandStatusView {
    Loading,
    Partial,
    Complete,
    Failed { error: String },
}

impl From<DemandStatus> for DemandStatusView {
    fn from(s: DemandStatus) -> Self {
        match s {
            DemandStatus::Loading => Self::Loading,
            DemandStatus::Partial => Self::Partial,
            DemandStatus::Complete => Self::Complete,
            DemandStatus::Failed { error } => Self::Failed { error },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ReleaseComparisonView {
    pub cache_key: String,
    pub repo: String,
    pub base_tag: Option<String>,
    pub base_release_id: Option<String>,
    pub base_oid: Option<String>,
    pub target_ref: String,
    pub target_oid: String,
    pub milestone_id: Option<String>,
    pub commits: Vec<ReleaseCommitView>,
    pub merged_prs: Vec<IncludedPrView>,
    pub closed_issues: Vec<IncludedIssueView>,
    pub milestone_candidates: Vec<MilestoneCandidateView>,
    pub coverage: ComparisonCoverageView,
    pub status: DemandStatusView,
    pub next_cursor: Option<String>,
    pub updated_at: String,
}

impl From<ReleaseComparison> for ReleaseComparisonView {
    fn from(c: ReleaseComparison) -> Self {
        let cache_key = c.key.cache_key();
        Self {
            cache_key,
            repo: c.key.repo.full_name(),
            base_tag: c.base_tag,
            base_release_id: c.base_release_id,
            base_oid: c.key.base_oid,
            target_ref: c.target_ref,
            target_oid: c.key.target_oid,
            milestone_id: c.key.milestone_id,
            commits: c.commits.into_iter().map(Into::into).collect(),
            merged_prs: c.merged_prs.into_iter().map(Into::into).collect(),
            closed_issues: c.closed_issues.into_iter().map(Into::into).collect(),
            milestone_candidates: c.milestone_candidates.into_iter().map(Into::into).collect(),
            coverage: c.coverage.into(),
            status: c.status.into(),
            next_cursor: c.next_cursor,
            updated_at: c.updated_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ComparisonRequestView {
    pub repo: String,
    pub base_tag: Option<String>,
    pub base_release_id: Option<String>,
    pub base_oid: Option<String>,
    pub target_ref: String,
    pub target_oid: String,
    pub milestone_id: Option<String>,
    pub milestone_number: Option<u32>,
    pub page_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct GeneratedNotesView {
    pub request_id: String,
    pub repo: String,
    pub tag_name: String,
    pub target_commitish: String,
    pub previous_tag_name: Option<String>,
    pub name: String,
    pub body: String,
}

impl From<GeneratedNotes> for GeneratedNotesView {
    fn from(n: GeneratedNotes) -> Self {
        Self {
            request_id: n.request_id,
            repo: n.repo.full_name(),
            tag_name: n.tag_name,
            target_commitish: n.target_commitish,
            previous_tag_name: n.previous_tag_name,
            name: n.name,
            body: n.body,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ReleaseNotesStateView {
    pub request_id: String,
    pub status: DemandStatusView,
    pub notes: Option<GeneratedNotesView>,
}

impl From<ReleaseNotesState> for ReleaseNotesStateView {
    fn from(s: ReleaseNotesState) -> Self {
        Self {
            request_id: s.request_id,
            status: s.status.into(),
            notes: s.notes.map(Into::into),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct LocalReleaseDraftView {
    pub draft_id: String,
    pub repo: String,
    pub tag_name: String,
    pub target_commitish: String,
    pub name: String,
    pub body: String,
    pub prerelease: bool,
    pub base_tag: Option<String>,
    pub milestone_id: Option<String>,
}

impl From<LocalReleaseDraft> for LocalReleaseDraftView {
    fn from(d: LocalReleaseDraft) -> Self {
        Self {
            draft_id: d.draft_id,
            repo: d.repo.full_name(),
            tag_name: d.tag_name,
            target_commitish: d.target_commitish,
            name: d.name,
            body: d.body,
            prerelease: d.prerelease,
            base_tag: d.base_tag,
            milestone_id: d.milestone_id,
        }
    }
}

/// Emitted when a local release draft takes GitHub's real `node_id` and `database_id`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct ReleaseCreatedEvent {
    pub temporary_id: String,
    pub node_id: String,
    pub database_id: String,
}

/// Typed release lifecycle transition emitted for M8 (Inbox) consumers.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(tag = "kind")]
pub enum ReleaseTransitionEvent {
    DraftCreated {
        release_id: String,
        repo: String,
        tag_name: String,
        name: String,
        at: String,
    },
    DraftUpdated {
        release_id: String,
        repo: String,
        tag_name: String,
        name: String,
        at: String,
    },
    Published {
        release_id: String,
        repo: String,
        tag_name: String,
        name: String,
        published_at: String,
    },
    DraftDeleted {
        release_id: String,
        repo: String,
        at: String,
    },
}

pub(crate) fn emit_events(app: &AppHandle, changed: &engine::Changed) {
    for created in &changed.created_releases {
        let _sent = ReleaseCreatedEvent {
            temporary_id: created.temporary_id.clone(),
            node_id: created.node_id.clone(),
            database_id: created.database_id.to_string(),
        }
        .emit(app);
    }
    for tr in &changed.release_transitions {
        let ev = match tr {
            ReleaseTransition::DraftCreated {
                release_id,
                repo,
                tag_name,
                name,
                at,
            } => ReleaseTransitionEvent::DraftCreated {
                release_id: release_id.clone(),
                repo: repo.full_name(),
                tag_name: tag_name.clone(),
                name: name.clone(),
                at: at.clone(),
            },
            ReleaseTransition::DraftUpdated {
                release_id,
                repo,
                tag_name,
                name,
                at,
            } => ReleaseTransitionEvent::DraftUpdated {
                release_id: release_id.clone(),
                repo: repo.full_name(),
                tag_name: tag_name.clone(),
                name: name.clone(),
                at: at.clone(),
            },
            ReleaseTransition::Published {
                release_id,
                repo,
                tag_name,
                name,
                published_at,
            } => ReleaseTransitionEvent::Published {
                release_id: release_id.clone(),
                repo: repo.full_name(),
                tag_name: tag_name.clone(),
                name: name.clone(),
                published_at: published_at.clone(),
            },
            ReleaseTransition::DraftDeleted {
                release_id,
                repo,
                at,
            } => ReleaseTransitionEvent::DraftDeleted {
                release_id: release_id.clone(),
                repo: repo.full_name(),
                at: at.clone(),
            },
        };
        let _sent = ev.emit(app);
    }
}

/// Registers an on-demand comparison preview and wakes `advance` to fulfill it.
#[tauri::command]
pub(crate) async fn request_release_comparison(
    state: State<'_, App>,
    request: ComparisonRequestView,
) -> Result<ReleaseComparisonView, String> {
    let repo = parse_repo(&request.repo)?;
    let result = state.engine.request_release_comparison(ComparisonRequest {
        repo,
        base_tag: request.base_tag,
        base_release_id: request.base_release_id,
        base_oid: request.base_oid,
        target_ref: request.target_ref,
        target_oid: request.target_oid,
        milestone_id: request.milestone_id,
        milestone_number: request.milestone_number.map(u64::from),
        page_cursor: request.page_cursor,
    });
    state.wake.notify_one();
    Ok(result.into())
}

/// Reads a cached/in-memory comparison preview without touching the network.
#[tauri::command]
pub(crate) async fn get_release_comparison(
    state: State<'_, App>,
    repo: String,
    base_oid: Option<String>,
    target_oid: String,
    milestone_id: Option<String>,
) -> Result<Option<ReleaseComparisonView>, String> {
    let key = ComparisonKey {
        repo: parse_repo(&repo)?,
        base_oid,
        target_oid,
        milestone_id,
    };
    Ok(state.engine.release_comparison(&key).map(Into::into))
}

/// Registers an on-demand generate-notes request and wakes `advance`.
#[tauri::command]
pub(crate) async fn request_release_notes(
    state: State<'_, App>,
    request_id: String,
    repo: String,
    tag_name: String,
    target_commitish: String,
    previous_tag_name: Option<String>,
) -> Result<ReleaseNotesStateView, String> {
    let res = state.engine.request_release_notes(NotesRequest {
        request_id,
        repo: parse_repo(&repo)?,
        tag_name,
        target_commitish,
        previous_tag_name,
    });
    state.wake.notify_one();
    Ok(res.into())
}

/// Cancels or supersedes an active generate-notes request.
#[tauri::command]
pub(crate) async fn cancel_release_notes(
    state: State<'_, App>,
    next_request_id: Option<String>,
) -> Result<(), String> {
    state.engine.cancel_release_notes(next_request_id);
    Ok(())
}

/// Reads the latest generate-notes state from memory.
#[tauri::command]
pub(crate) async fn get_release_notes(
    state: State<'_, App>,
) -> Result<Option<ReleaseNotesStateView>, String> {
    Ok(state.engine.release_notes().map(Into::into))
}

/// Loads an unsent local release draft from `state.db`.
#[tauri::command]
pub(crate) async fn local_release_draft(
    state: State<'_, App>,
    repo: String,
    draft_id: String,
) -> Result<Option<LocalReleaseDraftView>, String> {
    let repo = parse_repo(&repo)?;
    state
        .engine
        .local_release_draft(&repo, &draft_id)
        .map(|opt| opt.map(Into::into))
        .map_err(|e| e.to_string())
}

/// Saves an unsent local release draft in `state.db`.
#[tauri::command]
pub(crate) async fn save_local_release_draft(
    state: State<'_, App>,
    draft: LocalReleaseDraftView,
) -> Result<(), String> {
    let repo = parse_repo(&draft.repo)?;
    state
        .engine
        .save_local_release_draft(&LocalReleaseDraft {
            draft_id: draft.draft_id,
            repo,
            tag_name: draft.tag_name,
            target_commitish: draft.target_commitish,
            name: draft.name,
            body: draft.body,
            prerelease: draft.prerelease,
            base_tag: draft.base_tag,
            milestone_id: draft.milestone_id,
        })
        .map_err(|e| e.to_string())
}

/// Creates a remote release draft (`draft=true`) via the write queue.
#[tauri::command]
#[expect(clippy::too_many_arguments, reason = "Tauri IPC command parameters")]
pub(crate) async fn create_release_draft(
    app: AppHandle,
    state: State<'_, App>,
    temporary_id: String,
    repo: String,
    tag_name: String,
    target_commitish: String,
    name: String,
    body: String,
    prerelease: bool,
) -> Result<(), String> {
    let repo = parse_repo(&repo)?;
    queued(
        &app,
        &state,
        engine::Action::CreateReleaseDraft {
            temporary_id,
            repo,
            tag_name,
            target_commitish,
            name,
            body,
            prerelease,
        },
    )
    .map(|_| ())
}

/// Edits only the changed fields of a release draft via the write queue.
#[tauri::command]
#[expect(clippy::too_many_arguments, reason = "Tauri IPC command parameters")]
pub(crate) async fn edit_release_draft(
    app: AppHandle,
    state: State<'_, App>,
    release_id: String,
    tag_name: Option<String>,
    target_commitish: Option<String>,
    name: Option<String>,
    body: Option<String>,
    prerelease: Option<bool>,
) -> Result<bool, String> {
    queued(
        &app,
        &state,
        engine::Action::EditReleaseDraft {
            release_id,
            tag_name,
            target_commitish,
            name,
            body,
            prerelease,
        },
    )
}

/// Explicitly publishes a saved release draft (`draft=false`) at `reviewed_revision`.
#[tauri::command]
pub(crate) async fn publish_release(
    app: AppHandle,
    state: State<'_, App>,
    release_id: String,
    reviewed_revision: String,
    expected_target_oid: Option<String>,
) -> Result<(), String> {
    queued(
        &app,
        &state,
        engine::Action::PublishRelease {
            release_id,
            reviewed_revision,
            expected_target_oid,
        },
    )
    .map(|_| ())
}

/// Discards a local/refused release draft and its unsent state.
#[tauri::command]
pub(crate) async fn discard_release_draft(
    app: AppHandle,
    state: State<'_, App>,
    repo: String,
    release_id: String,
) -> Result<(), String> {
    let repo = parse_repo(&repo)?;
    queued(
        &app,
        &state,
        engine::Action::DiscardReleaseDraft { repo, release_id },
    )
    .map(|_| ())
}
