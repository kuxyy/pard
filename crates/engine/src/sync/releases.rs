//! Sync Readers and on-demand runners for Milestone 10 (Releases, Tags, Milestones, Comparisons
//! and Generate-Notes).
//!
//! - Releases, tags and milestones are read independently on a long interval with separate
//!   `If-None-Match` validators (`read_cursor`). A `304` preserves rows at 0 cost.
//! - Watermarks advance and missing rows are pruned only after all pages succeed.
//! - On-demand comparisons and generate-notes run inside `advance`, expose loading/partial/complete/
//!   failed states, keep cached content on failure, and discard late responses for superseded
//!   targets or selections.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

use crate::clock::Clock;
use crate::db::{Storage, Writer};
use crate::github::{
    CompareCommitsQuery, Conditional, GenerateNotesInput, Github, MilestoneCandidatesQuery,
    MilestonesQuery, ReleasesQuery, TagsQuery, Usage,
};
use crate::model::RepoRef;
use crate::releases::{
    ComparisonCoverage, ComparisonKey, ComparisonRequest, DemandStatus, GeneratedNotes,
    NotesRequest, ReleaseCommit, ReleaseComparison, ReleaseNotesState, dedup_issues, dedup_prs,
};
use crate::replica::{self, Changed, Cursor, Newer};

use super::{OnPage, PartialRead, Read, SoFar, SyncError};

pub(crate) const RELEASES_READER: &str = "releases";
pub(crate) const TAGS_READER: &str = "tags";
pub(crate) const MILESTONES_READER: &str = "milestones";

/// A page that failed: after page 1, what the earlier pages spent still counts (`Partial`); the
/// rows are only applied once every page arrived, so nothing changed yet.
fn failed_on(page: u32, error: crate::github::GithubError, so_far: &Read) -> SyncError {
    if page > 1 {
        SyncError::Partial(Box::new(PartialRead {
            error: error.into(),
            read: Read {
                changed: Changed::default(),
                usage: so_far.usage,
            },
            poll_interval_secs: None,
        }))
    } else {
        error.into()
    }
}

/// Commits in order, each `oid` once (pages of a moving comparison can overlap).
fn dedup_commits(commits: Vec<ReleaseCommit>) -> Vec<ReleaseCommit> {
    let mut seen = BTreeSet::new();
    commits
        .into_iter()
        .filter(|c| seen.insert(c.oid.clone()))
        .collect()
}

/// Reads one repository's releases (including drafts) with `If-None-Match` ETag support.
pub(crate) async fn read_releases(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let cursor = replica::load_cursor(cache, RELEASES_READER, repo.full_name())?;
    let mut result = Read::default();
    let mut page: u32 = 1;
    let mut first_etag: Option<String> = None;
    let mut all = Vec::new();
    let mut so_far = SoFar::default();

    loop {
        let answer = github
            .list_releases(ReleasesQuery {
                repo: repo.clone(),
                page,
                etag: if page == 1 { cursor.etag.clone() } else { None },
            })
            .await
            .map_err(|error| failed_on(page, error, &result))?;
        result.usage = result.usage.plus(answer.usage);
        let (releases_page, etag) = match answer.value {
            Conditional::NotModified => return Ok(result),
            Conditional::Modified { value, etag } => (value, etag),
        };
        if page == 1 {
            first_etag = etag;
        }
        let has_next = releases_page.has_next;
        so_far.page(
            releases_page.releases.len(),
            releases_page.last_page,
            has_next,
        );
        all.extend(releases_page.releases);
        on_page(so_far);
        if !has_next {
            break;
        }
        page += 1;
    }

    // Complete scan succeeded: upsert all releases, prune deleted ones, then advance cursor.
    let changed = replica::releases::upsert_releases(cache, repo, all, Newer::Strictly, true)?;
    result.changed.extend(changed);
    // Keep ETag only when all results fit on page 1 (so a new item on page 2 can't hide behind a
    // page-1 304).
    let next_cursor = Cursor {
        since: None,
        etag: if page == 1 { first_etag } else { None },
        etag_page: None,
    };
    replica::save_cursor(cache, RELEASES_READER, repo.full_name(), next_cursor)?;
    Ok(result)
}

/// Reads one repository's git tags (resolved to commit OIDs) with its own validator.
pub(crate) async fn read_tags(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let cursor = replica::load_cursor(cache, TAGS_READER, repo.full_name())?;
    let mut result = Read::default();
    let mut page: u32 = 1;
    let mut first_etag: Option<String> = None;
    let mut all = Vec::new();
    let mut so_far = SoFar::default();

    loop {
        let answer = github
            .list_tags(TagsQuery {
                repo: repo.clone(),
                page,
                etag: if page == 1 { cursor.etag.clone() } else { None },
            })
            .await
            .map_err(|error| failed_on(page, error, &result))?;
        result.usage = result.usage.plus(answer.usage);
        let (tags_page, etag) = match answer.value {
            Conditional::NotModified => return Ok(result),
            Conditional::Modified { value, etag } => (value, etag),
        };
        if page == 1 {
            first_etag = etag;
        }
        let has_next = tags_page.has_next;
        so_far.page(tags_page.tags.len(), tags_page.last_page, has_next);
        all.extend(tags_page.tags);
        on_page(so_far);
        if !has_next {
            break;
        }
        page += 1;
    }

    let changed = replica::releases::apply_tags(cache, repo, all, true)?;
    result.changed.extend(changed);
    let next_cursor = Cursor {
        since: None,
        etag: if page == 1 { first_etag } else { None },
        etag_page: None,
    };
    replica::save_cursor(cache, TAGS_READER, repo.full_name(), next_cursor)?;
    Ok(result)
}

/// Reads one repository's milestones with its own validator.
pub(crate) async fn read_milestones(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let cursor = replica::load_cursor(cache, MILESTONES_READER, repo.full_name())?;
    let mut result = Read::default();
    let mut page: u32 = 1;
    let mut first_etag: Option<String> = None;
    let mut all = Vec::new();
    let mut so_far = SoFar::default();

    loop {
        let answer = github
            .list_milestones(MilestonesQuery {
                repo: repo.clone(),
                page,
                etag: if page == 1 { cursor.etag.clone() } else { None },
            })
            .await
            .map_err(|error| failed_on(page, error, &result))?;
        result.usage = result.usage.plus(answer.usage);
        let (ms_page, etag) = match answer.value {
            Conditional::NotModified => return Ok(result),
            Conditional::Modified { value, etag } => (value, etag),
        };
        if page == 1 {
            first_etag = etag;
        }
        let has_next = ms_page.has_next;
        so_far.page(ms_page.milestones.len(), ms_page.last_page, has_next);
        all.extend(ms_page.milestones);
        on_page(so_far);
        if !has_next {
            break;
        }
        page += 1;
    }

    let changed = replica::releases::apply_milestones(cache, repo, all, true)?;
    result.changed.extend(changed);
    let next_cursor = Cursor {
        since: None,
        etag: if page == 1 { first_etag } else { None },
        etag_page: None,
    };
    replica::save_cursor(cache, MILESTONES_READER, repo.full_name(), next_cursor)?;
    Ok(result)
}

/// In-memory demand state for release comparisons and generated notes, shared between the facade
/// (non-blocking request registration) and `advance` (network execution).
#[derive(Debug, Default)]
pub(crate) struct ReleaseDemands {
    inner: Mutex<DemandInner>,
}

#[derive(Debug, Default)]
struct DemandInner {
    /// Monotonic generation bumped on every new comparison request to detect superseding.
    comparison_gen: u64,
    pending_comparison: Option<(u64, ComparisonRequest)>,
    comparisons: HashMap<String, ReleaseComparison>,
    /// Active generate-notes request (only the latest selection is kept; late results for earlier
    /// `request_id`s are discarded).
    active_notes_id: Option<String>,
    pending_notes: Option<NotesRequest>,
    notes_state: Option<ReleaseNotesState>,
}

impl ReleaseDemands {
    /// Registers an on-demand comparison request without touching the network.
    /// Returns the cache key and any immediately available (or loading) comparison state.
    pub(crate) fn request_comparison(
        &self,
        storage: &Storage,
        req: ComparisonRequest,
        now_iso: String,
    ) -> ReleaseComparison {
        let key = req.key();
        let cache_key = key.cache_key();
        let cached = storage
            .cache_reader
            .call({
                let k = key.clone();
                move |c| replica::releases::load_comparison(c, &k)
            })
            .ok()
            .flatten();

        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.comparison_gen += 1;
        let gen_id = inner.comparison_gen;

        // If we already have a Complete cached comparison and no pagination cursor was requested,
        // return it immediately without queuing network work.
        if let Some(existing) = cached.clone()
            && existing.status == DemandStatus::Complete
            && req.page_cursor.is_none()
        {
            inner.comparisons.insert(cache_key, existing.clone());
            return existing;
        }

        let initial = match cached {
            Some(mut prev) => {
                prev.status = if prev.commits.is_empty() && prev.merged_prs.is_empty() {
                    DemandStatus::Loading
                } else {
                    DemandStatus::Partial
                };
                prev
            }
            None => ReleaseComparison {
                key,
                base_tag: req.base_tag.clone(),
                base_release_id: req.base_release_id.clone(),
                target_ref: req.target_ref.clone(),
                commits: Vec::new(),
                merged_prs: Vec::new(),
                closed_issues: Vec::new(),
                milestone_candidates: Vec::new(),
                coverage: ComparisonCoverage::Complete,
                status: DemandStatus::Loading,
                next_cursor: req.page_cursor.clone(),
                updated_at: now_iso,
            },
        };
        inner.comparisons.insert(cache_key, initial.clone());
        inner.pending_comparison = Some((gen_id, req));
        initial
    }

    /// Reads the latest known comparison for `key` (in-memory or `cache.db`), never touching the
    /// network.
    pub(crate) fn get_comparison(
        &self,
        storage: &Storage,
        key: &ComparisonKey,
    ) -> Option<ReleaseComparison> {
        let cache_key = key.cache_key();
        let in_mem = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .comparisons
            .get(&cache_key)
            .cloned();
        let cached = storage
            .cache_reader
            .call({
                let k = key.clone();
                move |c| replica::releases::load_comparison(c, &k)
            })
            .ok()
            .flatten();
        // If cache.db was invalidated (e.g. a tag moved), drop stale completed in-memory entry.
        match (in_mem, cached) {
            (Some(mem), None) if mem.status == DemandStatus::Complete => None,
            (Some(mem), _) => Some(mem),
            (None, Some(c)) => Some(c),
            (None, None) => None,
        }
    }

    /// Invalidates in-memory cached comparisons when tags changed.
    pub(crate) fn invalidate_comparisons(&self) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.comparisons.clear();
    }

    /// Registers an on-demand generate-notes request without touching the network. Supersedes any
    /// previous request so a delayed response for an earlier selection is discarded.
    pub(crate) fn request_notes(&self, req: NotesRequest) -> ReleaseNotesState {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = ReleaseNotesState {
            request_id: req.request_id.clone(),
            status: DemandStatus::Loading,
            notes: None,
        };
        inner.active_notes_id = Some(req.request_id.clone());
        inner.pending_notes = Some(req);
        inner.notes_state = Some(state.clone());
        state
    }

    /// Dismisses or supersedes the current notes request (e.g. selection changed or preview
    /// dismissed) so any late response is discarded.
    pub(crate) fn cancel_notes(&self, next_request_id: Option<String>) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if next_request_id.is_none() {
            // Dismissed: no preview or error from the old request stays behind.
            inner.notes_state = None;
        }
        inner.active_notes_id = next_request_id;
        inner.pending_notes = None;
    }

    /// Returns the latest generate-notes state, if any.
    pub(crate) fn notes_state(&self) -> Option<ReleaseNotesState> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .notes_state
            .clone()
    }

    /// Whether any demand is pending (used to wake `advance` immediately).
    pub(crate) fn has_pending(&self) -> bool {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.pending_comparison.is_some() || inner.pending_notes.is_some()
    }

    /// Runs any pending comparison or generate-notes demand inside `advance`.
    pub(crate) async fn fulfill(
        &self,
        github: &dyn Github,
        storage: &Storage,
        clock: &dyn Clock,
    ) -> (Usage, Changed) {
        let mut usage = Usage::NONE;
        let mut changed = Changed::default();

        // 1. Comparison demand
        let comp_req = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner.pending_comparison.take()
        };
        if let Some((gen_id, req)) = comp_req {
            let key = req.key();
            let cache_key = key.cache_key();
            // A later page keeps the milestone candidates the first page read.
            let known_candidates = if req.page_cursor.is_some() {
                self.inner
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .comparisons
                    .get(&cache_key)
                    .map(|prev| prev.milestone_candidates.clone())
            } else {
                None
            };
            let compare_res = github
                .compare_release_commits(CompareCommitsQuery {
                    repo: req.repo.clone(),
                    base_oid: req.base_oid.clone(),
                    target_oid: req.target_oid.clone(),
                    page_cursor: req.page_cursor.clone(),
                })
                .await;

            match compare_res {
                Ok(metered) => {
                    usage = usage.plus(metered.usage);
                    let mut result = metered.value;
                    let mut milestone_candidates = known_candidates.clone().unwrap_or_default();
                    if let Some(ms_num) =
                        req.milestone_number.filter(|_| known_candidates.is_none())
                    {
                        match github
                            .list_milestone_candidates(MilestoneCandidatesQuery {
                                repo: req.repo.clone(),
                                milestone_number: ms_num,
                            })
                            .await
                        {
                            Ok(ms_metered) => {
                                usage = usage.plus(ms_metered.usage);
                                milestone_candidates = ms_metered.value;
                            }
                            Err(err) => {
                                let reason = format!("Milestone candidates unavailable: {err}");
                                result.coverage = match result.coverage {
                                    ComparisonCoverage::Complete => {
                                        ComparisonCoverage::Incomplete {
                                            reasons: vec![reason],
                                        }
                                    }
                                    ComparisonCoverage::Incomplete { mut reasons } => {
                                        reasons.push(reason);
                                        ComparisonCoverage::Incomplete { reasons }
                                    }
                                };
                            }
                        }
                    }

                    let mut inner = self
                        .inner
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    // Discard late page if superseded by a newer comparison request!
                    if inner.comparison_gen != gen_id {
                        // Superseded; drop result cleanly.
                    } else {
                        let prev = inner.comparisons.get(&cache_key).cloned();
                        let mut commits = prev
                            .as_ref()
                            .filter(|_| req.page_cursor.is_some())
                            .map(|p| p.commits.clone())
                            .unwrap_or_default();
                        let mut prs = prev
                            .as_ref()
                            .filter(|_| req.page_cursor.is_some())
                            .map(|p| p.merged_prs.clone())
                            .unwrap_or_default();
                        let mut issues = prev
                            .as_ref()
                            .filter(|_| req.page_cursor.is_some())
                            .map(|p| p.closed_issues.clone())
                            .unwrap_or_default();
                        commits.extend(result.commits);
                        prs.extend(result.merged_prs);
                        issues.extend(result.closed_issues);
                        let status = if result.next_cursor.is_some() {
                            DemandStatus::Partial
                        } else {
                            DemandStatus::Complete
                        };
                        let comparison = ReleaseComparison {
                            key,
                            base_tag: req.base_tag,
                            base_release_id: req.base_release_id,
                            target_ref: req.target_ref,
                            commits: dedup_commits(commits),
                            merged_prs: dedup_prs(prs),
                            closed_issues: dedup_issues(issues),
                            milestone_candidates,
                            coverage: result.coverage,
                            status,
                            next_cursor: result.next_cursor,
                            updated_at: clock.now().to_iso(),
                        };
                        inner
                            .comparisons
                            .insert(cache_key.clone(), comparison.clone());
                        drop(inner);
                        if let Err(err) =
                            replica::releases::save_comparison(&storage.cache, &comparison)
                        {
                            // Shown from memory, but not kept: say so instead of passing as saved.
                            let mut inner = self
                                .inner
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            if inner.comparison_gen == gen_id
                                && let Some(shown) = inner.comparisons.get_mut(&cache_key)
                            {
                                shown.status = DemandStatus::Failed {
                                    error: format!("Could not save this comparison: {err}"),
                                };
                            }
                        }
                        changed.release_comparisons.push(cache_key);
                    }
                }
                Err(err) => {
                    let mut inner = self
                        .inner
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if inner.comparison_gen == gen_id {
                        // Keep cached content intact on failure!
                        if let Some(existing) = inner.comparisons.get_mut(&cache_key) {
                            existing.status = DemandStatus::Failed {
                                error: err.to_string(),
                            };
                        }
                        changed.release_comparisons.push(cache_key);
                    }
                }
            }
        }

        // 2. Generate-notes demand
        let notes_req = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner.pending_notes.take()
        };
        if let Some(req) = notes_req {
            let req_id = req.request_id.clone();
            let res = github
                .generate_release_notes(GenerateNotesInput {
                    repo: req.repo.clone(),
                    tag_name: req.tag_name.clone(),
                    target_commitish: req.target_commitish.clone(),
                    previous_tag_name: req.previous_tag_name.clone(),
                })
                .await;
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Discard late result if selection changed while request was in flight!
            if inner.active_notes_id.as_deref() == Some(req_id.as_str()) {
                match res {
                    Ok(metered) => {
                        usage = usage.plus(metered.usage);
                        inner.notes_state = Some(ReleaseNotesState {
                            request_id: req_id.clone(),
                            status: DemandStatus::Complete,
                            notes: Some(GeneratedNotes {
                                request_id: req_id.clone(),
                                repo: req.repo,
                                tag_name: req.tag_name,
                                target_commitish: req.target_commitish,
                                previous_tag_name: req.previous_tag_name,
                                name: metered.value.name,
                                body: metered.value.body,
                            }),
                        });
                    }
                    Err(err) => {
                        inner.notes_state = Some(ReleaseNotesState {
                            request_id: req_id.clone(),
                            status: DemandStatus::Failed {
                                error: err.to_string(),
                            },
                            notes: None,
                        });
                    }
                }
                changed.release_notes.push(req_id);
            } else if let Ok(metered) = res {
                usage = usage.plus(metered.usage);
            }
        }

        (usage, changed)
    }
}
