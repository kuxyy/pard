//! Pull request list, independent head-check, and on-demand PR detail Readers (milestone 7).

use std::collections::{BTreeSet, HashSet};

use crate::actions::model::{RunConclusion, RunStatus, WorkflowJob};
use crate::db::{Storage, Writer};
use crate::github::{
    Conditional, Github, GithubError, PR_DEFAULT_PER_PAGE, PR_DETAILS_PER_BATCH,
    PR_FALLBACK_PER_PAGE, PrDetailAll, PrDetailAllQuery, PrDetailCollectionPage, PrDetailQuery,
    PullRequestsQuery, Usage,
};
use crate::model::RepoRef;
use crate::prs::{
    AuthorClass, CheckContext, CheckStepInfo, CollectionLoadState, FailedStep, PrDetailCollection,
    PrDetailDemand, RemotePullRequest, classify_pr_author,
};
use crate::replica::prs::WarmTarget;
use crate::replica::{self, Changed, Cursor, Newer};
use crate::sync::{OnPage, PartialRead, Read, SoFar, SyncError};

pub(crate) const PR_READER: &str = "pull_requests";
pub(crate) const CHECKS_READER: &str = "pr_checks";
/// The head-check Reader has one scope for the account: its reads cover every chosen repository.
pub(crate) const CHECKS_SCOPE_KEY: &str = "account";
/// The most PR ids GitHub's `nodes(ids:)` takes in one query.
const HEAD_CHECKS_PER_CALL: usize = 50;

/// Where the pull request probe's `ETag` is kept: a cursor of its own per repository, saved
/// with the list's watermark at the end of a full read.
const PR_PROBE_READER: &str = "pr_probe";

/// Pull request list Reader: pages by descending `UPDATED_AT` through the previous watermark
/// (including ties), deduplicates by ID, retries 502/504 at the same cursor with a smaller page
/// (50 → 20), and advances the durable watermark only after all required pages succeed.
///
/// It starts with a REST probe of the repository's pull requests (`ETag`): a `304` ends the
/// read for free, with no GraphQL point, so an unchanged repository costs nothing. The probe's
/// `ETag` is the one taken before the pages and is saved only with the watermark, so a change
/// made while they are read, or a read that failed part way, is read again next time.
pub(crate) async fn read_pull_requests(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let scope_key = repo.full_name();
    let probe = replica::load_cursor(cache, PR_PROBE_READER, scope_key.clone())?;
    let answer = github.probe_pull_requests(repo.clone(), probe.etag).await?;
    let mut usage = answer.usage;
    let probed_etag = match answer.value {
        Conditional::NotModified => {
            return Ok(Read {
                changed: Changed::default(),
                usage,
            });
        }
        Conditional::Modified { etag, .. } => etag,
    };

    let cursor = replica::load_cursor(cache, PR_READER, scope_key.clone())?;
    let watermark = cursor.since.clone();

    let mut after: Option<String> = None;
    let mut per_page = PR_DEFAULT_PER_PAGE;
    let mut seen_ids = HashSet::new();
    let mut collected: Vec<RemotePullRequest> = Vec::new();
    let mut newest_updated: Option<String> = watermark.clone();
    let mut so_far = SoFar::default();

    loop {
        let query = PullRequestsQuery {
            repo: repo.clone(),
            per_page,
            after: after.clone(),
        };
        let metered = match github.list_pull_requests(query).await {
            Ok(m) => m,
            Err(GithubError::GatewayTimeout(_)) if per_page > PR_FALLBACK_PER_PAGE => {
                // Retry the exact same boundary with a smaller page before backing off.
                per_page = PR_FALLBACK_PER_PAGE;
                continue;
            }
            Err(e) if usage == Usage::NONE => return Err(SyncError::Github(e)),
            Err(e) => {
                // Later pages failed: keep what the earlier ones read and spent, without moving
                // the watermark (absence from a partial read never deletes anything).
                let changed =
                    replica::prs::upsert_pull_requests(cache, collected, Newer::Strictly, true)?;
                return Err(partial(SyncError::Github(e), changed, usage));
            }
        };
        usage = usage.plus(metered.usage);
        let page = metered.value;
        let has_next = page.end_cursor.is_some();
        so_far.page(page.prs.len(), None, has_next);
        on_page(so_far);

        let mut crossed_watermark = false;
        for pr in page.prs {
            if newest_updated
                .as_deref()
                .is_none_or(|n| pr.updated_at.as_str() > n)
            {
                newest_updated = Some(pr.updated_at.clone());
            }
            if let Some(ref wm) = watermark
                && pr.updated_at.as_str() < wm.as_str()
            {
                // Strictly older than watermark: stop after this boundary, keeping all ties (`>=`).
                crossed_watermark = true;
                continue;
            }
            if seen_ids.insert(pr.node_id.clone()) {
                collected.push(pr);
            }
        }

        if crossed_watermark || !has_next {
            break;
        }
        after = page.end_cursor;
    }

    let changed = replica::prs::upsert_pull_requests(cache, collected, Newer::Strictly, true)?;
    replica::save_cursor(
        cache,
        PR_READER,
        scope_key.clone(),
        Cursor {
            since: newest_updated,
            etag: None,
            etag_page: None,
        },
    )?;
    replica::save_cursor(
        cache,
        PR_PROBE_READER,
        scope_key,
        Cursor {
            etag: probed_etag,
            ..Cursor::default()
        },
    )?;

    Ok(Read { changed, usage })
}

/// Independent head-check Reader: refreshes current heads and check rollups/contexts for viewer,
/// known-agent, and visible open PRs even when `PR.updated_at` has not moved. `nodes(ids:)` is
/// global by node id, so the open PRs of every chosen repository share batches of 50 ids: one
/// GraphQL call per 50 PRs, whatever the number of repositories.
pub(crate) async fn read_head_checks(
    github: &dyn Github,
    storage: &Storage,
    repos: &[RepoRef],
    viewer_login: Option<&str>,
    known_agents: &[String],
    visible_pr_ids: &HashSet<String>,
) -> Result<Read, SyncError> {
    let cache = &storage.cache;
    let mut open_prs = Vec::new();
    for repo in repos {
        open_prs.extend(replica::prs::read_open_prs_for_repo(cache, repo)?);
    }
    // Sorted and without duplicates, so the batches are the same from one read to the next.
    let target_ids: Vec<String> = open_prs
        .into_iter()
        .filter(|pr| {
            visible_pr_ids.contains(&pr.node_id)
                || matches!(
                    classify_pr_author(
                        &pr.author.login,
                        pr.author.is_bot,
                        viewer_login,
                        known_agents
                    ),
                    AuthorClass::Viewer | AuthorClass::Agent
                )
        })
        .map(|pr| pr.node_id)
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect();

    if target_ids.is_empty() {
        return Ok(Read::default());
    }

    let mut usage = Usage::NONE;
    let mut changed = Changed::default();

    for chunk in target_ids.chunks(HEAD_CHECKS_PER_CALL) {
        let metered = match github.read_pr_head_checks(chunk.to_vec()).await {
            Ok(metered) => metered,
            Err(e) if usage == Usage::NONE => return Err(SyncError::Github(e)),
            Err(e) => return Err(partial(SyncError::Github(e), changed, usage)),
        };
        usage = usage.plus(metered.usage);
        for head in metered.value {
            let applied = replica::prs::apply_pr_checks(
                cache,
                head.pr_id,
                head.repo.clone(),
                head.head_oid.clone(),
                Some(head.check_rollup),
                head.checks,
                true,
            )?;
            changed.extend(applied.changed);

            let steps = lookup_failed_actions_steps(github, storage, &applied.needs_steps).await;
            usage = usage.plus(steps.usage);
            changed.extend(steps.changed);
            if let Some(error) = steps.error {
                return Err(partial(error, changed, usage));
            }
        }
    }

    changed.dedup();
    Ok(Read { changed, usage })
}

/// A read that failed after some of its work was applied: what it spent and changed still
/// counts (the Scheduler takes it from `SyncError::Partial`).
fn partial(error: SyncError, mut changed: Changed, usage: Usage) -> SyncError {
    changed.dedup();
    SyncError::Partial(Box::new(PartialRead {
        error,
        read: Read { changed, usage },
        poll_interval_secs: None,
    }))
}

/// Executes one on-demand PR detail collection page. Keeps cached content on failure and discards
/// late check pages for a superseded head revision.
pub(crate) async fn read_pr_detail_demand(
    github: &dyn Github,
    storage: &Storage,
    repo: &RepoRef,
    pr_number: u64,
    demand: &PrDetailDemand,
) -> Result<(Read, CollectionLoadState), SyncError> {
    let query = PrDetailQuery {
        pr_id: demand.pr_id.clone(),
        repo: repo.clone(),
        pr_number,
        collection: demand.collection,
        after: demand.cursor.clone(),
    };
    let metered = github.read_pr_detail_collection(query).await?;
    apply_detail_page(github, storage, repo, demand, metered.value, metered.usage).await
}

/// Reads every collection's first page in one query and applies each. The states come back in
/// `PrDetailCollection::ALL` order; one collection failing to apply does not lose the others.
/// A page that was applied but whose failed-step lookup failed keeps its spend and changes.
pub(crate) async fn read_pr_detail_all(
    github: &dyn Github,
    storage: &Storage,
    repo: &RepoRef,
    pr_number: u64,
    pr_id: &str,
    expected_head_oid: &str,
) -> Result<(Read, Vec<(PrDetailCollection, CollectionLoadState)>), SyncError> {
    let all = github
        .read_pr_detail_all(PrDetailAllQuery {
            pr_id: pr_id.to_string(),
            repo: repo.clone(),
            pr_number,
        })
        .await?;
    Ok(apply_detail_all(
        github,
        storage,
        repo,
        pr_id,
        expected_head_oid,
        all.value,
        all.usage,
    )
    .await)
}

/// Applies the first page of every collection of one PR. The one query was billed once: the
/// first page carries `spent`.
async fn apply_detail_all(
    github: &dyn Github,
    storage: &Storage,
    repo: &RepoRef,
    pr_id: &str,
    expected_head_oid: &str,
    all: PrDetailAll,
    spent: Usage,
) -> (Read, Vec<(PrDetailCollection, CollectionLoadState)>) {
    let mut usage = spent;
    let mut read = Read {
        changed: Changed::default(),
        usage: Usage::NONE,
    };
    let mut states = Vec::new();
    for (collection, page) in all.pages {
        let demand = PrDetailDemand {
            pr_id: pr_id.to_string(),
            collection,
            cursor: None,
            expected_head_oid: expected_head_oid.to_string(),
        };
        let paid = std::mem::replace(&mut usage, Usage::NONE);
        match apply_detail_page(github, storage, repo, &demand, page, paid).await {
            Ok((one, state)) => {
                read.usage = read.usage.plus(one.usage);
                read.changed.extend(one.changed);
                states.push((collection, state));
            }
            Err(SyncError::Partial(partial)) => {
                let partial = *partial;
                read.usage = read.usage.plus(partial.read.usage);
                read.changed.extend(partial.read.changed);
                states.push((
                    collection,
                    CollectionLoadState::Failed {
                        error: partial.error.to_string(),
                    },
                ));
            }
            Err(error) => {
                read.usage = read.usage.plus(paid);
                states.push((
                    collection,
                    CollectionLoadState::Failed {
                        error: error.to_string(),
                    },
                ));
            }
        }
    }
    read.changed.dedup();
    (read, states)
}

/// The background warm-up of PR details: reads the whole detail of the PRs `targets` names, up
/// to [`PR_DETAILS_PER_BATCH`], in one batched query, so the PR is in `cache.db` before it is
/// opened. What it reads goes to the cache like an on-demand read, with one care: a PR that has a
/// write in flight, or that moved on while the query ran, is left as it is (ADR-0005: nothing
/// read earlier overwrites what a write just settled). Returns what it spent and changed, and how
/// many of `targets` it could not take in this batch.
pub(crate) async fn warm_pr_details(
    github: &dyn Github,
    storage: &Storage,
    targets: Vec<WarmTarget>,
) -> Result<(Read, usize), SyncError> {
    let in_flight = replica::write_queue::in_flight_among(
        &storage.state,
        targets.iter().map(|t| t.pr_id.clone()).collect(),
    )?;
    let mut batch: Vec<WarmTarget> = targets
        .into_iter()
        .filter(|t| !in_flight.contains(&t.pr_id))
        .collect();
    let rest = batch.len().saturating_sub(PR_DETAILS_PER_BATCH);
    batch.truncate(PR_DETAILS_PER_BATCH);
    if batch.is_empty() {
        return Ok((Read::default(), 0));
    }
    let answer = github
        .read_pr_details_batch(
            batch
                .iter()
                .map(|t| PrDetailAllQuery {
                    pr_id: t.pr_id.clone(),
                    repo: t.repo.clone(),
                    pr_number: t.number,
                })
                .collect(),
        )
        .await?;
    let mut read = Read {
        changed: Changed::default(),
        usage: answer.usage,
    };
    // A write may have started, or the PR moved, while the query ran.
    let in_flight_now = replica::write_queue::in_flight_among(
        &storage.state,
        batch.iter().map(|t| t.pr_id.clone()).collect(),
    )?;
    for (pr_id, all) in answer.value {
        let Some(target) = batch.iter().find(|t| t.pr_id == pr_id) else {
            continue;
        };
        let moved = replica::prs::updated_at_of(&storage.cache_reader, &pr_id)?
            .is_none_or(|now| now != target.updated_at);
        if in_flight_now.contains(&pr_id) || moved {
            continue;
        }
        let (one, states) = apply_detail_all(
            github,
            storage,
            &target.repo,
            &pr_id,
            &target.head_oid,
            all,
            Usage::NONE,
        )
        .await;
        read.usage = read.usage.plus(one.usage);
        read.changed.extend(one.changed);
        if states
            .iter()
            .all(|(_, s)| !matches!(s, CollectionLoadState::Failed { .. }))
        {
            replica::prs::stamp_detail_read(&storage.cache, &pr_id, &target.updated_at)?;
        }
    }
    read.changed.dedup();
    Ok((read, rest))
}

/// What serving one on-demand PR detail read did.
#[derive(Default)]
pub(crate) struct PrServed {
    pub(crate) read: Read,
    /// A rate limit stopped it: until when GraphQL waits. The work goes back first in line.
    pub(crate) limited: Option<(crate::clock::Timestamp, GithubError)>,
}

/// Runs one on-demand PR detail read and records its load states. Called outside `advance`: it
/// holds no lock of the scheduler (architecture rule 10).
pub(crate) async fn serve_pr_work(
    github: &dyn Github,
    storage: &Storage,
    shared: &super::shared::Shared,
    now: crate::clock::Timestamp,
    work: &super::shared::PrWork,
) -> PrServed {
    use super::shared::PrWork;
    let pr_id = work.pr_id().to_string();
    let collections: Vec<PrDetailCollection> = match work {
        PrWork::All { .. } => PrDetailCollection::ALL.to_vec(),
        PrWork::One(demand) => vec![demand.collection],
    };
    let mut out = PrServed::default();
    let meta = replica::prs::read_pull_requests_by_ids(
        &storage.cache_reader,
        std::slice::from_ref(&pr_id),
    )
    .ok()
    .and_then(|mut v| v.pop());
    let Some(pr) = meta else {
        for collection in collections {
            shared.set_pr_state(
                &pr_id,
                collection,
                CollectionLoadState::Failed {
                    error: format!("pull request {pr_id} not found in cache"),
                },
            );
        }
        // The UI reads the detail again on `changed` and leaves `Loading`.
        out.read.changed.pull_requests.push(pr_id);
        return out;
    };
    let fail = |error: &SyncError| {
        for collection in &collections {
            shared.set_pr_state(
                &pr_id,
                *collection,
                CollectionLoadState::Failed {
                    error: error.to_string(),
                },
            );
        }
    };
    let result = match work {
        PrWork::All { head_oid, .. } => {
            read_pr_detail_all(github, storage, &pr.repo, pr.number, &pr_id, head_oid).await
        }
        PrWork::One(demand) => read_pr_detail_demand(github, storage, &pr.repo, pr.number, demand)
            .await
            .map(|(read, state)| (read, vec![(demand.collection, state)])),
    };
    match result {
        Ok((read, states)) => {
            let complete = states
                .iter()
                .all(|(_, s)| !matches!(s, CollectionLoadState::Failed { .. }));
            if complete
                && matches!(work, PrWork::All { .. })
                && let Err(error) =
                    replica::prs::stamp_detail_read(&storage.cache, &pr_id, &pr.updated_at)
            {
                fail(&error.into());
            } else {
                for (collection, state) in &states {
                    shared.set_pr_state(&pr_id, *collection, state.clone());
                }
            }
            out.read = read;
            // The load states changed too: the UI reads the detail again. A late page for a
            // superseded head was discarded (`Idle`): nothing changed.
            if !states
                .iter()
                .all(|(_, s)| matches!(s, CollectionLoadState::Idle))
            {
                out.read.changed.pull_requests.push(pr_id);
            }
        }
        // The page was applied but a failed-step lookup after it failed (REST): what it spent
        // and changed counts, and the steps are looked up again at a later read.
        Err(SyncError::Partial(partial)) => {
            let partial = *partial;
            fail(&partial.error);
            out.read = partial.read;
            out.read.changed.pull_requests.push(pr_id);
        }
        Err(SyncError::Github(GithubError::RateLimited {
            retry_after_secs,
            reset_at,
        })) => {
            // GraphQL waits; the work stays first in line and keeps `Loading`.
            let until = super::budget::rate_limit_wait(now, retry_after_secs, reset_at);
            out.limited = Some((
                until,
                GithubError::RateLimited {
                    retry_after_secs,
                    reset_at,
                },
            ));
        }
        Err(error) => {
            fail(&error);
            out.read.changed.pull_requests.push(pr_id);
        }
    }
    out.read.changed.dedup();
    out
}

/// Stores one collection's page.
async fn apply_detail_page(
    github: &dyn Github,
    storage: &Storage,
    repo: &RepoRef,
    demand: &PrDetailDemand,
    page: PrDetailCollectionPage,
    spent: Usage,
) -> Result<(Read, CollectionLoadState), SyncError> {
    let cache = &storage.cache;
    let mut usage = spent;
    let mut changed = Changed::default();

    if demand.collection == PrDetailCollection::Checks {
        // Discard a page for a head other than the one asked about, or than the current one:
        // either way it is a late page for a superseded revision.
        let current_head = replica::prs::current_head_oid(cache, &demand.pr_id)?;
        let superseded = |head: &str| !head.is_empty() && head != page.head_oid;
        if superseded(&demand.expected_head_oid) || current_head.as_deref().is_some_and(superseded)
        {
            return Ok((Read { changed, usage }, CollectionLoadState::Idle));
        }
    }

    if let Some(body) = page.body {
        let pr_id = demand.pr_id.clone();
        cache.call(move |c| {
            c.execute(
                "UPDATE pull_request SET body = ?2 WHERE node_id = ?1",
                rusqlite::params![pr_id, body],
            )?;
            Ok(())
        })?;
        changed.pull_requests.push(demand.pr_id.clone());
    }

    if let Some(closing_ids) = page.closing_issue_ids {
        let pr_id = demand.pr_id.clone();
        cache.call(move |c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM linked_pr WHERE pr_id = ?1", [&pr_id])?;
            {
                let mut ins = tx.prepare_cached(
                    "INSERT OR IGNORE INTO linked_pr (issue_id, pr_id) VALUES (?1, ?2)",
                )?;
                for issue_id in closing_ids {
                    ins.execute(rusqlite::params![issue_id, &pr_id])?;
                }
            }
            tx.commit()?;
            Ok(())
        })?;
        changed.pull_requests.push(demand.pr_id.clone());
    }

    match demand.collection {
        PrDetailCollection::Reviews => {
            changed.extend(replica::prs::apply_pr_reviews(
                cache,
                demand.pr_id.clone(),
                page.reviews,
            )?);
        }
        PrDetailCollection::Comments => {
            changed.extend(replica::prs::apply_pr_comments(
                cache,
                demand.pr_id.clone(),
                page.comments,
            )?);
        }
        PrDetailCollection::Timeline => {
            changed.extend(replica::prs::apply_pr_timeline(
                cache,
                demand.pr_id.clone(),
                page.timeline,
            )?);
        }
        PrDetailCollection::Files => {
            // The whole list in one page: files gone from it are gone from the PR.
            let complete = demand.cursor.is_none() && page.end_cursor.is_none();
            changed.extend(replica::prs::apply_pr_files(
                cache,
                demand.pr_id.clone(),
                page.files,
                complete,
            )?);
        }
        PrDetailCollection::Checks => {
            // Discard late pages for a superseded head revision.
            let applied = replica::prs::apply_pr_checks(
                cache,
                demand.pr_id.clone(),
                repo.clone(),
                page.head_oid,
                None,
                page.checks,
                false,
            )?;
            changed.extend(applied.changed);

            let steps = lookup_failed_actions_steps(github, storage, &applied.needs_steps).await;
            usage = usage.plus(steps.usage);
            changed.extend(steps.changed);
            if let Some(error) = steps.error {
                return Err(partial(error, changed, usage));
            }
        }
    }

    changed.dedup();
    let load_state = match page.end_cursor {
        Some(next_cursor) => CollectionLoadState::Partial {
            next_cursor: Some(next_cursor),
        },
        None => CollectionLoadState::Complete,
    };
    Ok((Read { changed, usage }, load_state))
}

/// What the step lookups of one read did. `error` is a transient failure (a rate limit, the
/// network): the checks it left keep `Pending` and are looked up at a later read.
#[derive(Default)]
struct StepLookups {
    usage: Usage,
    changed: Changed,
    error: Option<SyncError>,
}

/// Fills the failed steps of failed Actions checks whose step info is still `Pending` once
/// stored (`apply_pr_checks` keeps a lookup already done). A job the Actions Readers already
/// read to completion answers from `cache.db` without a call; else one REST call per job.
async fn lookup_failed_actions_steps(
    github: &dyn Github,
    storage: &Storage,
    checks: &[CheckContext],
) -> StepLookups {
    let mut out = StepLookups::default();
    for check in checks {
        if let Err(error) = lookup_one(github, storage, check, &mut out).await {
            out.error = Some(error);
            break;
        }
    }
    out
}

async fn lookup_one(
    github: &dyn Github,
    storage: &Storage,
    check: &CheckContext,
    out: &mut StepLookups,
) -> Result<(), SyncError> {
    if !check.is_failed() || !matches!(check.step_info, CheckStepInfo::Pending) {
        return Ok(());
    }
    let Some(job) = check.actions_job.clone() else {
        return Ok(());
    };
    let cached = storage
        .cache_reader
        .call(|c| crate::actions::storage::find_job(c, &job.repo, job.run_id, job.job_id))?;
    let step_info = match cached.filter(|j| j.status == RunStatus::Completed) {
        Some(done) => steps_from_job(&done),
        None => match github.read_actions_job_steps(job).await {
            Ok(metered) => {
                out.usage = out.usage.plus(metered.usage);
                if metered.value.is_empty() {
                    CheckStepInfo::MissingSteps
                } else {
                    CheckStepInfo::Available {
                        failed_steps: metered.value,
                    }
                }
            }
            // Worth trying again later: the check stays `Pending`.
            Err(
                e @ (GithubError::RateLimited { .. }
                | GithubError::Network(_)
                | GithubError::GatewayTimeout(_)
                | GithubError::NoAnswer(_)
                | GithubError::Unauthorized),
            ) => return Err(SyncError::Github(e)),
            Err(e) => CheckStepInfo::Failed {
                error: e.to_string(),
            },
        },
    };
    out.changed.extend(replica::prs::apply_check_step_info(
        &storage.cache,
        check.repo.clone(),
        check.head_oid.clone(),
        check.context_key.clone(),
        step_info,
    )?);
    Ok(())
}

/// The failed steps of a completed job the Actions Readers stored, as a REST lookup gives them.
fn steps_from_job(job: &WorkflowJob) -> CheckStepInfo {
    let failed_steps: Vec<FailedStep> = job
        .steps
        .iter()
        .filter_map(|step| {
            let conclusion = step.conclusion?;
            matches!(
                conclusion,
                RunConclusion::Failure | RunConclusion::TimedOut | RunConclusion::Cancelled
            )
            .then(|| FailedStep {
                name: step.name.clone(),
                number: step.number,
                conclusion: conclusion.as_str().to_string(),
            })
        })
        .collect();
    if failed_steps.is_empty() {
        CheckStepInfo::MissingSteps
    } else {
        CheckStepInfo::Available { failed_steps }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::model::JobStep;
    use crate::clock::Timestamp;
    use crate::github::FakeGithub;
    use crate::prs::{ActionsJobRef, CheckKind, CheckRetryCapability, check_run_context_key};

    fn repo() -> RepoRef {
        RepoRef::new("kuxyy", "pard")
    }

    fn check() -> CheckContext {
        CheckContext {
            repo: repo(),
            head_oid: "sha_1".into(),
            context_key: check_run_context_key("31"),
            kind: CheckKind::CheckRun,
            name: "CI / test".into(),
            status: "completed".into(),
            conclusion: "failure".into(),
            details_url: None,
            provider: "GitHub Actions".into(),
            check_run_id: Some(31),
            check_suite_id: None,
            actions_job: Some(ActionsJobRef {
                repo: repo(),
                run_id: 30,
                job_id: 31,
                check_suite_id: None,
            }),
            step_info: CheckStepInfo::Pending,
            retry_capability: CheckRetryCapability::ActionsRun { run_id: 30 },
            updated_at: "2026-12-12T10:00:00Z".into(),
            started_at: None,
            completed_at: None,
        }
    }

    fn step(number: u32, name: &str, conclusion: RunConclusion) -> JobStep {
        JobStep {
            number,
            name: name.into(),
            status: RunStatus::Completed,
            conclusion: Some(conclusion),
            started_at: None,
            completed_at: None,
        }
    }

    /// Pull request `number` of `repo()`, by someone else, updated at `minute` of 2026-12-09.
    fn pr(number: u64, minute: u32) -> RemotePullRequest {
        use crate::prs::{
            CheckRollupState, MergeEligibility, MergeMethod, PrAuthor, PrState, ReviewDecision,
        };
        RemotePullRequest {
            node_id: format!("PR_{number}"),
            repo: repo(),
            repo_id: "R_pard".into(),
            number,
            title: format!("PR #{number}"),
            body: String::new(),
            author: PrAuthor {
                login: "someone".into(),
                avatar_url: String::new(),
                is_bot: false,
            },
            labels: Vec::new(),
            state: PrState::Open,
            is_draft: false,
            head_oid: format!("sha_{number}"),
            head_ref_name: format!("feat/{number}"),
            head_ref_id: Some(format!("REF_{number}")),
            head_repo: Some(repo()),
            head_repo_id: Some("R_pard".into()),
            base_ref_name: "main".into(),
            is_head_default_branch: false,
            head_branch_deleted: false,
            default_merge_method: MergeMethod::Squash,
            review_decision: ReviewDecision::None,
            requested_reviewers: Vec::new(),
            check_rollup: CheckRollupState::Success,
            merge_eligibility: MergeEligibility::Mergeable,
            closing_issue_ids: Vec::new(),
            url: String::new(),
            created_at: "2026-12-09T00:00:00Z".into(),
            updated_at: format!("2026-12-09T00:{minute:02}:00Z"),
            merged_at: None,
            closed_at: None,
        }
    }

    /// A GitHub with `prs` pull requests in `repo()`, and a clock an hour after them for writes.
    fn github_with_prs(prs: u64) -> FakeGithub {
        let github = FakeGithub::signed_in("octo");
        github.set_clock(std::sync::Arc::new(crate::clock::FakeClock::at(Timestamp(
            1_796_778_000_000, // 2026-12-09 01:00 UTC
        ))));
        github.put_repo(repo());
        for n in 1..=prs {
            github.put_pr(pr(n, u32::try_from(n).unwrap()));
        }
        github
    }

    async fn read_prs(github: &FakeGithub, storage: &Storage) -> Result<Read, SyncError> {
        read_pull_requests(github, &storage.cache, &repo(), &|_| {}).await
    }

    fn list_calls(github: &FakeGithub) -> usize {
        github.count_calls_since(0, |c| c == "list_pull_requests")
    }

    const PROBE_AND_ONE_PAGE: Usage = Usage {
        rest_requests: 1,
        graphql_points: 1,
    };

    /// Issue #29: the probe answers `304` for free while no pull request changed, so the
    /// GraphQL list is read only after a change.
    #[tokio::test]
    async fn the_first_read_probes_then_lists_and_an_unchanged_repeat_is_free() {
        let storage = Storage::open_in_memory().unwrap();
        let github = github_with_prs(3);

        let first = read_prs(&github, &storage).await.unwrap();
        assert_eq!(first.changed.pull_requests.len(), 3);
        assert_eq!(
            first.usage, PROBE_AND_ONE_PAGE,
            "the probe's 200, then one page"
        );
        assert_eq!(
            github.calls(),
            ["probe_pull_requests", "list_pull_requests"]
        );

        for _ in 0..3 {
            let idle = read_prs(&github, &storage).await.unwrap();
            assert!(idle.changed.is_empty());
            assert_eq!(idle.usage, Usage::NONE, "a 304 is free");
        }
        assert_eq!(list_calls(&github), 1, "no GraphQL read while unchanged");
    }

    /// Every kind of pull request change moves its `updated_at` on GitHub, and with it the
    /// probe's `ETag`: each one is read, and the read after it is free again.
    #[tokio::test]
    async fn every_pull_request_change_is_read_after_the_probe() {
        use crate::github::{MergePrRequest, NewPrReview};
        use crate::prs::{MergeMethod, PrState, ReviewEvent};

        let storage = Storage::open_in_memory().unwrap();
        let github = github_with_prs(3);
        read_prs(&github, &storage).await.unwrap();

        let mut edited = pr(2, 30);
        edited.title = "Edited on GitHub".into();
        let mut closed = pr(3, 31);
        closed.state = PrState::Closed;
        closed.closed_at = Some(closed.updated_at.clone());
        // A new pull request, an edit, a close.
        for changed in [pr(4, 20), edited, closed] {
            let id = changed.node_id.clone();
            github.put_pr(changed);
            let read = read_prs(&github, &storage).await.unwrap();
            assert_eq!(read.changed.pull_requests, [id]);
            assert_eq!(read.usage, PROBE_AND_ONE_PAGE);
            assert_eq!(
                read_prs(&github, &storage).await.unwrap().usage,
                Usage::NONE
            );
        }

        github.set_pr_draft("PR_1".into(), true).await.unwrap();
        let drafted = read_prs(&github, &storage).await.unwrap();
        assert_eq!(drafted.changed.pull_requests, ["PR_1"]);
        assert_eq!(
            read_prs(&github, &storage).await.unwrap().usage,
            Usage::NONE
        );

        github
            .submit_pr_review(NewPrReview {
                pr_id: "PR_2".into(),
                head_oid: "sha_2".into(),
                event: ReviewEvent::Approve,
                body: String::new(),
            })
            .await
            .unwrap();
        let reviewed = read_prs(&github, &storage).await.unwrap();
        assert_eq!(reviewed.changed.pull_requests, ["PR_2"]);
        assert_eq!(
            read_prs(&github, &storage).await.unwrap().usage,
            Usage::NONE
        );

        github
            .merge_pr(MergePrRequest {
                pr_id: "PR_4".into(),
                expected_head_oid: "sha_4".into(),
                method: MergeMethod::Squash,
            })
            .await
            .unwrap();
        let merged = read_prs(&github, &storage).await.unwrap();
        assert_eq!(merged.changed.pull_requests, ["PR_4"]);
        assert_eq!(
            read_prs(&github, &storage).await.unwrap().usage,
            Usage::NONE
        );
    }

    /// A check finishing does not move `PR.updatedAt` on GitHub (api-proof.md › Part 2), so it
    /// does not move the probe either: the head-check Reader covers it.
    #[tokio::test]
    async fn a_check_finishing_leaves_the_probe_unchanged() {
        let storage = Storage::open_in_memory().unwrap();
        let github = github_with_prs(1);
        read_prs(&github, &storage).await.unwrap();

        let mut failing = pr(1, 1);
        failing.check_rollup = crate::prs::CheckRollupState::Failure;
        github.put_pr(failing);
        github.put_pr_checks(repo(), "sha_1", vec![check()]);

        let read = read_prs(&github, &storage).await.unwrap();
        assert_eq!(read.usage, Usage::NONE);
        assert_eq!(list_calls(&github), 1);
    }

    #[tokio::test]
    async fn an_empty_repository_is_free_until_its_first_pull_request() {
        let storage = Storage::open_in_memory().unwrap();
        let github = github_with_prs(0);

        let first = read_prs(&github, &storage).await.unwrap();
        assert!(first.changed.is_empty());
        assert_eq!(first.usage, PROBE_AND_ONE_PAGE);
        for _ in 0..2 {
            assert_eq!(
                read_prs(&github, &storage).await.unwrap().usage,
                Usage::NONE
            );
        }

        github.put_pr(pr(1, 5));
        let opened = read_prs(&github, &storage).await.unwrap();
        assert_eq!(opened.changed.pull_requests, ["PR_1"]);
        assert_eq!(opened.usage, PROBE_AND_ONE_PAGE);
    }

    /// The probe's `ETag` is saved only with the watermark: a list that fails after a `200`
    /// keeps the probe's spend, and the next read lists again instead of answering `304`.
    #[tokio::test]
    async fn a_list_that_fails_after_the_probe_is_retried_by_the_next_read() {
        let storage = Storage::open_in_memory().unwrap();
        let github = github_with_prs(2);
        read_prs(&github, &storage).await.unwrap();
        let saved =
            replica::load_cursor(&storage.cache, PR_PROBE_READER, repo().full_name()).unwrap();

        github.put_pr(pr(3, 10));
        // Every page size fails with 502/504, the smaller retry included.
        github.fail_pr_page_over(repo(), 0);
        match read_prs(&github, &storage).await {
            Err(SyncError::Partial(partial)) => {
                assert!(matches!(
                    partial.error,
                    SyncError::Github(GithubError::GatewayTimeout(_))
                ));
                assert_eq!(
                    partial.read.usage,
                    Usage::rest(1),
                    "the probe's 200 still counts"
                );
                assert!(partial.read.changed.is_empty());
            }
            other => panic!("expected a partial read, got {other:?}"),
        }
        assert_eq!(
            replica::load_cursor(&storage.cache, PR_PROBE_READER, repo().full_name()).unwrap(),
            saved,
            "the probe cursor did not move"
        );

        github.fail_pr_page_over(repo(), 100);
        let retried = read_prs(&github, &storage).await.unwrap();
        assert_eq!(retried.changed.pull_requests, ["PR_3"]);
        assert_eq!(retried.usage, PROBE_AND_ONE_PAGE);
        assert_eq!(
            read_prs(&github, &storage).await.unwrap().usage,
            Usage::NONE
        );
    }

    /// The probe's `ETag` is the one taken before the pages, so a change made while they are
    /// read is seen by the next read.
    #[tokio::test]
    async fn a_change_made_during_the_list_is_seen_by_the_next_read() {
        let storage = Storage::open_in_memory().unwrap();
        let github = github_with_prs(2);
        read_pull_requests(&github, &storage.cache, &repo(), &|_| {
            github.put_pr(pr(1, 40));
        })
        .await
        .unwrap();

        let next = read_prs(&github, &storage).await.unwrap();
        assert_eq!(next.changed.pull_requests, ["PR_1"]);
    }

    /// The Actions Readers already hold the completed job: its failed steps come from
    /// `cache.db`, with no call.
    #[tokio::test]
    async fn a_completed_job_in_the_cache_answers_without_a_call() {
        let storage = Storage::open_in_memory().unwrap();
        let github = FakeGithub::signed_in("kuxyy");
        let job = WorkflowJob {
            id: 31,
            run_id: 30,
            run_attempt: 1,
            repo: repo(),
            name: "test".into(),
            status: RunStatus::Completed,
            conclusion: Some(RunConclusion::Failure),
            started_at: None,
            completed_at: None,
            html_url: String::new(),
            steps: vec![
                step(1, "Checkout", RunConclusion::Success),
                step(2, "Run cargo test", RunConclusion::Failure),
            ],
        };
        crate::actions::storage::upsert_jobs(
            &storage.cache,
            repo(),
            30,
            1,
            vec![job],
            Timestamp(0),
        )
        .unwrap();
        let c = check();
        let key = c.context_key.clone();
        storage
            .cache
            .call(move |conn| {
                conn.execute(
                    "INSERT INTO check_context (repo, head_oid, context_key, kind, name, status,
                        conclusion, provider, step_info, retry_capability, updated_at)
                     VALUES ('kuxyy/pard', 'sha_1', ?1, 'check_run', 'CI / test', 'completed',
                        'failure', 'GitHub Actions', '\"Pending\"', '\"Unsupported\"', '')",
                    [key],
                )?;
                Ok(())
            })
            .unwrap();

        let out = lookup_failed_actions_steps(&github, &storage, &[c]).await;
        assert!(out.error.is_none());
        assert_eq!(out.usage, Usage::NONE);
        assert_eq!(
            github.count_calls_since(0, |c| c == "read_actions_job_steps"),
            0
        );
        let stored =
            replica::prs::read_checks_for_head(&storage.cache_reader, &repo(), "sha_1").unwrap();
        assert_eq!(
            stored[0].step_info,
            CheckStepInfo::Available {
                failed_steps: vec![FailedStep {
                    name: "Run cargo test".into(),
                    number: 2,
                    conclusion: "failure".into(),
                }],
            }
        );
    }
}
