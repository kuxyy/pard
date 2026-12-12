//! GitHub port types for Milestone 10 (Releases, Tags, Milestones, Comparisons and Notes).

use crate::model::RepoRef;
use crate::releases::{
    ComparisonCoverage, IncludedIssue, IncludedPr, ReleaseCommit, RemoteRelease, RepoMilestone, Tag,
};

/// Releases per REST page (GitHub's maximum).
pub const RELEASES_PER_PAGE: usize = 100;

/// Tags per REST page (GitHub's maximum).
pub const TAGS_PER_PAGE: usize = 100;

/// Milestones per REST page (GitHub's maximum).
pub const MILESTONES_PER_PAGE: usize = 100;

/// `GET /repos/{owner}/{repo}/releases?per_page=100&page=…`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleasesQuery {
    pub repo: RepoRef,
    pub page: u32,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleasesPage {
    pub releases: Vec<RemoteRelease>,
    pub has_next: bool,
    pub last_page: Option<u32>,
}

/// `GET /repos/{owner}/{repo}/tags?per_page=100&page=…`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagsQuery {
    pub repo: RepoRef,
    pub page: u32,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagsPage {
    pub tags: Vec<Tag>,
    pub has_next: bool,
    pub last_page: Option<u32>,
}

/// `GET /repos/{owner}/{repo}/milestones?state=all&per_page=100&page=…`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestonesQuery {
    pub repo: RepoRef,
    pub page: u32,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestonesPage {
    pub milestones: Vec<RepoMilestone>,
    pub has_next: bool,
    pub last_page: Option<u32>,
}

/// Compares commits reachable from `target_oid` absent from `base_oid` (or reachable through
/// `target_oid` when `base_oid` is `None`), plus associated merged PRs and closed issues linked by
/// those PRs. Resolves links independently when M7 cache is absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareCommitsQuery {
    pub repo: RepoRef,
    pub base_oid: Option<String>,
    pub target_oid: String,
    pub page_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareCommitsResult {
    pub commits: Vec<ReleaseCommit>,
    pub merged_prs: Vec<IncludedPr>,
    pub closed_issues: Vec<IncludedIssue>,
    pub coverage: ComparisonCoverage,
    pub next_cursor: Option<String>,
}

/// Lists candidate issues and PRs belonging to a GitHub milestone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneCandidatesQuery {
    pub repo: RepoRef,
    pub milestone_number: u64,
}

/// `POST /repos/{owner}/{repo}/releases/generate-notes`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerateNotesInput {
    pub repo: RepoRef,
    pub tag_name: String,
    pub target_commitish: String,
    /// Omitted (`None`) when there is no previous release.
    pub previous_tag_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedNotesResponse {
    pub name: String,
    pub body: String,
}

/// `POST /repos/{owner}/{repo}/releases` with `draft: true`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReleaseDraft {
    pub repo: RepoRef,
    pub tag_name: String,
    pub target_commitish: String,
    pub name: String,
    pub body: String,
    pub prerelease: bool,
}

/// `PATCH /repos/{owner}/{repo}/releases/{release_id}` — only `Some` fields are serialized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleasePatch {
    pub repo: RepoRef,
    pub database_id: u64,
    pub tag_name: Option<String>,
    pub target_commitish: Option<String>,
    pub name: Option<String>,
    pub body: Option<String>,
    pub draft: Option<bool>,
    pub prerelease: Option<bool>,
}
