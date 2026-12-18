//! SQLite persistence and read queries for pull requests, reviews, checks, and M8 facts.

use std::collections::{BTreeMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use crate::db::{DbError, Reader, Writer};
use crate::model::{CommentWrite, ItemWrite, Label, RepoRef};
use crate::prs::{
    ActionsJobRef, CheckContext, CheckKind, CheckRetryCapability, CheckRollupState, CheckStepInfo,
    MergeEligibility, MergeMethod, PrAuthor, PrComment, PrFact, PrFile, PrReview, PrState,
    PrTimelineEvent, PullRequestDetail, PullRequestSummary, RemotePullRequest, RequestedReviewer,
    ReviewDecision, ReviewState,
};
use crate::replica::{Changed, Newer};

fn to_sql_json<T: serde::Serialize>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

fn from_sql_json<T: serde::de::DeserializeOwned + Default>(text: &str) -> T {
    serde_json::from_str(text).unwrap_or_default()
}

fn parse_repo(full: &str) -> RepoRef {
    match full.split_once('/') {
        Some((owner, name)) => RepoRef::new(owner, name),
        None => RepoRef::new(full, ""),
    }
}

/// `updated_at, head_oid, check_rollup, merge_eligibility, review_decision, is_draft, state,
/// head_branch_deleted` of a stored pull request.
type StoredPrState = (String, String, String, String, String, i64, String, i64);

/// Inserts or updates pull requests in `cache.db`.
///
/// Even when `PR.updated_at` did not advance (e.g. a check completed or merge eligibility settled),
/// changes to `head_oid`, `check_rollup`, `merge_eligibility`, `review_decision`, `is_draft`,
/// `state`, or `head_branch_deleted` are persisted and reported in `Changed::pull_requests`.
pub(crate) fn upsert_pull_requests(
    cache: &Writer,
    prs: Vec<RemotePullRequest>,
    newer: Newer,
    sync_closing_links: bool,
) -> Result<Changed, DbError> {
    if prs.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed_prs = Vec::new();

        for pr in prs {
            let repo_full = pr.repo.full_name();
            let head_repo_full = pr.head_repo.as_ref().map(RepoRef::full_name);
            let labels_json = to_sql_json(&pr.labels)?;
            let reviewers_json = to_sql_json(&pr.requested_reviewers)?;

            let existing: Option<StoredPrState> = tx
                .query_row(
                    "SELECT updated_at, head_oid, check_rollup, merge_eligibility,
                            review_decision, is_draft, state, head_branch_deleted
                     FROM pull_request WHERE node_id = ?1",
                    [&pr.node_id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                        ))
                    },
                )
                .optional()?;

            let is_new = existing.is_none();
            let should_write = match (&existing, newer) {
                (None, _) => true,
                (Some((old_updated, old_head, old_rollup, old_merge, old_rev, old_draft, old_state, old_del)), Newer::OrSame) => {
                    pr.updated_at >= *old_updated
                        || pr.head_oid != *old_head
                        || pr.check_rollup.as_str() != old_rollup
                        || pr.merge_eligibility.as_str() != old_merge
                        || pr.review_decision.as_str() != old_rev
                        || i64::from(pr.is_draft) != *old_draft
                        || pr.state.as_str() != old_state
                        || i64::from(pr.head_branch_deleted) != *old_del
                }
                (Some((old_updated, old_head, old_rollup, old_merge, old_rev, old_draft, old_state, old_del)), Newer::Strictly) => {
                    pr.updated_at > *old_updated
                        || pr.head_oid != *old_head
                        || pr.check_rollup.as_str() != old_rollup
                        || pr.merge_eligibility.as_str() != old_merge
                        || pr.review_decision.as_str() != old_rev
                        || i64::from(pr.is_draft) != *old_draft
                        || pr.state.as_str() != old_state
                        || i64::from(pr.head_branch_deleted) != *old_del
                }
            };

            if should_write {
                tx.execute(
                    "INSERT INTO pull_request (
                        node_id, repo, repo_id, number, title, body,
                        author_login, author_avatar_url, author_is_bot,
                        labels, state, is_draft, head_oid, head_ref_name, head_ref_id,
                        head_repo, head_repo_id, base_ref_name, is_head_default_branch,
                        head_branch_deleted, default_merge_method, review_decision,
                        requested_reviewers, check_rollup, merge_eligibility,
                        url, created_at, updated_at, merged_at, closed_at
                    ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6,
                        ?7, ?8, ?9,
                        ?10, ?11, ?12, ?13, ?14, ?15,
                        ?16, ?17, ?18, ?19,
                        ?20, ?21, ?22,
                        ?23, ?24, ?25,
                        ?26, ?27, ?28, ?29, ?30
                    )
                    ON CONFLICT (node_id) DO UPDATE SET
                        repo = excluded.repo,
                        repo_id = CASE WHEN excluded.repo_id != '' THEN excluded.repo_id ELSE pull_request.repo_id END,
                        number = excluded.number,
                        title = excluded.title,
                        body = CASE WHEN excluded.body != '' THEN excluded.body ELSE pull_request.body END,
                        author_login = excluded.author_login,
                        author_avatar_url = excluded.author_avatar_url,
                        author_is_bot = excluded.author_is_bot,
                        labels = excluded.labels,
                        state = excluded.state,
                        is_draft = excluded.is_draft,
                        head_oid = excluded.head_oid,
                        head_ref_name = CASE WHEN excluded.head_ref_name != '' THEN excluded.head_ref_name ELSE pull_request.head_ref_name END,
                        head_ref_id = COALESCE(excluded.head_ref_id, pull_request.head_ref_id),
                        head_repo = COALESCE(excluded.head_repo, pull_request.head_repo),
                        head_repo_id = COALESCE(excluded.head_repo_id, pull_request.head_repo_id),
                        base_ref_name = CASE WHEN excluded.base_ref_name != '' THEN excluded.base_ref_name ELSE pull_request.base_ref_name END,
                        is_head_default_branch = excluded.is_head_default_branch,
                        head_branch_deleted = CASE WHEN excluded.head_branch_deleted = 1 THEN 1 ELSE pull_request.head_branch_deleted END,
                        default_merge_method = excluded.default_merge_method,
                        review_decision = excluded.review_decision,
                        requested_reviewers = excluded.requested_reviewers,
                        check_rollup = excluded.check_rollup,
                        merge_eligibility = excluded.merge_eligibility,
                        url = CASE WHEN excluded.url != '' THEN excluded.url ELSE pull_request.url END,
                        created_at = CASE WHEN excluded.created_at != '' THEN excluded.created_at ELSE pull_request.created_at END,
                        updated_at = CASE WHEN excluded.updated_at > pull_request.updated_at THEN excluded.updated_at ELSE pull_request.updated_at END,
                        merged_at = COALESCE(excluded.merged_at, pull_request.merged_at),
                        closed_at = COALESCE(excluded.closed_at, pull_request.closed_at)",
                    params![
                        pr.node_id,
                        repo_full,
                        pr.repo_id,
                        i64::try_from(pr.number).unwrap_or(i64::MAX),
                        pr.title,
                        pr.body,
                        pr.author.login,
                        pr.author.avatar_url,
                        i64::from(pr.author.is_bot),
                        labels_json,
                        pr.state.as_str(),
                        i64::from(pr.is_draft),
                        pr.head_oid,
                        pr.head_ref_name,
                        pr.head_ref_id,
                        head_repo_full,
                        pr.head_repo_id,
                        pr.base_ref_name,
                        i64::from(pr.is_head_default_branch),
                        i64::from(pr.head_branch_deleted),
                        pr.default_merge_method.as_str(),
                        pr.review_decision.as_str(),
                        reviewers_json,
                        pr.check_rollup.as_str(),
                        pr.merge_eligibility.as_str(),
                        pr.url,
                        pr.created_at,
                        pr.updated_at,
                        pr.merged_at,
                        pr.closed_at,
                    ],
                )?;
                changed_prs.push(pr.node_id.clone());
            }

            // Sync closing issue links if requested or if links are present.
            if sync_closing_links || !pr.closing_issue_ids.is_empty() {
                let mut old_links = Vec::new();
                {
                    let mut stmt =
                        tx.prepare_cached("SELECT issue_id FROM linked_pr WHERE pr_id = ?1 ORDER BY issue_id")?;
                    let rows = stmt.query_map([&pr.node_id], |r| r.get::<_, String>(0))?;
                    for row in rows {
                        old_links.push(row?);
                    }
                }
                let mut new_links: Vec<String> = pr
                    .closing_issue_ids
                    .into_iter()
                    .collect::<HashSet<_>>()
                    .into_iter()
                    .collect();
                new_links.sort();
                if old_links != new_links {
                    tx.execute("DELETE FROM linked_pr WHERE pr_id = ?1", [&pr.node_id])?;
                    let mut ins = tx.prepare_cached(
                        "INSERT OR IGNORE INTO linked_pr (issue_id, pr_id) VALUES (?1, ?2)",
                    )?;
                    for issue_id in &new_links {
                        ins.execute(params![issue_id, &pr.node_id])?;
                    }
                    if !changed_prs.contains(&pr.node_id) {
                        changed_prs.push(pr.node_id.clone());
                    }
                }
            }

            // Emit M8 facts for opened PRs and review requests.
            if is_new && pr.state == PrState::Open {
                let fact = PrFact::PrOpened {
                    pr_id: pr.node_id.clone(),
                    repo: pr.repo.clone(),
                    repo_id: pr.repo_id.clone(),
                    number: pr.number,
                    author_login: pr.author.login.clone(),
                    title: pr.title.clone(),
                    occurred_at: if pr.created_at.is_empty() {
                        pr.updated_at.clone()
                    } else {
                        pr.created_at.clone()
                    },
                };
                insert_fact(&tx, &format!("pr_opened:{}", pr.node_id), &fact)?;
            }
            if pr.state == PrState::Open {
                for reviewer in &pr.requested_reviewers {
                    let fact = PrFact::ReviewRequested {
                        pr_id: pr.node_id.clone(),
                        repo: pr.repo.clone(),
                        repo_id: pr.repo_id.clone(),
                        number: pr.number,
                        title: pr.title.clone(),
                        reviewer_login: reviewer.login.clone(),
                        occurred_at: pr.updated_at.clone(),
                    };
                    insert_fact(
                        &tx,
                        &format!("review_requested:{}:{}", pr.node_id, reviewer.login),
                        &fact,
                    )?;
                }
            }
        }

        tx.commit()?;
        Ok(Changed {
            pull_requests: changed_prs,
            ..Changed::default()
        })
    })
}

/// Applies a head-check refresh for a PR.
///
/// Returns the current `head_oid` stored in `cache.db` for `pr_id`, if present.
pub(crate) fn current_head_oid(cache: &Writer, pr_id: &str) -> Result<Option<String>, DbError> {
    let pr_id = pr_id.to_string();
    cache.call(move |c| {
        c.query_row(
            "SELECT head_oid FROM pull_request WHERE node_id = ?1",
            [&pr_id],
            |r| r.get::<_, String>(0),
        )
        .optional()
    })
}

/// What [`apply_pr_checks`] did: what changed, and the failed Actions checks whose step info is
/// still `Pending` once stored (a step lookup already done for the same result is kept), so only
/// those are looked up.
#[derive(Debug, Default)]
pub(crate) struct AppliedChecks {
    pub(crate) changed: Changed,
    pub(crate) needs_steps: Vec<CheckContext>,
}

/// If `allow_head_advance` is false (e.g. an on-demand check-contexts page for a specific head),
/// a response whose `head_oid` does not match the PR's current `head_oid` in `cache.db` is
/// discarded immediately so late responses for an old head never overwrite the current head.
pub(crate) fn apply_pr_checks(
    cache: &Writer,
    pr_id: String,
    repo: RepoRef,
    head_oid: String,
    check_rollup: Option<CheckRollupState>,
    checks: Vec<CheckContext>,
    allow_head_advance: bool,
) -> Result<AppliedChecks, DbError> {
    cache.call(move |c| {
        let tx = c.transaction()?;
        let row: Option<(String, String, i64, String, String, String)> = tx
            .query_row(
                "SELECT head_oid, check_rollup, number, updated_at, repo_id, title
                 FROM pull_request WHERE node_id = ?1",
                [&pr_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((current_head, current_rollup, pr_number, pr_updated_at, pr_repo_id, pr_title)) =
            row
        else {
            return Ok(AppliedChecks::default());
        };
        if !allow_head_advance && !current_head.is_empty() && current_head != head_oid {
            // Discard late response for a superseded head.
            return Ok(AppliedChecks::default());
        }

        let mut changed = false;
        let mut needs_steps = Vec::new();
        let next_rollup = check_rollup.unwrap_or_else(|| CheckRollupState::parse(&current_rollup));
        if (allow_head_advance && current_head != head_oid)
            || next_rollup.as_str() != current_rollup
        {
            tx.execute(
                "UPDATE pull_request SET head_oid = ?2, check_rollup = ?3 WHERE node_id = ?1",
                params![&pr_id, &head_oid, next_rollup.as_str()],
            )?;
            changed = true;
        }

        let repo_full = repo.full_name();
        for check in checks {
            if check.head_oid != head_oid {
                continue;
            }
            let existing: Option<(String, String, String)> = tx
                .query_row(
                    "SELECT status, conclusion, step_info FROM check_context
                     WHERE repo = ?1 AND head_oid = ?2 AND context_key = ?3",
                    params![&repo_full, &head_oid, &check.context_key],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;

            // Preserve already-fetched Actions failed steps if the check did not change conclusion.
            let step_info = match (&existing, &check.step_info) {
                (Some((old_status, old_conc, old_step_json)), CheckStepInfo::Pending)
                    if old_status == &check.status && old_conc == &check.conclusion =>
                {
                    serde_json::from_str::<CheckStepInfo>(old_step_json)
                        .unwrap_or_else(|_| check.step_info.clone())
                }
                _ => check.step_info.clone(),
            };

            let actions_job_json = check.actions_job.as_ref().map(to_sql_json).transpose()?;
            let step_info_json = to_sql_json(&step_info)?;
            let retry_json = to_sql_json(&check.retry_capability)?;

            let is_changed = existing.as_ref().is_none_or(|(s, conc, si)| {
                s != &check.status || conc != &check.conclusion || si != &step_info_json
            });

            tx.execute(
                "INSERT INTO check_context (
                    repo, head_oid, context_key, kind, name, status, conclusion,
                    details_url, provider, check_run_id, check_suite_id,
                    actions_job, step_info, retry_capability, updated_at,
                    started_at, completed_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                    ?16, ?17)
                ON CONFLICT (repo, head_oid, context_key) DO UPDATE SET
                    kind = excluded.kind,
                    name = excluded.name,
                    status = excluded.status,
                    conclusion = excluded.conclusion,
                    details_url = excluded.details_url,
                    provider = excluded.provider,
                    check_run_id = excluded.check_run_id,
                    check_suite_id = excluded.check_suite_id,
                    actions_job = excluded.actions_job,
                    step_info = excluded.step_info,
                    retry_capability = excluded.retry_capability,
                    updated_at = excluded.updated_at,
                    started_at = excluded.started_at,
                    completed_at = excluded.completed_at",
                params![
                    &repo_full,
                    &head_oid,
                    &check.context_key,
                    check.kind.as_str(),
                    &check.name,
                    &check.status,
                    &check.conclusion,
                    &check.details_url,
                    &check.provider,
                    check.check_run_id.and_then(|v| i64::try_from(v).ok()),
                    check.check_suite_id.and_then(|v| i64::try_from(v).ok()),
                    actions_job_json,
                    step_info_json,
                    retry_json,
                    &check.updated_at,
                    &check.started_at,
                    &check.completed_at,
                ],
            )?;
            if is_changed {
                changed = true;
            }
            if check.is_failed()
                && check.actions_job.is_some()
                && matches!(step_info, CheckStepInfo::Pending)
            {
                needs_steps.push(CheckContext {
                    step_info: step_info.clone(),
                    ..check.clone()
                });
            }

            if check.is_failed() {
                let fact = PrFact::CheckFailed {
                    pr_id: pr_id.clone(),
                    repo: repo.clone(),
                    repo_id: pr_repo_id.clone(),
                    number: u64::try_from(pr_number).unwrap_or(0),
                    title: pr_title.clone(),
                    head_oid: head_oid.clone(),
                    context_key: check.context_key.clone(),
                    check_name: check.name.clone(),
                    actions_job: check.actions_job.clone(),
                    occurred_at: if check.updated_at.is_empty() {
                        pr_updated_at.clone()
                    } else {
                        check.updated_at.clone()
                    },
                };
                insert_fact(
                    &tx,
                    &format!("check_failed:{}:{}:{}", pr_id, head_oid, check.context_key),
                    &fact,
                )?;
            }
        }

        tx.commit()?;
        let mut out = AppliedChecks {
            needs_steps,
            ..AppliedChecks::default()
        };
        if changed {
            out.changed.pull_requests.push(pr_id);
        }
        Ok(out)
    })
}

/// Updates step-level inspection info for one check context on `(repo, head_oid, context_key)`.
pub(crate) fn apply_check_step_info(
    cache: &Writer,
    repo: RepoRef,
    head_oid: String,
    context_key: String,
    step_info: CheckStepInfo,
) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let tx = c.transaction()?;
        let repo_full = repo.full_name();
        let step_json = to_sql_json(&step_info)?;
        let updated = tx.execute(
            "UPDATE check_context SET step_info = ?4
             WHERE repo = ?1 AND head_oid = ?2 AND context_key = ?3",
            params![&repo_full, &head_oid, &context_key, step_json],
        )?;
        let mut pr_ids = Vec::new();
        if updated > 0 {
            let mut stmt = tx.prepare_cached(
                "SELECT node_id FROM pull_request WHERE repo = ?1 AND head_oid = ?2",
            )?;
            let rows = stmt.query_map(params![&repo_full, &head_oid], |r| r.get::<_, String>(0))?;
            for row in rows {
                pr_ids.push(row?);
            }
        }
        tx.commit()?;
        Ok(Changed {
            pull_requests: pr_ids,
            ..Changed::default()
        })
    })
}

/// Persists reviews for a PR and emits `PrFact::ReviewReceived` facts.
pub(crate) fn apply_pr_reviews(
    cache: &Writer,
    pr_id: String,
    reviews: Vec<PrReview>,
) -> Result<Changed, DbError> {
    if reviews.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let pr_meta: Option<(String, i64, String, String)> = tx
            .query_row(
                "SELECT repo, number, repo_id, title FROM pull_request WHERE node_id = ?1",
                [&pr_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let mut changed = false;
        for review in reviews {
            let existed: Option<(String, String)> = tx
                .query_row(
                    "SELECT state, body FROM pr_review WHERE node_id = ?1",
                    [&review.node_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            tx.execute(
                "INSERT INTO pr_review (
                    node_id, pr_id, author_login, author_avatar_url, author_is_bot,
                    state, body, commit_oid, submitted_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                ON CONFLICT (node_id) DO UPDATE SET
                    state = excluded.state,
                    body = excluded.body,
                    commit_oid = excluded.commit_oid,
                    submitted_at = excluded.submitted_at",
                params![
                    &review.node_id,
                    &pr_id,
                    &review.author.login,
                    &review.author.avatar_url,
                    i64::from(review.author.is_bot),
                    review.state.as_str(),
                    &review.body,
                    &review.commit_oid,
                    &review.submitted_at,
                ],
            )?;
            if existed
                .as_ref()
                .is_none_or(|(state, body)| state != review.state.as_str() || body != &review.body)
            {
                changed = true;
            }
            if let Some((ref repo_full, pr_number, ref repo_id, ref title)) = pr_meta {
                let fact = PrFact::ReviewReceived {
                    pr_id: pr_id.clone(),
                    review_id: review.node_id.clone(),
                    repo: parse_repo(repo_full),
                    repo_id: repo_id.clone(),
                    number: u64::try_from(pr_number).unwrap_or(0),
                    title: title.clone(),
                    author_login: review.author.login.clone(),
                    state: review.state,
                    commit_oid: review.commit_oid.clone(),
                    occurred_at: review.submitted_at.clone(),
                };
                insert_fact(&tx, &format!("review_received:{}", review.node_id), &fact)?;
            }
        }
        tx.commit()?;
        let mut out = Changed::default();
        if changed {
            out.pull_requests.push(pr_id);
        }
        Ok(out)
    })
}

/// Persists conversation comments for a PR.
pub(crate) fn apply_pr_comments(
    cache: &Writer,
    pr_id: String,
    comments: Vec<PrComment>,
) -> Result<Changed, DbError> {
    if comments.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = false;
        for comment in comments {
            let row: Option<String> = tx
                .query_row(
                    "INSERT INTO pr_comment (
                        node_id, database_id, pr_id, repo, pr_number,
                        author_login, author_avatar_url, body, created_at, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                    ON CONFLICT (node_id) DO UPDATE SET
                        database_id = excluded.database_id,
                        body = excluded.body,
                        updated_at = excluded.updated_at
                    WHERE excluded.updated_at >= pr_comment.updated_at
                    RETURNING node_id",
                    params![
                        &comment.node_id,
                        i64::try_from(comment.database_id).unwrap_or(i64::MAX),
                        &pr_id,
                        comment.repo.full_name(),
                        i64::try_from(comment.pr_number).unwrap_or(i64::MAX),
                        &comment.author_login,
                        &comment.author_avatar_url,
                        &comment.body,
                        &comment.created_at,
                        &comment.updated_at,
                    ],
                    |r| r.get(0),
                )
                .optional()?;
            if row.is_some() {
                changed = true;
            }
        }
        tx.commit()?;
        let mut out = Changed::default();
        if changed {
            out.pull_requests.push(pr_id);
        }
        Ok(out)
    })
}

/// Persists timeline events for a PR.
pub(crate) fn apply_pr_timeline(
    cache: &Writer,
    pr_id: String,
    events: Vec<PrTimelineEvent>,
) -> Result<Changed, DbError> {
    if events.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = false;
        for event in events {
            let n = tx.execute(
                "INSERT INTO pr_timeline (node_id, pr_id, kind, actor_login, detail, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (node_id) DO UPDATE SET
                     kind = excluded.kind,
                     actor_login = excluded.actor_login,
                     detail = excluded.detail,
                     created_at = excluded.created_at",
                params![
                    &event.node_id,
                    &pr_id,
                    &event.kind,
                    &event.actor_login,
                    &event.detail,
                    &event.created_at,
                ],
            )?;
            if n > 0 {
                changed = true;
            }
        }
        tx.commit()?;
        let mut out = Changed::default();
        if changed {
            out.pull_requests.push(pr_id);
        }
        Ok(out)
    })
}

/// Persists changed files for a PR. Only a row inserted or changed counts as a change. With
/// `prune` (the whole list arrived in one page), files no longer in it are removed.
pub(crate) fn apply_pr_files(
    cache: &Writer,
    pr_id: String,
    files: Vec<PrFile>,
    prune: bool,
) -> Result<Changed, DbError> {
    if files.is_empty() && !prune {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = false;
        if prune {
            let keep: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
            let stored: Vec<String> = {
                let mut stmt = tx.prepare_cached("SELECT path FROM pr_file WHERE pr_id = ?1")?;
                let rows = stmt.query_map([&pr_id], |r| r.get::<_, String>(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for path in stored.iter().filter(|p| !keep.contains(p.as_str())) {
                tx.execute(
                    "DELETE FROM pr_file WHERE pr_id = ?1 AND path = ?2",
                    params![&pr_id, path],
                )?;
                changed = true;
            }
        }
        for file in &files {
            let n = tx.execute(
                "INSERT INTO pr_file (pr_id, path, additions, deletions, status)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (pr_id, path) DO UPDATE SET
                     additions = excluded.additions,
                     deletions = excluded.deletions,
                     status = excluded.status
                 WHERE additions != excluded.additions
                    OR deletions != excluded.deletions
                    OR status != excluded.status",
                params![
                    &pr_id,
                    &file.path,
                    i64::from(file.additions),
                    i64::from(file.deletions),
                    &file.status,
                ],
            )?;
            if n > 0 {
                changed = true;
            }
        }
        tx.commit()?;
        let mut out = Changed::default();
        if changed {
            out.pull_requests.push(pr_id);
        }
        Ok(out)
    })
}

/// A PR's title and body as the cache holds them, raw (no write queue applied).
pub(crate) fn read_pr_text(
    reader: &Reader,
    pr_id: &str,
) -> Result<Option<(String, String)>, DbError> {
    let pr_id = pr_id.to_string();
    reader.call(move |c| {
        c.query_row(
            "SELECT title, body FROM pull_request WHERE node_id = ?1",
            [&pr_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
    })
}

/// Takes GitHub's answer to a title or body edit into the cache as it is, an empty body
/// included, so the confirmed write is never read again (ADR-0005).
pub(crate) fn apply_pr_text(
    cache: &Writer,
    edited: crate::prs::EditedPullRequest,
) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let n = c.execute(
            "UPDATE pull_request SET title = ?2, body = ?3,
                    updated_at = CASE WHEN ?4 > updated_at THEN ?4 ELSE updated_at END
             WHERE node_id = ?1 AND (title != ?2 OR body != ?3)",
            params![
                &edited.edited_pr_id,
                &edited.title,
                &edited.body,
                &edited.updated_at
            ],
        )?;
        // The date moves even when the texts already matched, so a later read is not "newer".
        c.execute(
            "UPDATE pull_request SET updated_at = ?2 WHERE node_id = ?1 AND updated_at < ?2",
            params![&edited.edited_pr_id, &edited.updated_at],
        )?;
        Ok(Changed {
            pull_requests: if n > 0 {
                vec![edited.edited_pr_id]
            } else {
                vec![]
            },
            ..Changed::default()
        })
    })
}

/// Takes a conversation comment out of the cache: GitHub confirmed its delete. Reads never do
/// this, since GitHub's list says nothing of deleted comments.
pub(crate) fn delete_pr_comment(
    cache: &Writer,
    pr_id: String,
    node_id: String,
) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let n = c.execute("DELETE FROM pr_comment WHERE node_id = ?1", [&node_id])?;
        Ok(Changed {
            pull_requests: if n > 0 { vec![pr_id] } else { vec![] },
            ..Changed::default()
        })
    })
}

/// One PR conversation comment as the cache holds it.
pub(crate) fn read_pr_comment(
    reader: &Reader,
    node_id: &str,
) -> Result<Option<PrComment>, DbError> {
    let node_id = node_id.to_string();
    reader.call(move |c| {
        c.query_row(
            "SELECT node_id, database_id, pr_id, repo, pr_number, author_login,
                    author_avatar_url, body, created_at, updated_at
             FROM pr_comment WHERE node_id = ?1",
            [&node_id],
            |r| {
                Ok(PrComment {
                    node_id: r.get(0)?,
                    database_id: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                    pr_id: r.get(2)?,
                    repo: parse_repo(&r.get::<_, String>(3)?),
                    pr_number: u64::try_from(r.get::<_, i64>(4)?).unwrap_or(0),
                    author_login: r.get(5)?,
                    author_avatar_url: r.get(6)?,
                    body: r.get(7)?,
                    created_at: r.get(8)?,
                    updated_at: r.get(9)?,
                    write: None,
                })
            },
        )
        .optional()
    })
}

/// Marks a PR's head branch as deleted in `cache.db`.
pub(crate) fn mark_branch_deleted(cache: &Writer, pr_id: String) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let n = c.execute(
            "UPDATE pull_request SET head_branch_deleted = 1 WHERE node_id = ?1",
            [&pr_id],
        )?;
        let mut out = Changed::default();
        if n > 0 {
            out.pull_requests.push(pr_id);
        }
        Ok(out)
    })
}

/// Adds a reviewer GitHub confirmed as requested to the PR's requested reviewers in
/// `cache.db`, from the write's answer: nothing is read again. Already listed (the reader got
/// there first), it only gains the avatar it lacked.
pub(crate) fn add_requested_reviewer(
    cache: &Writer,
    pr_id: String,
    reviewer: RequestedReviewer,
) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let current: Option<String> = c
            .query_row(
                "SELECT requested_reviewers FROM pull_request WHERE node_id = ?1",
                [&pr_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(current) = current else {
            return Ok(Changed::default());
        };
        let mut reviewers = from_sql_json::<Vec<RequestedReviewer>>(&current);
        let next = with_requested_reviewer(reviewers.clone(), reviewer);
        if next == reviewers {
            return Ok(Changed::default());
        }
        reviewers = next;
        c.execute(
            "UPDATE pull_request SET requested_reviewers = ?2 WHERE node_id = ?1",
            params![&pr_id, to_sql_json(&reviewers)?],
        )?;
        Ok(Changed {
            pull_requests: vec![pr_id],
            ..Changed::default()
        })
    })
}

/// `reviewers` with `reviewer` among them: appended when its login is new, else the listed one
/// takes its avatar when it had none.
pub(crate) fn with_requested_reviewer(
    mut reviewers: Vec<RequestedReviewer>,
    reviewer: RequestedReviewer,
) -> Vec<RequestedReviewer> {
    match reviewers
        .iter_mut()
        .find(|r| !r.is_team && r.login.eq_ignore_ascii_case(&reviewer.login))
    {
        Some(listed) => {
            if listed.avatar_url.is_empty() && !reviewer.avatar_url.is_empty() {
                listed.avatar_url = reviewer.avatar_url;
            }
        }
        None => reviewers.push(reviewer),
    }
    reviewers
}

fn insert_fact(tx: &Connection, key: &str, fact: &PrFact) -> rusqlite::Result<()> {
    let payload = to_sql_json(fact)?;
    let occurred_at = match fact {
        PrFact::PrOpened { occurred_at, .. }
        | PrFact::ReviewRequested { occurred_at, .. }
        | PrFact::ReviewReceived { occurred_at, .. }
        | PrFact::CheckFailed { occurred_at, .. } => occurred_at.as_str(),
    };
    tx.execute(
        "INSERT OR IGNORE INTO pr_fact (fact_key, payload, occurred_at) VALUES (?1, ?2, ?3)",
        params![key, payload, occurred_at],
    )?;
    Ok(())
}

/// Reads all pull request summaries for the given chosen repositories.
pub(crate) fn read_pull_requests(
    reader: &Reader,
    repos: &[RepoRef],
) -> Result<Vec<PullRequestSummary>, DbError> {
    if repos.is_empty() {
        return Ok(Vec::new());
    }
    let repo_names: Vec<String> = repos.iter().map(RepoRef::full_name).collect();
    reader.call(move |c| {
        let links = load_all_links(c)?;
        let mut stmt = c.prepare(
            "SELECT node_id, repo, repo_id, number, title,
                    author_login, author_avatar_url, author_is_bot,
                    labels, state, is_draft, head_oid, head_ref_name, head_ref_id,
                    head_repo, head_repo_id, base_ref_name, is_head_default_branch,
                    head_branch_deleted, default_merge_method, review_decision,
                    requested_reviewers, check_rollup, merge_eligibility,
                    url, created_at, updated_at, merged_at, closed_at, body
             FROM pull_request
             ORDER BY repo ASC, number DESC",
        )?;
        let wanted: HashSet<&str> = repo_names.iter().map(String::as_str).collect();
        let rows = stmt.query_map([], row_to_summary)?;
        let mut out = Vec::new();
        for row in rows {
            let mut pr = row?;
            if wanted.contains(pr.repo.full_name().as_str()) {
                if let Some(issues) = links.get(&pr.node_id) {
                    pr.closing_issue_ids = issues.clone();
                }
                out.push(pr);
            }
        }
        Ok(out)
    })
}

/// Reads pull request summaries for specific `node_id`s (including closed and merged PRs).
pub(crate) fn read_pull_requests_by_ids(
    reader: &Reader,
    ids: &[String],
) -> Result<Vec<PullRequestSummary>, DbError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids = ids.to_vec();
    reader.call(move |c| {
        let mut stmt = c.prepare_cached(
            "SELECT node_id, repo, repo_id, number, title,
                    author_login, author_avatar_url, author_is_bot,
                    labels, state, is_draft, head_oid, head_ref_name, head_ref_id,
                    head_repo, head_repo_id, base_ref_name, is_head_default_branch,
                    head_branch_deleted, default_merge_method, review_decision,
                    requested_reviewers, check_rollup, merge_eligibility,
                    url, created_at, updated_at, merged_at, closed_at, body
             FROM pull_request WHERE node_id = ?1",
        )?;
        let mut out = Vec::new();
        for id in ids {
            if let Some(mut pr) = stmt.query_row([&id], row_to_summary).optional()? {
                pr.closing_issue_ids = load_links_of(c, &pr.node_id)?;
                out.push(pr);
            }
        }
        Ok(out)
    })
}

/// An open PR whose detail the warm-up reads: what it needs to ask and to check afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WarmTarget {
    pub pr_id: String,
    pub repo: RepoRef,
    pub number: u64,
    pub head_oid: String,
    /// The PR's `updated_at` when it was picked: the detail is stamped with it.
    pub updated_at: String,
}

/// The open PRs whose detail is not fresh among those worth warming: the ones on screen
/// (`visible`) first, then the `window` most recently updated open ones, each in recency order.
pub(crate) fn warm_targets(
    reader: &Reader,
    visible: &HashSet<String>,
    window: usize,
) -> Result<Vec<WarmTarget>, DbError> {
    let visible: Vec<String> = visible.iter().cloned().collect();
    reader.call(move |c| {
        let mut stmt = c.prepare_cached(
            "SELECT node_id, repo, number, head_oid, updated_at,
                    detail_updated_at != updated_at
             FROM pull_request WHERE state = 'open'
             ORDER BY updated_at DESC, node_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                WarmTarget {
                    pr_id: r.get(0)?,
                    repo: parse_repo(&r.get::<_, String>(1)?),
                    number: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
                    head_oid: r.get(3)?,
                    updated_at: r.get(4)?,
                },
                r.get::<_, bool>(5)?,
            ))
        })?;
        let mut shown = Vec::new();
        let mut recent = Vec::new();
        for (index, row) in rows.enumerate() {
            let (target, stale) = row?;
            if !stale {
                continue;
            }
            if visible.contains(&target.pr_id) {
                shown.push(target);
            } else if index < window {
                recent.push(target);
            }
        }
        shown.extend(recent);
        Ok(shown)
    })
}

/// The `updated_at` a PR has in the cache now.
pub(crate) fn updated_at_of(reader: &Reader, pr_id: &str) -> Result<Option<String>, DbError> {
    let pr_id = pr_id.to_string();
    reader.call(move |c| {
        c.query_row(
            "SELECT updated_at FROM pull_request WHERE node_id = ?1",
            [&pr_id],
            |r| r.get(0),
        )
        .optional()
    })
}

/// Marks a PR's whole detail as read while the PR was at `updated_at`.
pub(crate) fn stamp_detail_read(
    cache: &Writer,
    pr_id: &str,
    updated_at: &str,
) -> Result<(), DbError> {
    let (pr_id, updated_at) = (pr_id.to_string(), updated_at.to_string());
    cache.call(move |c| {
        c.execute(
            "UPDATE pull_request SET detail_updated_at = ?2 WHERE node_id = ?1",
            rusqlite::params![pr_id, updated_at],
        )?;
        Ok(())
    })
}

/// Reads one PR's full detail from `cache.db`. Checks are joined strictly on `(repo, head_oid)`
/// so a new head detaches old checks immediately.
pub(crate) fn read_pr_detail(
    reader: &Reader,
    pr_id: &str,
) -> Result<Option<PullRequestDetail>, DbError> {
    let pr_id = pr_id.to_string();
    reader.call(move |c| {
        let Some((mut summary, body, fresh)) = c
            .query_row(
                "SELECT node_id, repo, repo_id, number, title,
                        author_login, author_avatar_url, author_is_bot,
                        labels, state, is_draft, head_oid, head_ref_name, head_ref_id,
                        head_repo, head_repo_id, base_ref_name, is_head_default_branch,
                        head_branch_deleted, default_merge_method, review_decision,
                        requested_reviewers, check_rollup, merge_eligibility,
                        url, created_at, updated_at, merged_at, closed_at, body,
                        detail_updated_at = updated_at AND detail_updated_at != ''
                 FROM pull_request WHERE node_id = ?1",
                [&pr_id],
                |r| {
                    Ok((
                        row_to_summary(r)?,
                        r.get::<_, String>(29)?,
                        r.get::<_, bool>(30)?,
                    ))
                },
            )
            .optional()?
        else {
            return Ok(None);
        };

        // Closing issue links
        {
            let mut stmt = c.prepare_cached(
                "SELECT issue_id FROM linked_pr WHERE pr_id = ?1 ORDER BY issue_id",
            )?;
            let rows = stmt.query_map([&pr_id], |r| r.get::<_, String>(0))?;
            for row in rows {
                summary.closing_issue_ids.push(row?);
            }
        }

        // Reviews
        let mut reviews = Vec::new();
        {
            let mut stmt = c.prepare_cached(
                "SELECT node_id, pr_id, author_login, author_avatar_url, author_is_bot,
                        state, body, commit_oid, submitted_at
                 FROM pr_review WHERE pr_id = ?1 ORDER BY submitted_at ASC, node_id ASC",
            )?;
            let rows = stmt.query_map([&pr_id], |r| {
                Ok(PrReview {
                    node_id: r.get(0)?,
                    pr_id: r.get(1)?,
                    author: PrAuthor {
                        login: r.get(2)?,
                        avatar_url: r.get(3)?,
                        is_bot: r.get::<_, i64>(4)? != 0,
                    },
                    state: ReviewState::parse(&r.get::<_, String>(5)?),
                    body: r.get(6)?,
                    commit_oid: r.get(7)?,
                    submitted_at: r.get(8)?,
                    write: None,
                })
            })?;
            for row in rows {
                reviews.push(row?);
            }
        }

        // Comments
        let mut comments = Vec::new();
        {
            let mut stmt = c.prepare_cached(
                "SELECT node_id, database_id, pr_id, repo, pr_number,
                        author_login, author_avatar_url, body, created_at, updated_at
                 FROM pr_comment WHERE pr_id = ?1 ORDER BY created_at ASC, node_id ASC",
            )?;
            let rows = stmt.query_map([&pr_id], |r| {
                Ok(PrComment {
                    node_id: r.get(0)?,
                    database_id: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                    pr_id: r.get(2)?,
                    repo: parse_repo(&r.get::<_, String>(3)?),
                    pr_number: u64::try_from(r.get::<_, i64>(4)?).unwrap_or(0),
                    author_login: r.get(5)?,
                    author_avatar_url: r.get(6)?,
                    body: r.get(7)?,
                    created_at: r.get(8)?,
                    updated_at: r.get(9)?,
                    write: None,
                })
            })?;
            for row in rows {
                comments.push(row?);
            }
        }

        // Timeline
        let mut timeline = Vec::new();
        {
            let mut stmt = c.prepare_cached(
                "SELECT node_id, pr_id, kind, actor_login, detail, created_at
                 FROM pr_timeline WHERE pr_id = ?1 ORDER BY created_at ASC, node_id ASC",
            )?;
            let rows = stmt.query_map([&pr_id], |r| {
                Ok(PrTimelineEvent {
                    node_id: r.get(0)?,
                    pr_id: r.get(1)?,
                    kind: r.get(2)?,
                    actor_login: r.get(3)?,
                    detail: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })?;
            for row in rows {
                timeline.push(row?);
            }
        }

        // Files
        let mut files = Vec::new();
        {
            let mut stmt = c.prepare_cached(
                "SELECT pr_id, path, additions, deletions, status
                 FROM pr_file WHERE pr_id = ?1 ORDER BY path ASC",
            )?;
            let rows = stmt.query_map([&pr_id], |r| {
                Ok(PrFile {
                    pr_id: r.get(0)?,
                    path: r.get(1)?,
                    additions: u32::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
                    deletions: u32::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
                    status: r.get(4)?,
                })
            })?;
            for row in rows {
                files.push(row?);
            }
        }

        // Checks for the CURRENT head_oid only (new head detaches old checks immediately).
        let checks = load_checks_for_head(c, &summary.repo.full_name(), &summary.head_oid)?;

        Ok(Some(PullRequestDetail {
            summary,
            body,
            reviews,
            comments,
            timeline,
            files,
            checks,
            load_states: BTreeMap::new(),
            fresh,
        }))
    })
}

/// Reads checks for a specific `(repo, head_oid)` from `cache.db`.
pub(crate) fn read_checks_for_head(
    reader: &Reader,
    repo: &RepoRef,
    head_oid: &str,
) -> Result<Vec<CheckContext>, DbError> {
    let repo_full = repo.full_name();
    let head_oid = head_oid.to_string();
    reader.call(move |c| load_checks_for_head(c, &repo_full, &head_oid))
}

/// Reads all emitted M8 facts in chronological order.
pub(crate) fn read_pr_facts(reader: &Reader) -> Result<Vec<PrFact>, DbError> {
    reader.call(|c| {
        let mut stmt =
            c.prepare("SELECT payload FROM pr_fact ORDER BY occurred_at ASC, fact_key ASC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            if let Ok(fact) = serde_json::from_str::<PrFact>(&row?) {
                out.push(fact);
            }
        }
        Ok(out)
    })
}

/// Reads open PRs in `repo` that should have their head checks refreshed (viewer, agent, or visible).
pub(crate) fn read_open_prs_for_repo(
    cache: &Writer,
    repo: &RepoRef,
) -> Result<Vec<PullRequestSummary>, DbError> {
    let repo_full = repo.full_name();
    cache.call(move |c| {
        let mut stmt = c.prepare_cached(
            "SELECT node_id, repo, repo_id, number, title,
                    author_login, author_avatar_url, author_is_bot,
                    labels, state, is_draft, head_oid, head_ref_name, head_ref_id,
                    head_repo, head_repo_id, base_ref_name, is_head_default_branch,
                    head_branch_deleted, default_merge_method, review_decision,
                    requested_reviewers, check_rollup, merge_eligibility,
                    url, created_at, updated_at, merged_at, closed_at, body
             FROM pull_request
             WHERE repo = ?1 AND state = 'open'
             ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([&repo_full], row_to_summary)?;
        rows.collect()
    })
}

fn load_checks_for_head(
    c: &Connection,
    repo_full: &str,
    head_oid: &str,
) -> rusqlite::Result<Vec<CheckContext>> {
    if head_oid.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = c.prepare_cached(
        "SELECT repo, head_oid, context_key, kind, name, status, conclusion,
                details_url, provider, check_run_id, check_suite_id,
                actions_job, step_info, retry_capability, updated_at,
                started_at, completed_at
         FROM check_context
         WHERE repo = ?1 AND head_oid = ?2
         ORDER BY name ASC, context_key ASC",
    )?;
    let rows = stmt.query_map(params![repo_full, head_oid], |r| {
        let actions_job_str: Option<String> = r.get(11)?;
        let actions_job: Option<ActionsJobRef> = actions_job_str
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        let step_info_str: String = r.get(12)?;
        let step_info: CheckStepInfo =
            serde_json::from_str(&step_info_str).unwrap_or(CheckStepInfo::NotApplicableExternal);
        let retry_str: String = r.get(13)?;
        let retry_capability: CheckRetryCapability =
            serde_json::from_str(&retry_str).unwrap_or(CheckRetryCapability::Unsupported);
        Ok(CheckContext {
            repo: parse_repo(&r.get::<_, String>(0)?),
            head_oid: r.get(1)?,
            context_key: r.get(2)?,
            kind: CheckKind::parse(&r.get::<_, String>(3)?),
            name: r.get(4)?,
            status: r.get(5)?,
            conclusion: r.get(6)?,
            details_url: r.get(7)?,
            provider: r.get(8)?,
            check_run_id: r
                .get::<_, Option<i64>>(9)?
                .and_then(|v| u64::try_from(v).ok()),
            check_suite_id: r
                .get::<_, Option<i64>>(10)?
                .and_then(|v| u64::try_from(v).ok()),
            actions_job,
            step_info,
            retry_capability,
            updated_at: r.get(14)?,
            started_at: r.get(15)?,
            completed_at: r.get(16)?,
        })
    })?;
    rows.collect()
}

fn load_all_links(c: &Connection) -> rusqlite::Result<BTreeMap<String, Vec<String>>> {
    let mut stmt = c.prepare("SELECT pr_id, issue_id FROM linked_pr ORDER BY pr_id, issue_id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in rows {
        let (pr_id, issue_id) = row?;
        map.entry(pr_id).or_default().push(issue_id);
    }
    Ok(map)
}

/// The issues one PR closes, without reading every link in the cache.
fn load_links_of(c: &Connection, pr_id: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt =
        c.prepare_cached("SELECT issue_id FROM linked_pr WHERE pr_id = ?1 ORDER BY issue_id")?;
    let rows = stmt.query_map([pr_id], |r| r.get::<_, String>(0))?;
    rows.collect()
}

fn row_to_summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<PullRequestSummary> {
    let labels_str: String = r.get(8)?;
    let reviewers_str: String = r.get(21)?;
    let head_repo_str: Option<String> = r.get(14)?;
    Ok(PullRequestSummary {
        node_id: r.get(0)?,
        repo: parse_repo(&r.get::<_, String>(1)?),
        repo_id: r.get(2)?,
        number: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
        title: r.get(4)?,
        author: PrAuthor {
            login: r.get(5)?,
            avatar_url: r.get(6)?,
            is_bot: r.get::<_, i64>(7)? != 0,
        },
        labels: from_sql_json::<Vec<Label>>(&labels_str),
        state: PrState::parse(&r.get::<_, String>(9)?).unwrap_or(PrState::Open),
        is_draft: r.get::<_, i64>(10)? != 0,
        head_oid: r.get(11)?,
        head_ref_name: r.get(12)?,
        head_ref_id: r.get(13)?,
        head_repo: head_repo_str.as_deref().map(parse_repo),
        head_repo_id: r.get(15)?,
        base_ref_name: r.get(16)?,
        is_head_default_branch: r.get::<_, i64>(17)? != 0,
        head_branch_deleted: r.get::<_, i64>(18)? != 0,
        default_merge_method: MergeMethod::parse(&r.get::<_, String>(19)?),
        review_decision: ReviewDecision::parse(&r.get::<_, String>(20)?),
        requested_reviewers: from_sql_json::<Vec<RequestedReviewer>>(&reviewers_str),
        check_rollup: CheckRollupState::parse(&r.get::<_, String>(22)?),
        merge_eligibility: MergeEligibility::parse(&r.get::<_, String>(23)?),
        closing_issue_ids: Vec::new(),
        url: r.get(24)?,
        created_at: r.get(25)?,
        updated_at: r.get(26)?,
        merged_at: r.get(27)?,
        closed_at: r.get(28)?,
        body: r.get(29)?,
        write: None,
    })
}

/// Applies pending/rejected PR mutations from `write_queue` onto summaries.
pub(crate) fn apply_summary_overlays(
    state: &Writer,
    summaries: &mut [PullRequestSummary],
) -> Result<(), DbError> {
    if summaries.is_empty() {
        return Ok(());
    }
    let entries = crate::replica::write_queue::entries(state)?;
    apply_pending_to_summaries(&crate::replica::overlay::parse(&entries), summaries);
    Ok(())
}

/// The same, from the queue entries a caller already read and parsed: `Engine::read` reads the
/// queue once, before the cache, for every overlay it applies.
pub(crate) fn apply_pending_to_summaries(
    pending: &[(crate::replica::write_queue::Entry, crate::send::Mutation)],
    summaries: &mut [PullRequestSummary],
) {
    let mut by_pr: BTreeMap<
        &str,
        Vec<&(crate::replica::write_queue::Entry, crate::send::Mutation)>,
    > = BTreeMap::new();
    for parsed in pending {
        if let Some(pr_id) = parsed.1.pr_id() {
            by_pr.entry(pr_id).or_default().push(parsed);
        }
    }
    for pr in summaries.iter_mut() {
        let Some(entries) = by_pr.get(pr.node_id.as_str()) else {
            continue;
        };
        for (entry, mutation) in entries.iter().copied() {
            // Comments and reviews show their state on the detail, not on the PR's row.
            if !crate::send::prs::is_summary_write(mutation) {
                continue;
            }
            match entry.state {
                crate::replica::write_queue::EntryState::Pending
                | crate::replica::write_queue::EntryState::Sending
                | crate::replica::write_queue::EntryState::Unknown => {
                    // Only draft toggles apply optimistically to summary state;
                    // merge NEVER marks a PR as merged until confirmed!
                    if let crate::send::Mutation::SetPrDraft(m) = mutation {
                        pr.is_draft = m.is_draft;
                    }
                    // A new title shows at once; a refusal puts the old one back.
                    if let crate::send::Mutation::SetPrText(m) = mutation
                        && m.field == crate::send::TextField::Title
                    {
                        pr.title.clone_from(&m.target);
                    }
                    // A requested reviewer shows at once; a refusal takes it away again.
                    if let crate::send::Mutation::RequestPrReviewer(m) = mutation {
                        pr.requested_reviewers = with_requested_reviewer(
                            std::mem::take(&mut pr.requested_reviewers),
                            RequestedReviewer {
                                login: m.reviewer_login.clone(),
                                avatar_url: String::new(),
                                is_team: false,
                            },
                        );
                    }
                    // An unknown outcome is not sent again: say why it waits.
                    let unknown = entry.state == crate::replica::write_queue::EntryState::Unknown;
                    pr.write = Some(if entry.attempts > 0 || unknown {
                        ItemWrite::Retrying {
                            error: entry.error.clone().unwrap_or_default(),
                        }
                    } else {
                        ItemWrite::Pending
                    });
                }
                crate::replica::write_queue::EntryState::Rejected => {
                    pr.write = Some(ItemWrite::Rejected {
                        reason: entry
                            .error
                            .clone()
                            .unwrap_or_else(|| "GitHub refused the change.".into()),
                    });
                }
                crate::replica::write_queue::EntryState::Confirmed => {}
            }
        }
    }
}

/// Where a queued write to a comment stands, for the comment it names.
fn comment_write_of(entry: &crate::replica::write_queue::Entry, refused: &str) -> CommentWrite {
    use crate::replica::write_queue::EntryState;
    match entry.state {
        EntryState::Rejected => CommentWrite::Rejected {
            reason: entry.error.clone().unwrap_or_else(|| refused.to_string()),
        },
        EntryState::Unknown => CommentWrite::Unconfirmed,
        _ if entry.attempts > 0 => CommentWrite::Retrying {
            error: entry.error.clone().unwrap_or_default(),
        },
        _ => CommentWrite::Pending,
    }
}

/// Applies pending/rejected PR comment and review overlays onto a `PullRequestDetail`.
pub(crate) fn apply_detail_overlays(
    state: &Writer,
    detail: &mut PullRequestDetail,
) -> Result<(), DbError> {
    apply_summary_overlays(state, std::slice::from_mut(&mut detail.summary))?;
    let entries = crate::replica::write_queue::entries(state)?;
    for entry in entries {
        let Ok(mutation) = serde_json::from_str::<crate::send::Mutation>(&entry.payload) else {
            continue;
        };
        match mutation {
            crate::send::Mutation::PostPrComment(post) if post.pr_id == detail.summary.node_id => {
                match entry.state {
                    crate::replica::write_queue::EntryState::Pending
                    | crate::replica::write_queue::EntryState::Sending
                    | crate::replica::write_queue::EntryState::Unknown => {
                        let write_state =
                            if entry.state == crate::replica::write_queue::EntryState::Unknown {
                                CommentWrite::Unconfirmed
                            } else if entry.attempts > 0 {
                                CommentWrite::Retrying {
                                    error: entry.error.clone().unwrap_or_default(),
                                }
                            } else {
                                CommentWrite::Pending
                            };
                        detail.comments.push(PrComment {
                            node_id: post.local_id,
                            database_id: 0,
                            pr_id: post.pr_id,
                            repo: post.repo,
                            pr_number: post.pr_number,
                            author_login: post.author_login,
                            author_avatar_url: String::new(),
                            body: post.body,
                            created_at: post.created_at.clone(),
                            updated_at: post.created_at,
                            write: Some(write_state),
                        });
                    }
                    crate::replica::write_queue::EntryState::Rejected => {
                        detail.comments.push(PrComment {
                            node_id: post.local_id,
                            database_id: 0,
                            pr_id: post.pr_id,
                            repo: post.repo,
                            pr_number: post.pr_number,
                            author_login: post.author_login,
                            author_avatar_url: String::new(),
                            body: post.body,
                            created_at: post.created_at.clone(),
                            updated_at: post.created_at,
                            write: Some(CommentWrite::Rejected {
                                reason: entry
                                    .error
                                    .clone()
                                    .unwrap_or_else(|| "GitHub refused the comment.".into()),
                            }),
                        });
                    }
                    crate::replica::write_queue::EntryState::Confirmed => {}
                }
            }
            crate::send::Mutation::SetPrText(text)
                if text.pr_id == detail.summary.node_id
                    && text.field == crate::send::TextField::Body =>
            {
                // A new description shows at once; a refusal shows GitHub's again (the summary
                // carries the reason).
                if matches!(
                    entry.state,
                    crate::replica::write_queue::EntryState::Pending
                        | crate::replica::write_queue::EntryState::Sending
                        | crate::replica::write_queue::EntryState::Unknown
                ) {
                    detail.body = text.target;
                }
            }
            crate::send::Mutation::EditComment(edit)
                if edit.pr_id.as_deref() == Some(detail.summary.node_id.as_str()) =>
            {
                let write = comment_write_of(&entry, "GitHub refused the edit.");
                let rejected = entry.state == crate::replica::write_queue::EntryState::Rejected;
                if let Some(comment) = detail
                    .comments
                    .iter_mut()
                    .find(|c| c.node_id == edit.comment_id)
                {
                    if !rejected {
                        comment.body = edit.body;
                    }
                    // The oldest unsettled entry holds the comment, so its state is the one shown.
                    if !matches!(
                        &comment.write,
                        Some(w) if !matches!(w, CommentWrite::Rejected { .. })
                    ) {
                        comment.write = Some(write);
                    }
                }
            }
            crate::send::Mutation::DeleteComment(delete)
                if delete.pr_id.as_deref() == Some(detail.summary.node_id.as_str()) =>
            {
                if entry.state == crate::replica::write_queue::EntryState::Rejected {
                    if let Some(comment) = detail
                        .comments
                        .iter_mut()
                        .find(|c| c.node_id == delete.comment_id)
                    {
                        comment.write =
                            Some(comment_write_of(&entry, "GitHub refused the delete."));
                    }
                } else {
                    // A delete hides the comment at once.
                    detail.comments.retain(|c| c.node_id != delete.comment_id);
                }
            }
            crate::send::Mutation::SubmitPrReview(rev) if rev.pr_id == detail.summary.node_id => {
                let write = match entry.state {
                    crate::replica::write_queue::EntryState::Pending
                    | crate::replica::write_queue::EntryState::Sending
                        if entry.attempts == 0 =>
                    {
                        ItemWrite::Pending
                    }
                    // Retrying, or an unknown outcome that is not sent again: say why it waits.
                    crate::replica::write_queue::EntryState::Pending
                    | crate::replica::write_queue::EntryState::Sending
                    | crate::replica::write_queue::EntryState::Unknown => ItemWrite::Retrying {
                        error: entry.error.clone().unwrap_or_default(),
                    },
                    crate::replica::write_queue::EntryState::Rejected => ItemWrite::Rejected {
                        reason: entry
                            .error
                            .clone()
                            .unwrap_or_else(|| "GitHub refused the review.".into()),
                    },
                    crate::replica::write_queue::EntryState::Confirmed => continue,
                };
                detail.reviews.push(PrReview {
                    node_id: rev.local_id,
                    pr_id: rev.pr_id,
                    author: PrAuthor {
                        login: rev.author_login,
                        avatar_url: String::new(),
                        is_bot: false,
                    },
                    state: rev.event.review_state(),
                    body: rev.body,
                    commit_oid: rev.head_oid,
                    submitted_at: rev.submitted_at,
                    write: Some(write),
                });
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Storage;

    fn review(body: &str) -> PrReview {
        PrReview {
            node_id: "PRR_1".into(),
            pr_id: "PR_1".into(),
            author: PrAuthor {
                login: "octo".into(),
                avatar_url: String::new(),
                is_bot: false,
            },
            state: ReviewState::Commented,
            body: body.into(),
            commit_oid: "sha_1".into(),
            submitted_at: "2026-12-12T10:00:00Z".into(),
            write: None,
        }
    }

    fn file(path: &str, additions: u32) -> PrFile {
        PrFile {
            pr_id: "PR_1".into(),
            path: path.into(),
            additions,
            deletions: 0,
            status: "modified".into(),
        }
    }

    fn changed(c: &Changed) -> bool {
        c.pull_requests == ["PR_1"]
    }

    fn stored_paths(storage: &Storage) -> Vec<String> {
        storage
            .cache_reader
            .call(|c| {
                let mut stmt = c.prepare("SELECT path FROM pr_file ORDER BY path")?;
                let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
                rows.collect()
            })
            .unwrap()
    }

    #[test]
    fn an_edited_review_body_is_a_change() {
        let storage = Storage::open_in_memory().unwrap();
        let cache = &storage.cache;
        assert!(changed(
            &apply_pr_reviews(cache, "PR_1".into(), vec![review("a")]).unwrap()
        ));
        assert!(!changed(
            &apply_pr_reviews(cache, "PR_1".into(), vec![review("a")]).unwrap()
        ));
        assert!(changed(
            &apply_pr_reviews(cache, "PR_1".into(), vec![review("edited")]).unwrap()
        ));
    }

    #[test]
    fn unchanged_files_are_no_change_and_a_full_list_drops_gone_files() {
        let storage = Storage::open_in_memory().unwrap();
        let cache = &storage.cache;
        let both = vec![file("a.rs", 1), file("b.rs", 2)];
        assert!(changed(
            &apply_pr_files(cache, "PR_1".into(), both.clone(), true).unwrap()
        ));
        assert!(
            !changed(&apply_pr_files(cache, "PR_1".into(), both, true).unwrap()),
            "the same files again change nothing"
        );
        // A partial page never removes anything.
        assert!(!changed(
            &apply_pr_files(cache, "PR_1".into(), vec![file("a.rs", 1)], false).unwrap()
        ));
        assert_eq!(stored_paths(&storage), ["a.rs", "b.rs"]);
        // The whole list without b.rs: it is gone from the PR.
        assert!(changed(
            &apply_pr_files(cache, "PR_1".into(), vec![file("a.rs", 3)], true).unwrap()
        ));
        assert_eq!(stored_paths(&storage), ["a.rs"]);
    }
}
