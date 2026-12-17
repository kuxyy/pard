//! Sync Readers and on-demand runners for Milestone 10 (Releases, Tags, Milestones, Comparisons
//! and Generate-Notes).
//!
//! - Releases, tags and milestones are read independently on a long interval with separate
//!   `If-None-Match` validators (`read_cursor`), one per page. When every page answers `304`, rows
//!   are preserved at 0 cost.
//! - Watermarks advance and missing rows are pruned only after all pages succeed.
//! - On-demand comparisons and generate-notes run inside `advance`, expose loading/partial/complete/
//!   failed states, keep cached content on failure, and discard late responses for superseded
//!   targets or selections.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

use crate::clock::Clock;
use crate::db::{Storage, Writer};
use crate::github::{
    CompareCommitsQuery, Conditional, GenerateNotesInput, Github, GithubError, MILESTONES_PER_PAGE,
    Metered, MilestoneCandidatesQuery, MilestonesPage, MilestonesQuery, RELEASES_PER_PAGE,
    RateResource, ReleasesPage, ReleasesQuery, TAGS_PER_PAGE, TagsPage, TagsQuery, Usage,
};
use crate::model::RepoRef;
use crate::releases::{
    ComparisonCoverage, ComparisonKey, ComparisonRequest, DemandStatus, GeneratedNotes,
    NotesRequest, ReleaseCommit, ReleaseComparison, ReleaseNotesState, RemoteRelease,
    RepoMilestone, Tag, dedup_issues, dedup_prs,
};
use crate::replica::{self, Changed, Cursor, Newer};

use super::budget::{Holds, rate_limit_wait};
use super::{Fulfilled, OnPage, PartialRead, Read, SoFar, SyncError};

pub(crate) const RELEASES_READER: &str = "releases";
pub(crate) const TAGS_READER: &str = "tags";
pub(crate) const MILESTONES_READER: &str = "milestones";

/// A page that failed: once earlier pages spent something, that still counts (`Partial`); the
/// rows are only applied once every page arrived, so nothing changed yet.
fn failed(error: GithubError, so_far: &Read) -> SyncError {
    if so_far.usage == Usage::NONE {
        error.into()
    } else {
        SyncError::Partial(Box::new(PartialRead {
            error: error.into(),
            read: Read {
                changed: Changed::default(),
                usage: so_far.usage,
            },
            poll_interval_secs: None,
        }))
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

/// Stores one `ETag` per page in `Cursor.etag`: a single page keeps its raw `ETag`, several pages
/// become a JSON array. An HTTP `ETag` starts with `"` or `W/"`, never `[`, so the two never mix.
pub(crate) fn encode_page_etags(etags: &[String]) -> Option<String> {
    match etags {
        [] => None,
        [one] => Some(one.clone()),
        many => serde_json::to_string(many).ok(),
    }
}

/// Reads back what [`encode_page_etags`] stored. Anything unreadable means no `ETag`s, so the
/// next read is a full scan.
pub(crate) fn decode_page_etags(saved: Option<&str>) -> Vec<String> {
    match saved {
        None | Some("") => Vec::new(),
        Some(json) if json.starts_with('[') => serde_json::from_str(json).unwrap_or_default(),
        Some(one) => vec![one.to_string()],
    }
}

/// One page of a REST list read by a Reader here.
trait ListPage {
    type Item;
    /// The page's items, whether another page follows, and GitHub's last page if it said.
    fn into_parts(self) -> (Vec<Self::Item>, bool, Option<u32>);
}

impl ListPage for ReleasesPage {
    type Item = RemoteRelease;
    fn into_parts(self) -> (Vec<RemoteRelease>, bool, Option<u32>) {
        (self.releases, self.has_next, self.last_page)
    }
}

impl ListPage for TagsPage {
    type Item = Tag;
    fn into_parts(self) -> (Vec<Tag>, bool, Option<u32>) {
        (self.tags, self.has_next, self.last_page)
    }
}

impl ListPage for MilestonesPage {
    type Item = RepoMilestone;
    fn into_parts(self) -> (Vec<RepoMilestone>, bool, Option<u32>) {
        (self.milestones, self.has_next, self.last_page)
    }
}

/// A complete list and the `ETag`s to save for it.
struct Scan<T> {
    items: Vec<T>,
    etag: Option<String>,
}

/// Reads every page of a list with one saved `ETag` per page (Issue #31, Proof D).
///
/// With saved `ETag`s for pages `1..=N`, it probes those pages: when all answer `304` the list did
/// not change and this returns `None` at 0 cost. A list that grew onto page `N + 1` had to fill
/// page `N` first, so page `N` cannot answer `304` then. It never probes a page past the last, which
/// `/releases` answers with a paid `422`.
///
/// When page `k` changed, it re-reads pages `1..k` (their items are needed, since the cache
/// replaces the whole list), keeps page `k`, and reads on until the last page. The `ETag`s are kept
/// only when every page sent one and the last page has room left: on an exact multiple of
/// `per_page`, a new item would land on a page nobody probes.
async fn read_pages<P, F, Fut>(
    fetch: F,
    saved: Option<&str>,
    per_page: usize,
    result: &mut Read,
    on_page: OnPage<'_>,
) -> Result<Option<Scan<P::Item>>, SyncError>
where
    P: ListPage,
    F: Fn(u32, Option<String>) -> Fut,
    Fut: Future<Output = Result<Metered<Conditional<P>>, GithubError>>,
{
    let mut changed: Option<(u32, P, Option<String>)> = None;
    let saved = decode_page_etags(saved);
    for (page, etag) in (1u32..).zip(saved.iter()) {
        let answer = fetch(page, Some(etag.clone()))
            .await
            .map_err(|error| failed(error, result))?;
        result.usage = result.usage.plus(answer.usage);
        if let Conditional::Modified { value, etag } = answer.value {
            changed = Some((page, value, etag));
            break;
        }
    }
    if !saved.is_empty() && changed.is_none() {
        return Ok(None);
    }

    let mut items = Vec::new();
    let mut etags = Vec::new();
    let mut so_far = SoFar::default();
    let mut page: u32 = 1;
    let last_len = loop {
        let (value, etag) = match changed.take() {
            Some((at, value, etag)) if at == page => (value, etag),
            pending => {
                changed = pending;
                let answer = fetch(page, None)
                    .await
                    .map_err(|error| failed(error, result))?;
                result.usage = result.usage.plus(answer.usage);
                match answer.value {
                    Conditional::Modified { value, etag } => (value, etag),
                    Conditional::NotModified => {
                        let error = GithubError::Unexpected(format!(
                            "page {page} answered 304 without If-None-Match"
                        ));
                        return Err(failed(error, result));
                    }
                }
            }
        };
        let (page_items, has_next, last_page) = value.into_parts();
        so_far.page(page_items.len(), last_page, has_next);
        let page_len = page_items.len();
        etags.push(etag);
        items.extend(page_items);
        on_page(so_far);
        // A re-read page before `k` that is now the last drops the stale page `k` (the list shrank).
        if !has_next {
            break page_len;
        }
        page += 1;
    };

    let etag = match etags.into_iter().collect::<Option<Vec<String>>>() {
        Some(etags) if last_len < per_page => encode_page_etags(&etags),
        _ => None,
    };
    Ok(Some(Scan { items, etag }))
}

/// Saves the cursor of a list Reader: only its per-page `ETag`s.
fn save_etags(
    cache: &Writer,
    reader: &'static str,
    repo: &RepoRef,
    etag: Option<String>,
) -> Result<(), SyncError> {
    let next_cursor = Cursor {
        since: None,
        etag,
        etag_page: None,
    };
    replica::save_cursor(cache, reader, repo.full_name(), next_cursor)?;
    Ok(())
}

/// Reads one repository's releases (including drafts) with per-page `If-None-Match` `ETag`s.
pub(crate) async fn read_releases(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let cursor = replica::load_cursor(cache, RELEASES_READER, repo.full_name())?;
    let mut result = Read::default();
    let fetch = |page, etag| {
        github.list_releases(ReleasesQuery {
            repo: repo.clone(),
            page,
            etag,
        })
    };
    let Some(scan) = read_pages(
        fetch,
        cursor.etag.as_deref(),
        RELEASES_PER_PAGE,
        &mut result,
        on_page,
    )
    .await?
    else {
        return Ok(result);
    };
    // Complete scan succeeded: upsert all releases, prune deleted ones, then advance cursor.
    let changed =
        replica::releases::upsert_releases(cache, repo, scan.items, Newer::Strictly, true)?;
    result.changed.extend(changed);
    save_etags(cache, RELEASES_READER, repo, scan.etag)?;
    Ok(result)
}

/// Reads one repository's git tags (resolved to commit OIDs) with its own per-page validators.
pub(crate) async fn read_tags(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let cursor = replica::load_cursor(cache, TAGS_READER, repo.full_name())?;
    let mut result = Read::default();
    let fetch = |page, etag| {
        github.list_tags(TagsQuery {
            repo: repo.clone(),
            page,
            etag,
        })
    };
    let Some(scan) = read_pages(
        fetch,
        cursor.etag.as_deref(),
        TAGS_PER_PAGE,
        &mut result,
        on_page,
    )
    .await?
    else {
        return Ok(result);
    };
    let changed = replica::releases::apply_tags(cache, repo, scan.items, true)?;
    result.changed.extend(changed);
    save_etags(cache, TAGS_READER, repo, scan.etag)?;
    Ok(result)
}

/// Reads one repository's milestones with its own per-page validators.
pub(crate) async fn read_milestones(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let cursor = replica::load_cursor(cache, MILESTONES_READER, repo.full_name())?;
    let mut result = Read::default();
    let fetch = |page, etag| {
        github.list_milestones(MilestonesQuery {
            repo: repo.clone(),
            page,
            etag,
        })
    };
    let Some(scan) = read_pages(
        fetch,
        cursor.etag.as_deref(),
        MILESTONES_PER_PAGE,
        &mut result,
        on_page,
    )
    .await?
    else {
        return Ok(result);
    };
    let changed = replica::releases::apply_milestones(cache, repo, scan.items, true)?;
    result.changed.extend(changed);
    save_etags(cache, MILESTONES_READER, repo, scan.etag)?;
    Ok(result)
}

/// The limits a comparison spends: the compare and the per-commit pull request reads are REST,
/// and the issues the pull requests close are GraphQL (`github/real/releases.rs`).
const COMPARISON_SPENDS: [RateResource; 2] = [RateResource::Rest, RateResource::Graphql];
/// The limit a generate-notes request spends: one REST call.
const NOTES_SPENDS: [RateResource; 1] = [RateResource::Rest];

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

    /// Runs any pending comparison or generate-notes demand inside `advance`, unless `holds`
    /// says the limits it spends are held: then it stays pending, its state `Loading`. A read
    /// that answers a rate limit waits the same way instead of failing.
    pub(crate) async fn fulfill(
        &self,
        github: &dyn Github,
        storage: &Storage,
        clock: &dyn Clock,
        holds: &Holds,
    ) -> Fulfilled {
        let now = clock.now();
        let mut usage = Usage::NONE;
        let mut changed = Changed::default();
        let mut limited = Holds::default();

        // 1. Comparison demand
        let comp_req = if holds.of(&COMPARISON_SPENDS).is_some() {
            None
        } else {
            self.inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .pending_comparison
                .take()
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
                Err(GithubError::RateLimited {
                    retry_after_secs,
                    reset_at,
                }) => {
                    // The compare call is REST. The demand waits, `Loading`, unless a newer
                    // comparison was asked for meanwhile.
                    limited.hold(
                        RateResource::Rest,
                        rate_limit_wait(now, retry_after_secs, reset_at),
                    );
                    let mut inner = self
                        .inner
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if inner.comparison_gen == gen_id {
                        inner.pending_comparison = Some((gen_id, req));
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
        let notes_req = if holds.of(&NOTES_SPENDS).is_some() || limited.of(&NOTES_SPENDS).is_some()
        {
            None
        } else {
            self.inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .pending_notes
                .take()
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
                    Err(GithubError::RateLimited {
                        retry_after_secs,
                        reset_at,
                    }) => {
                        limited.hold(
                            RateResource::Rest,
                            rate_limit_wait(now, retry_after_secs, reset_at),
                        );
                        inner.pending_notes = Some(req);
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

        let (comparison_waits, notes_waits) = {
            let inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                inner.pending_comparison.is_some(),
                inner.pending_notes.is_some(),
            )
        };
        let held = |spends: &[RateResource]| holds.of(spends).max(limited.of(spends));
        let wake = [
            comparison_waits.then(|| held(&COMPARISON_SPENDS)).flatten(),
            notes_waits.then(|| held(&NOTES_SPENDS)).flatten(),
        ]
        .into_iter()
        .flatten()
        .min();
        Fulfilled {
            usage,
            changed,
            limited,
            wake,
        }
    }
}
