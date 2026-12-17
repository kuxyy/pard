//! Releases domain model, comparison logic, local drafts and typed transitions for M8 (Inbox).
//!
//! Covers Milestone 10: tags, releases, comparison previews, draft & publication lifecycle,
//! generated notes and typed transitions, operating independently without an M7 PR cache.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::model::RepoRef;

/// Prefix of the temporary `node_id` of a release draft created in pard before GitHub confirms it.
pub const NEW_RELEASE_PREFIX: &str = "draft-release-";

/// Whether `id` is a local temporary release draft id.
pub fn is_temporary_release_id(id: &str) -> bool {
    id.starts_with(NEW_RELEASE_PREFIX)
}

/// A git tag in a repository, resolved to its target commit OID (annotated tags dereference to the
/// commit they point to).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub repo: RepoRef,
    pub name: String,
    /// Resolved 40-character (or fake test) commit OID.
    pub commit_oid: String,
}

impl Tag {
    /// Stable cache/UI key scoped to the repository.
    pub fn key(&self) -> String {
        tag_key(&self.repo, &self.name)
    }
}

/// Stable key for a tag in a repository.
pub fn tag_key(repo: &RepoRef, name: &str) -> String {
    format!("{}:{}", repo.full_name(), name)
}

/// A GitHub release as GitHub returned it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRelease {
    pub node_id: String,
    /// GitHub's numeric REST release id (`0` while temporary).
    pub database_id: u64,
    pub repo: RepoRef,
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
    /// ISO 8601 UTC timestamp used for strictly-newer upserts and revision checks.
    pub updated_at: String,
    pub html_url: String,
}

/// Conflicting remote edit detected while editing a release draft: both versions are surfaced so
/// the user never silently overwrites remote changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseConflict {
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

/// Where the latest write to a release draft stands, for the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state")]
pub enum ReleaseWrite {
    /// Draft creation or edit queued and waiting for GitHub.
    Pending,
    /// Explicit publish queued; `draft` stays `true` until GitHub confirms `draft = false`.
    Publishing,
    /// Transient network or rate-limit failure; will retry with backoff.
    Retrying { error: String },
    /// Uncertain create or publish (`NoAnswer` / restart) being reconciled or requiring manual
    /// resolution (collision / ambiguous match).
    Unconfirmed { reason: String },
    /// Refused by GitHub, or blocked by target drift / validation.
    Rejected { reason: String },
    /// Conflicting remote edit detected; carries both remote and local versions.
    Conflict(Box<ReleaseConflict>),
}

/// A release as the UI's store sees it (remote value + pending write overlay).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub node_id: String,
    pub database_id: u64,
    pub repo: RepoRef,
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
    pub write: Option<ReleaseWrite>,
}

impl From<RemoteRelease> for Release {
    fn from(r: RemoteRelease) -> Self {
        Release {
            node_id: r.node_id,
            database_id: r.database_id,
            repo: r.repo,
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
            write: None,
        }
    }
}

/// A GitHub milestone in a repository, used as a starting path for drafting a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoMilestone {
    pub node_id: String,
    pub repo: RepoRef,
    pub number: u64,
    pub title: String,
    pub description: String,
    pub state: String,
    pub due_on: Option<String>,
    pub open_issues: u32,
    pub closed_issues: u32,
    pub updated_at: String,
}

/// Whether a milestone candidate is an issue or a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateKind {
    Issue,
    PullRequest,
}

/// An issue or PR belonging to a GitHub milestone. Kept strictly separate from evidence of
/// inclusion in the commit comparison so unmerged milestone work is never confused with shipped
/// changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneCandidate {
    pub node_id: String,
    pub number: u64,
    pub title: String,
    pub kind: CandidateKind,
    pub state: String,
    pub merged: bool,
    pub html_url: String,
}

/// A commit reachable from the release target and absent from the base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseCommit {
    pub oid: String,
    pub headline: String,
    pub author_login: String,
    pub committed_at: String,
}

/// A merged PR associated with one or more commits in the comparison range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncludedPr {
    pub node_id: String,
    pub number: u64,
    pub title: String,
    pub author_login: String,
    pub merged_at: String,
    pub html_url: String,
}

/// A closed issue linked as closed by one of the merged PRs in the comparison range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncludedIssue {
    pub node_id: String,
    pub number: u64,
    pub title: String,
    pub state: String,
    pub html_url: String,
}

/// Whether comparison history and PR/issue link resolution were complete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum ComparisonCoverage {
    Complete,
    Incomplete { reasons: Vec<String> },
}

/// Lifecycle state of an on-demand read (comparison or generated notes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state")]
pub enum DemandStatus {
    Loading,
    Partial,
    Complete,
    Failed { error: String },
}

/// Cache key for a release comparison preview. Invalidates automatically when either ref moves
/// (changing `base_oid` or `target_oid`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ComparisonKey {
    pub repo: RepoRef,
    pub base_oid: Option<String>,
    pub target_oid: String,
    pub milestone_id: Option<String>,
}

impl ComparisonKey {
    pub fn cache_key(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.repo.full_name(),
            self.base_oid.as_deref().unwrap_or(""),
            self.target_oid,
            self.milestone_id.as_deref().unwrap_or(""),
        )
    }
}

/// On-demand comparison request sent by the UI to the engine; fulfilled in `advance`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComparisonRequest {
    pub repo: RepoRef,
    pub base_tag: Option<String>,
    pub base_release_id: Option<String>,
    pub base_oid: Option<String>,
    pub target_ref: String,
    pub target_oid: String,
    pub milestone_id: Option<String>,
    pub milestone_number: Option<u64>,
    pub page_cursor: Option<String>,
}

impl ComparisonRequest {
    pub fn key(&self) -> ComparisonKey {
        ComparisonKey {
            repo: self.repo.clone(),
            base_oid: self.base_oid.clone(),
            target_oid: self.target_oid.clone(),
            milestone_id: self.milestone_id.clone(),
        }
    }
}

/// Comparison preview ("what went in since the last one") for a release or tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseComparison {
    pub key: ComparisonKey,
    pub base_tag: Option<String>,
    pub base_release_id: Option<String>,
    pub target_ref: String,
    pub commits: Vec<ReleaseCommit>,
    pub merged_prs: Vec<IncludedPr>,
    pub closed_issues: Vec<IncludedIssue>,
    /// Milestone membership kept strictly separate from `merged_prs` / `closed_issues`.
    pub milestone_candidates: Vec<MilestoneCandidate>,
    pub coverage: ComparisonCoverage,
    pub status: DemandStatus,
    pub next_cursor: Option<String>,
    pub updated_at: String,
}

/// On-demand request for GitHub's `POST /repos/{owner}/{repo}/releases/generate-notes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotesRequest {
    /// Monotonic client/selection id used to discard late responses for a superseded selection.
    pub request_id: String,
    pub repo: RepoRef,
    pub tag_name: String,
    pub target_commitish: String,
    /// Omitted (`None`) when there is no previous release.
    pub previous_tag_name: Option<String>,
}

/// Proposed release name and body returned by GitHub's generate-notes endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedNotes {
    pub request_id: String,
    pub repo: RepoRef,
    pub tag_name: String,
    pub target_commitish: String,
    pub previous_tag_name: Option<String>,
    pub name: String,
    pub body: String,
}

/// Current state of an on-demand generate-notes request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseNotesState {
    pub request_id: String,
    pub status: DemandStatus,
    pub notes: Option<GeneratedNotes>,
}

/// A local release draft created in pard took GitHub's real `node_id` and `database_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseCreated {
    pub temporary_id: String,
    pub node_id: String,
    pub database_id: u64,
}

/// Typed release lifecycle transitions supplied to M8 (Inbox) by release ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum ReleaseTransition {
    /// A draft release exists or was created: raises or keeps a draft alert in Inbox.
    DraftCreated {
        release_id: String,
        repo: RepoRef,
        tag_name: String,
        name: String,
        at: String,
    },
    /// A draft release was edited.
    DraftUpdated {
        release_id: String,
        repo: RepoRef,
        tag_name: String,
        name: String,
        at: String,
    },
    /// A release was published: retires the draft alert for `release_id` in Inbox.
    Published {
        release_id: String,
        repo: RepoRef,
        tag_name: String,
        name: String,
        published_at: String,
    },
    /// A draft release was removed before publication: retires the draft alert for `release_id`.
    DraftDeleted {
        release_id: String,
        repo: RepoRef,
        at: String,
    },
}

/// Unsent draft editor state kept in `state.db` across restart or refusal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalReleaseDraft {
    pub draft_id: String,
    pub repo: RepoRef,
    pub tag_name: String,
    pub target_commitish: String,
    pub name: String,
    pub body: String,
    pub prerelease: bool,
    pub base_tag: Option<String>,
    pub milestone_id: Option<String>,
    /// When pard last kept it (ISO 8601, UTC), set as it is saved; empty on one kept before this
    /// was recorded.
    #[serde(default)]
    pub saved_at: String,
}

/// Selects the default base release for a target in `repo`: the most recently published earlier
/// non-draft, non-prerelease release other than the target itself.
///
/// Returns `None` when no qualifying previous release exists (first release case).
pub fn default_base_release<'a>(
    releases: &'a [Release],
    repo: &RepoRef,
    target_release_id: Option<&str>,
    target_tag: Option<&str>,
    target_published_at: Option<&str>,
) -> Option<&'a Release> {
    releases
        .iter()
        .filter(|r| &r.repo == repo)
        .filter(|r| !r.draft && !r.prerelease)
        .filter(|r| target_release_id.is_none_or(|id| r.node_id != id))
        .filter(|r| target_tag.is_none_or(|t| r.tag_name != t))
        .filter(|r| match (r.published_at.as_deref(), target_published_at) {
            (Some(p), Some(target_p)) => p < target_p,
            (Some(_), None) => true,
            (None, _) => false,
        })
        .max_by(|a, b| {
            let a_time = a.published_at.as_deref().unwrap_or("");
            let b_time = b.published_at.as_deref().unwrap_or("");
            a_time
                .cmp(b_time)
                .then_with(|| a.database_id.cmp(&b.database_id))
        })
}

/// Deduplicates merged PRs by stable `node_id`, preserving first-seen order.
pub fn dedup_prs(prs: Vec<IncludedPr>) -> Vec<IncludedPr> {
    let mut seen = BTreeSet::new();
    prs.into_iter()
        .filter(|pr| seen.insert(pr.node_id.clone()))
        .collect()
}

/// Deduplicates closed issues by stable `node_id`, preserving first-seen order.
pub fn dedup_issues(issues: Vec<IncludedIssue>) -> Vec<IncludedIssue> {
    let mut seen = BTreeSet::new();
    issues
        .into_iter()
        .filter(|issue| seen.insert(issue.node_id.clone()))
        .collect()
}

#[cfg(test)]
mod tests;
