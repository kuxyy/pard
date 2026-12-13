//! Pull request list, independent head-check, and on-demand PR detail Readers (milestone 7).

use std::collections::HashSet;

use crate::db::Writer;
use crate::github::{
    Github, GithubError, PR_DEFAULT_PER_PAGE, PR_FALLBACK_PER_PAGE, PrDetailQuery,
    PullRequestsQuery, Usage,
};
use crate::model::RepoRef;
use crate::prs::{
    AuthorClass, CheckContext, CheckStepInfo, CollectionLoadState, PrDetailCollection,
    PrDetailDemand, RemotePullRequest, classify_pr_author,
};
use crate::replica::{self, Changed, Cursor, Newer};
use crate::sync::{OnPage, Read, SoFar, SyncError};

pub(crate) const PR_READER: &str = "pull_requests";
pub(crate) const CHECKS_READER: &str = "pr_checks";

/// Pull request list Reader: pages by descending `UPDATED_AT` through the previous watermark
/// (including ties), deduplicates by ID, retries 502/504 at the same cursor with a smaller page
/// (50 → 20), and advances the durable watermark only after all required pages succeed.
pub(crate) async fn read_pull_requests(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    on_page: OnPage<'_>,
) -> Result<Read, SyncError> {
    let scope_key = repo.full_name();
    let cursor = replica::load_cursor(cache, PR_READER, scope_key.clone())?;
    let watermark = cursor.since.clone();

    let mut after: Option<String> = None;
    let mut per_page = PR_DEFAULT_PER_PAGE;
    let mut usage = Usage::NONE;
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
            Err(e) => return Err(SyncError::Github(e)),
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
        scope_key,
        Cursor {
            since: newest_updated,
            etag: None,
            etag_page: None,
        },
    )?;

    Ok(Read { changed, usage })
}

/// Independent head-check Reader: refreshes current heads and check rollups/contexts for viewer,
/// known-agent, and visible open PRs even when `PR.updated_at` has not moved.
pub(crate) async fn read_head_checks(
    github: &dyn Github,
    cache: &Writer,
    repo: &RepoRef,
    viewer_login: Option<&str>,
    known_agents: &[String],
    visible_pr_ids: &HashSet<String>,
) -> Result<Read, SyncError> {
    let open_prs = replica::prs::read_open_prs_for_repo(cache, repo)?;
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
        .collect();

    if target_ids.is_empty() {
        return Ok(Read::default());
    }

    let mut usage = Usage::NONE;
    let mut changed = Changed::default();

    for chunk in target_ids.chunks(50) {
        let metered = github.read_pr_head_checks(chunk.to_vec()).await?;
        usage = usage.plus(metered.usage);
        for head in metered.value {
            let checks_for_steps = head.checks.clone();
            let ch = replica::prs::apply_pr_checks(
                cache,
                head.pr_id,
                head.repo.clone(),
                head.head_oid.clone(),
                Some(head.check_rollup),
                head.checks,
                true,
            )?;
            changed.extend(ch);

            let (step_usage, step_changed) =
                lookup_failed_actions_steps(github, cache, &checks_for_steps).await?;
            usage = usage.plus(step_usage);
            changed.extend(step_changed);
        }
    }

    changed.dedup();
    Ok(Read { changed, usage })
}

/// Executes one on-demand PR detail collection page. Keeps cached content on failure and discards
/// late check pages for a superseded head revision.
pub(crate) async fn read_pr_detail_demand(
    github: &dyn Github,
    cache: &Writer,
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
    let mut usage = metered.usage;
    let page = metered.value;
    let mut changed = Changed::default();

    if demand.collection == PrDetailCollection::Checks {
        let current_head = replica::prs::current_head_oid(cache, &demand.pr_id)?;
        if current_head
            .as_deref()
            .is_some_and(|head| !head.is_empty() && head != page.head_oid)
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
            changed.extend(replica::prs::apply_pr_files(
                cache,
                demand.pr_id.clone(),
                page.files,
            )?);
        }
        PrDetailCollection::Checks => {
            // Discard late pages for a superseded head revision.
            let checks_for_steps = page.checks.clone();
            let ch = replica::prs::apply_pr_checks(
                cache,
                demand.pr_id.clone(),
                repo.clone(),
                page.head_oid,
                None,
                page.checks,
                false,
            )?;
            changed.extend(ch);

            let (step_usage, step_changed) =
                lookup_failed_actions_steps(github, cache, &checks_for_steps).await?;
            usage = usage.plus(step_usage);
            changed.extend(step_changed);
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

async fn lookup_failed_actions_steps(
    github: &dyn Github,
    cache: &Writer,
    checks: &[CheckContext],
) -> Result<(Usage, Changed), SyncError> {
    let mut usage = Usage::NONE;
    let mut changed = Changed::default();

    for check in checks {
        if !check.is_failed() {
            continue;
        }
        let Some(job) = check.actions_job.clone() else {
            continue;
        };
        if !matches!(check.step_info, CheckStepInfo::Pending) {
            continue;
        }
        match github.read_actions_job_steps(job).await {
            Ok(metered) => {
                usage = usage.plus(metered.usage);
                let step_info = if metered.value.is_empty() {
                    CheckStepInfo::MissingSteps
                } else {
                    CheckStepInfo::Available {
                        failed_steps: metered.value,
                    }
                };
                changed.extend(replica::prs::apply_check_step_info(
                    cache,
                    check.repo.clone(),
                    check.head_oid.clone(),
                    check.context_key.clone(),
                    step_info,
                )?);
            }
            Err(e) => {
                changed.extend(replica::prs::apply_check_step_info(
                    cache,
                    check.repo.clone(),
                    check.head_oid.clone(),
                    check.context_key.clone(),
                    CheckStepInfo::Failed {
                        error: e.to_string(),
                    },
                )?);
            }
        }
    }

    Ok((usage, changed))
}
