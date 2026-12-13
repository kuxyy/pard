//! Release, tag, milestone, comparison and notes support for [`FakeGithub`].

use std::collections::BTreeMap;

use super::super::releases::{
    CompareCommitsQuery, CompareCommitsResult, GenerateNotesInput, GeneratedNotesResponse,
    MILESTONES_PER_PAGE, MilestoneCandidatesQuery, MilestonesPage, MilestonesQuery,
    NewReleaseDraft, RELEASES_PER_PAGE, ReleasePatch, ReleasesPage, ReleasesQuery, TAGS_PER_PAGE,
    TagsPage, TagsQuery,
};
use super::super::{Conditional, GithubError, Metered, Usage};
use super::{FakeGithub, State};
use crate::model::RepoRef;
use crate::releases::{
    ComparisonCoverage, IncludedIssue, IncludedPr, MilestoneCandidate, ReleaseCommit,
    RemoteRelease, RepoMilestone, Tag,
};

#[derive(Debug, Default)]
pub(super) struct RepoReleases {
    pub(super) releases: BTreeMap<u64, RemoteRelease>,
    pub(super) tags: BTreeMap<String, Tag>,
    pub(super) milestones: BTreeMap<u64, RepoMilestone>,
    pub(super) milestone_candidates: BTreeMap<u64, Vec<MilestoneCandidate>>,
    /// Keyed by `(base_oid, target_oid)` -> comparison result.
    pub(super) comparisons: BTreeMap<(Option<String>, String), CompareCommitsResult>,
    pub(super) releases_rev: u64,
    pub(super) tags_rev: u64,
    pub(super) milestones_rev: u64,
    pub(super) next_release_db_id: u64,
    /// Scripted notes responses (if set, overrides default generated notes).
    pub(super) notes_override: Option<Result<GeneratedNotesResponse, GithubError>>,
    /// Recorded `generate_release_notes` calls for test assertions (verifying `previous_tag_name`
    /// omission on first release, etc.).
    pub(super) notes_calls: Vec<GenerateNotesInput>,
    /// Recorded `update_release` patches for test assertions (verifying only changed fields patched
    /// and single release ID through publication).
    pub(super) patch_calls: Vec<ReleasePatch>,
    /// Scripted comparison error (if set).
    pub(super) compare_error: Option<GithubError>,
    /// Optional one-shot async gate for `generate_release_notes` so tests can change selection
    /// while a request is genuinely in flight.
    pub(super) notes_gate: Option<(
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )>,
}

impl FakeGithub {
    /// Seeds or updates a remote release in `repo`.
    pub fn put_release(&self, release: RemoteRelease) {
        let mut state = self.lock();
        let rr = state.releases.entry(release.repo.clone()).or_default();
        rr.releases_rev += 1;
        rr.next_release_db_id = rr.next_release_db_id.max(release.database_id);
        rr.releases.insert(release.database_id, release);
    }

    /// Deletes a remote release from `repo`, as when a draft is discarded on GitHub.
    pub fn delete_release(&self, repo: &RepoRef, database_id: u64) {
        let mut state = self.lock();
        if let Some(rr) = state.releases.get_mut(repo) {
            rr.releases_rev += 1;
            rr.releases.remove(&database_id);
        }
    }

    /// Seeds or updates a git tag in `repo` (resolved to `commit_oid`).
    pub fn put_tag(&self, tag: Tag) {
        let mut state = self.lock();
        let rr = state.releases.entry(tag.repo.clone()).or_default();
        rr.tags_rev += 1;
        rr.tags.insert(tag.name.clone(), tag);
    }

    /// Seeds or updates a GitHub milestone in `repo`.
    pub fn put_milestone(&self, milestone: RepoMilestone) {
        let mut state = self.lock();
        let rr = state.releases.entry(milestone.repo.clone()).or_default();
        rr.milestones_rev += 1;
        rr.milestones.insert(milestone.number, milestone);
    }

    /// Seeds candidate issues and PRs belonging to a milestone.
    pub fn put_milestone_candidates(
        &self,
        repo: RepoRef,
        milestone_number: u64,
        candidates: Vec<MilestoneCandidate>,
    ) {
        let mut state = self.lock();
        let rr = state.releases.entry(repo).or_default();
        rr.milestone_candidates.insert(milestone_number, candidates);
    }

    /// Seeds the comparison result for `(base_oid, target_oid)` in `repo`.
    pub fn put_comparison(
        &self,
        repo: RepoRef,
        base_oid: Option<String>,
        target_oid: String,
        result: CompareCommitsResult,
    ) {
        let mut state = self.lock();
        let rr = state.releases.entry(repo).or_default();
        rr.comparisons.insert((base_oid, target_oid), result);
    }

    /// Scripts an error for `compare_release_commits` in `repo`, or clears it with `None`.
    pub fn fail_compare(&self, repo: RepoRef, error: Option<GithubError>) {
        let mut state = self.lock();
        let rr = state.releases.entry(repo).or_default();
        rr.compare_error = error;
    }

    /// Overrides what `generate_release_notes` returns for `repo`.
    pub fn set_notes_response(
        &self,
        repo: RepoRef,
        response: Option<Result<GeneratedNotesResponse, GithubError>>,
    ) {
        let mut state = self.lock();
        let rr = state.releases.entry(repo).or_default();
        rr.notes_override = response;
    }

    /// Pauses the next `generate_release_notes` call for `repo` after it enters the fake.
    /// Returns `(entered, release)`: await `entered` to know the call is in flight, then send on
    /// `release` to let the response complete.
    pub fn pause_next_notes_generation(
        &self,
        repo: RepoRef,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let mut state = self.lock();
        let rr = state.releases.entry(repo).or_default();
        rr.notes_gate = Some((entered_tx, release_rx));
        (entered_rx, release_tx)
    }

    pub(super) fn take_notes_gate(
        &self,
        repo: &RepoRef,
    ) -> Option<(
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )> {
        self.lock()
            .releases
            .get_mut(repo)
            .and_then(|rr| rr.notes_gate.take())
    }

    /// Returns all `generate_release_notes` calls received for `repo`.
    pub fn notes_calls(&self, repo: &RepoRef) -> Vec<GenerateNotesInput> {
        self.lock()
            .releases
            .get(repo)
            .map(|rr| rr.notes_calls.clone())
            .unwrap_or_default()
    }

    /// Returns all `update_release` patch calls received for `repo`.
    pub fn release_patch_calls(&self, repo: &RepoRef) -> Vec<ReleasePatch> {
        self.lock()
            .releases
            .get(repo)
            .map(|rr| rr.patch_calls.clone())
            .unwrap_or_default()
    }

    /// Returns all releases currently stored on the fake GitHub for `repo`.
    pub fn remote_releases(&self, repo: &RepoRef) -> Vec<RemoteRelease> {
        self.lock()
            .releases
            .get(repo)
            .map(|rr| rr.releases.values().cloned().collect())
            .unwrap_or_default()
    }
}

pub(super) fn list_releases(
    fake: &FakeGithub,
    query: ReleasesQuery,
) -> Result<Metered<Conditional<ReleasesPage>>, GithubError> {
    fake.scripted_failure("list_releases", &query.repo)?;
    let mut state = fake.lock();
    let rev = state
        .releases
        .get(&query.repo)
        .map_or(0, |rr| rr.releases_rev);
    let etag = format!(
        "W/\"releases:{}:{}:{rev}\"",
        query.repo.full_name(),
        query.page
    );
    if query.etag.as_deref() == Some(etag.as_str()) {
        state.calls.push(("list_releases(304)", Usage::NONE));
        return Ok(Metered {
            value: Conditional::NotModified,
            usage: Usage::NONE,
        });
    }
    let mut all: Vec<RemoteRelease> = state
        .releases
        .get(&query.repo)
        .map(|rr| rr.releases.values().cloned().collect())
        .unwrap_or_default();
    // Newest first, matching GitHub's REST `/releases` order.
    all.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.database_id.cmp(&a.database_id))
    });
    let page_idx = usize::try_from(query.page.saturating_sub(1)).unwrap_or(0);
    let start = page_idx.saturating_mul(RELEASES_PER_PAGE);
    let total_pages = all.len().div_ceil(RELEASES_PER_PAGE).max(1);
    let slice: Vec<RemoteRelease> = all
        .into_iter()
        .skip(start)
        .take(RELEASES_PER_PAGE)
        .collect();
    let has_next = page_idx + 1 < total_pages;
    for r in &slice {
        state.read_ids.push(r.node_id.clone());
    }
    let usage = Usage::rest(1);
    state.calls.push(("list_releases", usage));
    Ok(Metered {
        value: Conditional::Modified {
            value: ReleasesPage {
                releases: slice,
                has_next,
                last_page: has_next.then(|| u32::try_from(total_pages).ok()).flatten(),
            },
            etag: Some(etag),
        },
        usage,
    })
}

pub(super) fn list_tags(
    fake: &FakeGithub,
    query: TagsQuery,
) -> Result<Metered<Conditional<TagsPage>>, GithubError> {
    fake.scripted_failure("list_tags", &query.repo)?;
    let mut state = fake.lock();
    let rev = state.releases.get(&query.repo).map_or(0, |rr| rr.tags_rev);
    let etag = format!("W/\"tags:{}:{}:{rev}\"", query.repo.full_name(), query.page);
    if query.etag.as_deref() == Some(etag.as_str()) {
        state.calls.push(("list_tags(304)", Usage::NONE));
        return Ok(Metered {
            value: Conditional::NotModified,
            usage: Usage::NONE,
        });
    }
    let all: Vec<Tag> = state
        .releases
        .get(&query.repo)
        .map(|rr| rr.tags.values().cloned().collect())
        .unwrap_or_default();
    let page_idx = usize::try_from(query.page.saturating_sub(1)).unwrap_or(0);
    let start = page_idx.saturating_mul(TAGS_PER_PAGE);
    let total_pages = all.len().div_ceil(TAGS_PER_PAGE).max(1);
    let slice: Vec<Tag> = all.into_iter().skip(start).take(TAGS_PER_PAGE).collect();
    let has_next = page_idx + 1 < total_pages;
    let usage = Usage::rest(1);
    state.calls.push(("list_tags", usage));
    Ok(Metered {
        value: Conditional::Modified {
            value: TagsPage {
                tags: slice,
                has_next,
                last_page: has_next.then(|| u32::try_from(total_pages).ok()).flatten(),
            },
            etag: Some(etag),
        },
        usage,
    })
}

pub(super) fn list_milestones(
    fake: &FakeGithub,
    query: MilestonesQuery,
) -> Result<Metered<Conditional<MilestonesPage>>, GithubError> {
    fake.scripted_failure("list_milestones", &query.repo)?;
    let mut state = fake.lock();
    let rev = state
        .releases
        .get(&query.repo)
        .map_or(0, |rr| rr.milestones_rev);
    let etag = format!(
        "W/\"milestones:{}:{}:{rev}\"",
        query.repo.full_name(),
        query.page
    );
    if query.etag.as_deref() == Some(etag.as_str()) {
        state.calls.push(("list_milestones(304)", Usage::NONE));
        return Ok(Metered {
            value: Conditional::NotModified,
            usage: Usage::NONE,
        });
    }
    let all: Vec<RepoMilestone> = state
        .releases
        .get(&query.repo)
        .map(|rr| rr.milestones.values().cloned().collect())
        .unwrap_or_default();
    let page_idx = usize::try_from(query.page.saturating_sub(1)).unwrap_or(0);
    let start = page_idx.saturating_mul(MILESTONES_PER_PAGE);
    let total_pages = all.len().div_ceil(MILESTONES_PER_PAGE).max(1);
    let slice: Vec<RepoMilestone> = all
        .into_iter()
        .skip(start)
        .take(MILESTONES_PER_PAGE)
        .collect();
    let has_next = page_idx + 1 < total_pages;
    let usage = Usage::rest(1);
    state.calls.push(("list_milestones", usage));
    Ok(Metered {
        value: Conditional::Modified {
            value: MilestonesPage {
                milestones: slice,
                has_next,
                last_page: has_next.then(|| u32::try_from(total_pages).ok()).flatten(),
            },
            etag: Some(etag),
        },
        usage,
    })
}

pub(super) fn compare_release_commits(
    fake: &FakeGithub,
    query: CompareCommitsQuery,
) -> Result<Metered<CompareCommitsResult>, GithubError> {
    let mut state = fake.lock();
    let usage = Usage::rest(1);
    state.calls.push(("compare_release_commits", usage));
    if let Some(err) = state
        .releases
        .get(&query.repo)
        .and_then(|rr| rr.compare_error.clone())
    {
        return Err(err);
    }
    let key = (query.base_oid.clone(), query.target_oid.clone());
    let result = state
        .releases
        .get(&query.repo)
        .and_then(|rr| rr.comparisons.get(&key).cloned())
        .unwrap_or(CompareCommitsResult {
            commits: Vec::<ReleaseCommit>::new(),
            merged_prs: Vec::<IncludedPr>::new(),
            closed_issues: Vec::<IncludedIssue>::new(),
            coverage: ComparisonCoverage::Incomplete {
                reasons: vec![format!(
                    "Commit history for {}..{} is unavailable.",
                    query.base_oid.as_deref().unwrap_or("<root>"),
                    query.target_oid
                )],
            },
            next_cursor: None,
        });
    Ok(Metered {
        value: result,
        usage,
    })
}

pub(super) fn list_milestone_candidates(
    fake: &FakeGithub,
    query: MilestoneCandidatesQuery,
) -> Result<Metered<Vec<MilestoneCandidate>>, GithubError> {
    let mut state = fake.lock();
    let usage = Usage::rest(1);
    state.calls.push(("list_milestone_candidates", usage));
    let candidates = state
        .releases
        .get(&query.repo)
        .and_then(|rr| {
            rr.milestone_candidates
                .get(&query.milestone_number)
                .cloned()
        })
        .unwrap_or_default();
    Ok(Metered {
        value: candidates,
        usage,
    })
}

pub(super) fn generate_release_notes(
    fake: &FakeGithub,
    input: GenerateNotesInput,
) -> Result<Metered<GeneratedNotesResponse>, GithubError> {
    let mut state = fake.lock();
    let usage = Usage::rest(1);
    state.calls.push(("generate_release_notes", usage));
    let rr = state.releases.entry(input.repo.clone()).or_default();
    rr.notes_calls.push(input.clone());
    if let Some(override_res) = rr.notes_override.clone() {
        return override_res.map(|value| Metered { value, usage });
    }
    let body = match &input.previous_tag_name {
        Some(prev) => format!(
            "## What's Changed\n\nChanges between {prev} and {} ({}).",
            input.tag_name, input.target_commitish
        ),
        None => format!(
            "## What's Changed\n\nInitial release {} ({}).",
            input.tag_name, input.target_commitish
        ),
    };
    Ok(Metered {
        value: GeneratedNotesResponse {
            name: input.tag_name,
            body,
        },
        usage,
    })
}

fn stamp_now(state: &State) -> String {
    let ms = state
        .clock
        .as_ref()
        .map_or(1_765_000_000_000, |c| c.now().0)
        - state.clock_behind_ms;
    crate::clock::Timestamp(ms).to_iso()
}

pub(super) fn create_release_draft(
    fake: &FakeGithub,
    draft: NewReleaseDraft,
) -> Result<Metered<RemoteRelease>, GithubError> {
    let mut state = fake.lock();
    if let Some(err) = state.write_failures.pop_front() {
        state.calls.push(("create_release_draft(err)", Usage::NONE));
        return Err(err);
    }
    let now = stamp_now(&state);
    let viewer = state
        .viewer
        .as_ref()
        .map(|v| v.login.clone())
        .unwrap_or_else(|| "octocat".to_string());
    let rr = state.releases.entry(draft.repo.clone()).or_default();
    rr.next_release_db_id += 1;
    let db_id = rr.next_release_db_id;
    let node_id = format!("RE_{db_id}");
    let release = RemoteRelease {
        node_id: node_id.clone(),
        database_id: db_id,
        repo: draft.repo.clone(),
        tag_name: draft.tag_name.clone(),
        target_commitish: draft.target_commitish.clone(),
        name: draft.name,
        body: draft.body,
        draft: true,
        prerelease: draft.prerelease,
        author_login: viewer,
        author_avatar_url: String::new(),
        created_at: now.clone(),
        published_at: None,
        updated_at: now,
        html_url: format!(
            "https://github.com/{}/releases/tag/{}",
            draft.repo.full_name(),
            draft.tag_name
        ),
    };
    rr.releases_rev += 1;
    rr.releases.insert(db_id, release.clone());
    let usage = Usage::rest(1);
    state.writes_done += 1;
    state.calls.push(("create_release_draft", usage));
    if state.lost_answers > 0 {
        state.lost_answers -= 1;
        return Err(GithubError::NoAnswer(
            "simulated timeout after creating release draft".into(),
        ));
    }
    Ok(Metered {
        value: release,
        usage,
    })
}

pub(super) fn update_release(
    fake: &FakeGithub,
    patch: ReleasePatch,
) -> Result<Metered<RemoteRelease>, GithubError> {
    let mut state = fake.lock();
    if let Some(err) = state.write_failures.pop_front() {
        state.calls.push(("update_release(err)", Usage::NONE));
        return Err(err);
    }
    let now = stamp_now(&state);
    let rr = state.releases.entry(patch.repo.clone()).or_default();
    rr.patch_calls.push(patch.clone());
    let Some(existing) = rr.releases.get_mut(&patch.database_id) else {
        return Err(GithubError::NotFound(format!(
            "release {}",
            patch.database_id
        )));
    };
    if let Some(tag_name) = patch.tag_name {
        existing.tag_name = tag_name;
    }
    if let Some(target_commitish) = patch.target_commitish {
        existing.target_commitish = target_commitish;
    }
    if let Some(name) = patch.name {
        existing.name = name;
    }
    if let Some(body) = patch.body {
        existing.body = body;
    }
    if let Some(prerelease) = patch.prerelease {
        existing.prerelease = prerelease;
    }
    if let Some(draft) = patch.draft {
        let was_draft = existing.draft;
        existing.draft = draft;
        if was_draft && !draft && existing.published_at.is_none() {
            existing.published_at = Some(now.clone());
        }
    }
    existing.updated_at = now;
    let updated = existing.clone();
    rr.releases_rev += 1;
    let usage = Usage::rest(1);
    state.writes_done += 1;
    state.calls.push(("update_release", usage));
    if state.lost_answers > 0 {
        state.lost_answers -= 1;
        return Err(GithubError::NoAnswer(
            "simulated timeout after updating release".into(),
        ));
    }
    Ok(Metered {
        value: updated,
        usage,
    })
}

pub(super) fn get_release(
    fake: &FakeGithub,
    repo: RepoRef,
    database_id: u64,
) -> Result<Metered<Option<RemoteRelease>>, GithubError> {
    let mut state = fake.lock();
    let usage = Usage::rest(1);
    state.calls.push(("get_release", usage));
    let found = state
        .releases
        .get(&repo)
        .and_then(|rr| rr.releases.get(&database_id).cloned());
    if let Some(r) = &found {
        state.read_ids.push(r.node_id.clone());
    }
    Ok(Metered {
        value: found,
        usage,
    })
}
