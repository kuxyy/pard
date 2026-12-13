//! Wires the M7 (pull requests and checks) and M9 (Actions runs) producers into the Inbox.
//!
//! `Engine::advance` calls [`apply`] after every read and send, in the same way it hands M10's
//! release transitions to the Inbox:
//!
//! - **PR facts** (`pr_fact`, written by the M7 readers and confirmed writes) are consumed once,
//!   tracked in `inbox_fact_seen` (both live in `cache.db`, so a rebuild replays them together).
//!   A fact is marked seen once it is decided; one that depends on an author not yet known as
//!   an agent (an open PR's opening or a failed check on its current head) stays pending and is
//!   read again on each advance, so an agent named later still raises its alert, while a PR
//!   closed or a head moved meanwhile decides it with no alert. Nothing is consumed before the
//!   viewer is known. Alerts are keyed by their subject, so a replayed fact raises no duplicate.
//!   An agent's PR opened, a review requested from the viewer and a review received on the
//!   viewer's PR raise PR alerts. A failed check on the current head of a viewer or agent PR
//!   raises or enriches the check alert of that head.
//! - **PR rollup samples**: every PR the advance changed is sampled against its current head.
//!   A failing rollup raises the check alert even before check details arrive (and repeated
//!   failing samples stay one occurrence); a passing rollup is a recovery that closes the
//!   occurrence and retires its alert; a new head, a close or a merge retires the old head's
//!   alerts.
//! - **Run transitions** (`actions_run_transition`, keyed in `Changed::actions_transitions`):
//!   an active failed or stuck transition raises its alert per run and attempt; a stuck
//!   condition cleared by progress or completion retires the stuck alert; a later attempt that
//!   succeeds retires the failed alerts of the earlier attempts.

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};

use crate::clock::Timestamp;
use crate::db::{DbError, Storage};
use crate::model::RepoRef;
use crate::prs::{
    ActionsJobRef, AuthorClass, CheckRollupState, CheckStepInfo, PrFact, classify_pr_author,
};
use crate::replica::Changed;

use super::model::{
    CheckSignalState, FailedCheckDetail, InboxReason, PrAlertInput, PrCheckAlertInput,
    RunAlertInput, RunAlertKind, local_row_key,
};
use super::store::{CheckEpisodes, ingest_pr_alert, ingest_pr_check, ingest_run_alert};

/// Who the viewer is and which logins are agents, for author classification.
#[derive(Debug, Clone, Default)]
pub(crate) struct Audience {
    pub(crate) viewer: Option<String>,
    pub(crate) agents: Vec<String>,
}

impl Audience {
    fn class(&self, login: &str, is_bot: bool) -> AuthorClass {
        classify_pr_author(login, is_bot, self.viewer.as_deref(), &self.agents)
    }

    fn is_viewer(&self, login: &str) -> bool {
        self.viewer
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case(login))
    }

    /// Viewer and agent PRs are the ones whose checks need the viewer (M8 contract).
    fn watches_checks_of(&self, pr: &PrRow) -> bool {
        matches!(
            self.class(&pr.author, pr.author_is_bot),
            AuthorClass::Viewer | AuthorClass::Agent
        )
    }
}

/// Feeds new PR facts, the changed PRs' rollups and the changed run transitions into the Inbox.
/// Returns the Inbox rows it raised, refreshed or retired.
///
/// Check failure episodes live in `state.db` (`CheckEpisodes`): read before the `cache.db`
/// transaction and saved after it, so each transaction stays on one file.
pub(crate) fn apply(
    storage: &Storage,
    changed: &Changed,
    audience: Audience,
) -> Result<Changed, DbError> {
    let changed_prs: BTreeSet<String> = changed.pull_requests.iter().cloned().collect();
    let transitions: BTreeSet<String> = changed.actions_transitions.iter().cloned().collect();
    let runs: BTreeSet<String> = changed.actions_runs.iter().cloned().collect();
    let episodes = CheckEpisodes::load(&storage.state)?;
    let (out, episodes) = storage.cache.call(move |c| {
        let mut episodes = episodes;
        let tx = c.transaction()?;
        let mut rows = Vec::new();
        consume_pr_facts(&tx, &audience, &mut episodes, &mut rows)?;
        for pr_id in &changed_prs {
            sample_pr_rollup(&tx, &audience, &mut episodes, pr_id, &mut rows)?;
        }
        for key in &transitions {
            apply_run_transition(&tx, key, &mut rows)?;
        }
        for key in &runs {
            retire_recovered_run(&tx, key, &mut rows)?;
        }
        tx.commit()?;
        let mut out = Changed {
            inbox: rows,
            ..Changed::default()
        };
        out.dedup();
        Ok((out, episodes))
    })?;
    episodes.save(&storage.state)?;
    Ok(out)
}

/// The PR fields the Inbox needs, read from `cache.db`'s `pull_request`.
struct PrRow {
    repo: RepoRef,
    repo_id: String,
    number: u64,
    title: String,
    author: String,
    author_is_bot: bool,
    state: String,
    head_oid: String,
    rollup: CheckRollupState,
}

fn read_pr(tx: &Connection, pr_id: &str) -> rusqlite::Result<Option<PrRow>> {
    tx.query_row(
        "SELECT repo, repo_id, number, title, author_login, state, head_oid, check_rollup,
                author_is_bot
         FROM pull_request WHERE node_id = ?1",
        [pr_id],
        |r| {
            let repo: String = r.get(0)?;
            let number: i64 = r.get(2)?;
            let rollup: String = r.get(7)?;
            Ok(PrRow {
                repo: parse_repo(&repo),
                repo_id: r.get(1)?,
                number: u64::try_from(number).unwrap_or(0),
                title: r.get(3)?,
                author: r.get(4)?,
                author_is_bot: r.get::<_, i64>(8)? != 0,
                state: r.get(5)?,
                head_oid: r.get(6)?,
                rollup: CheckRollupState::parse(&rollup),
            })
        },
    )
    .optional()
}

fn parse_repo(full_name: &str) -> RepoRef {
    let (owner, name) = full_name.split_once('/').unwrap_or((full_name, ""));
    RepoRef::new(owner, name)
}

fn non_empty(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_string())
}

fn consume_pr_facts(
    tx: &Connection,
    audience: &Audience,
    episodes: &mut CheckEpisodes,
    rows: &mut Vec<String>,
) -> rusqlite::Result<()> {
    // Who reviews and whose PR it is are unknown until the viewer is: decide nothing yet.
    if audience.viewer.is_none() {
        return Ok(());
    }
    let facts: Vec<(String, String)> = {
        let mut stmt = tx.prepare_cached(
            "SELECT fact_key, payload FROM pr_fact
             WHERE fact_key NOT IN (SELECT fact_key FROM inbox_fact_seen)
             ORDER BY occurred_at ASC, fact_key ASC",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    for (key, payload) in facts {
        // A payload this build cannot read is skipped once, like any other decided fact.
        let decided = match serde_json::from_str::<PrFact>(&payload) {
            Ok(fact) => ingest_fact(tx, audience, episodes, fact, rows)? == Decision::Decided,
            Err(_) => true,
        };
        if !decided {
            continue;
        }
        tx.execute(
            "INSERT OR IGNORE INTO inbox_fact_seen (fact_key) VALUES (?1)",
            [&key],
        )?;
    }
    Ok(())
}

/// Whether a fact is done with, or waits for its author to be known as an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Decided,
    Pending,
}

fn ingest_fact(
    tx: &Connection,
    audience: &Audience,
    episodes: &mut CheckEpisodes,
    fact: PrFact,
    rows: &mut Vec<String>,
) -> rusqlite::Result<Decision> {
    let key = match fact {
        PrFact::PrOpened {
            pr_id,
            repo,
            repo_id,
            number,
            author_login,
            title,
            occurred_at,
        } => {
            let pr = read_pr(tx, &pr_id)?;
            let is_bot = pr.as_ref().is_some_and(|pr| pr.author_is_bot);
            match audience.class(&author_login, is_bot) {
                AuthorClass::Agent => {}
                AuthorClass::Viewer => return Ok(Decision::Decided),
                // Someone else's PR, while open, may still turn out to be an agent's.
                AuthorClass::Other if pr.is_some_and(|pr| pr.state == "open") => {
                    return Ok(Decision::Pending);
                }
                AuthorClass::Other => return Ok(Decision::Decided),
            }
            ingest_pr_alert(
                tx,
                PrAlertInput::AgentPrOpened {
                    repo,
                    repo_id: non_empty(&repo_id),
                    pr_id,
                    number,
                    title,
                    author_login,
                    observed_at: occurred_at,
                },
            )?
        }
        PrFact::ReviewRequested {
            pr_id,
            repo,
            repo_id,
            number,
            title,
            reviewer_login,
            occurred_at,
        } => {
            if !audience.is_viewer(&reviewer_login) {
                return Ok(Decision::Decided);
            }
            ingest_pr_alert(
                tx,
                PrAlertInput::ReviewRequested {
                    repo,
                    repo_id: non_empty(&repo_id),
                    pr_id,
                    number,
                    title,
                    event_id: format!("requested-{}", reviewer_login.to_ascii_lowercase()),
                    requester_login: None,
                    observed_at: occurred_at,
                },
            )?
        }
        PrFact::ReviewReceived {
            pr_id,
            review_id,
            repo,
            repo_id,
            number,
            title,
            author_login,
            state,
            occurred_at,
            ..
        } => {
            // On the viewer's own PR, from someone else.
            let Some(pr) = read_pr(tx, &pr_id)? else {
                return Ok(Decision::Decided);
            };
            if !audience.is_viewer(&pr.author) || audience.is_viewer(&author_login) {
                return Ok(Decision::Decided);
            }
            ingest_pr_alert(
                tx,
                PrAlertInput::ReviewReceived {
                    repo,
                    repo_id: non_empty(&repo_id),
                    pr_id,
                    number,
                    title,
                    event_id: review_id,
                    reviewer_login: author_login,
                    review_state: state.as_str().to_string(),
                    observed_at: occurred_at,
                },
            )?
        }
        PrFact::CheckFailed {
            pr_id,
            head_oid,
            context_key,
            check_name,
            actions_job,
            occurred_at,
            ..
        } => {
            let Some(pr) = read_pr(tx, &pr_id)? else {
                return Ok(Decision::Decided);
            };
            // A late fact for an old head or a closed PR raises nothing.
            if pr.state != "open" || pr.head_oid != head_oid {
                return Ok(Decision::Decided);
            }
            // Someone else's current head may still turn out to be an agent's.
            if !audience.watches_checks_of(&pr) {
                return Ok(Decision::Pending);
            }
            let failed_step = failed_step_of(tx, &pr.repo, &head_oid, &context_key)?;
            ingest_pr_check(
                tx,
                episodes,
                PrCheckAlertInput {
                    repo: pr.repo,
                    repo_id: non_empty(&pr.repo_id),
                    pr_id,
                    number: pr.number,
                    pr_title: pr.title,
                    head_oid,
                    state: CheckSignalState::Failing,
                    observed_at: occurred_at,
                    failed_check: Some(FailedCheckDetail {
                        check_id: Some(context_key.clone()),
                        attempt_id: Some(context_key),
                        name: check_name,
                        failed_step,
                        job_id: actions_job.map(|job| job.job_id),
                    }),
                },
            )?
        }
    };
    rows.extend(key);
    Ok(Decision::Decided)
}

/// The first failed step M7's job lookup found for a check context, when it found one.
fn failed_step_of(
    tx: &Connection,
    repo: &RepoRef,
    head_oid: &str,
    context_key: &str,
) -> rusqlite::Result<Option<String>> {
    let info: Option<String> = tx
        .query_row(
            "SELECT step_info FROM check_context
             WHERE repo = ?1 AND head_oid = ?2 AND context_key = ?3",
            params![repo.full_name(), head_oid, context_key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(info
        .and_then(|json| serde_json::from_str::<CheckStepInfo>(&json).ok())
        .and_then(|info| match info {
            CheckStepInfo::Available { failed_steps } => {
                failed_steps.into_iter().next().map(|s| s.name)
            }
            _ => None,
        }))
}

/// The first failed check context M7 stored for `head_oid`, so a rollup sample keeps the
/// details (job, failed step) an earlier fact or read brought instead of erasing them.
fn first_failed_check(
    tx: &Connection,
    repo: &RepoRef,
    head_oid: &str,
) -> rusqlite::Result<Option<FailedCheckDetail>> {
    let row: Option<(String, String, Option<String>)> = tx
        .query_row(
            "SELECT context_key, name, actions_job FROM check_context
             WHERE repo = ?1 AND head_oid = ?2
               AND lower(conclusion) IN
                   ('failure', 'error', 'timed_out', 'startup_failure', 'action_required')
             ORDER BY context_key LIMIT 1",
            params![repo.full_name(), head_oid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((context_key, name, job)) = row else {
        return Ok(None);
    };
    let job_id = job
        .and_then(|json| serde_json::from_str::<ActionsJobRef>(&json).ok())
        .map(|job| job.job_id);
    let failed_step = failed_step_of(tx, repo, head_oid, &context_key)?;
    Ok(Some(FailedCheckDetail {
        check_id: Some(context_key.clone()),
        attempt_id: Some(context_key),
        name,
        failed_step,
        job_id,
    }))
}

/// Check alerts of `pr_id` whose head is not `keep_head` (or all of them when `None`) are
/// retired, and the episodes of those heads closed.
fn retire_check_alerts(
    tx: &Connection,
    episodes: &mut CheckEpisodes,
    pr_id: &str,
    keep_head: Option<&str>,
    rows: &mut Vec<String>,
) -> rusqlite::Result<()> {
    episodes.close_heads(pr_id, keep_head);
    let reason = InboxReason::CheckFailed;
    let keys: Vec<String> = {
        let mut stmt = tx.prepare_cached(
            "SELECT row_key, occurrence FROM inbox_alert WHERE reason = ?1 AND subject_id = ?2",
        )?;
        stmt.query_map(params![reason.key_segment(), pr_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .filter_map(Result::ok)
        .filter(|(_, occurrence)| {
            keep_head.is_none_or(|head| !occurrence.starts_with(&format!("{head}:")))
        })
        .map(|(key, _)| key)
        .collect()
    };
    for key in keys {
        tx.execute("DELETE FROM inbox_alert WHERE row_key = ?1", [&key])?;
        rows.push(key);
    }
    Ok(())
}

fn sample_pr_rollup(
    tx: &Connection,
    audience: &Audience,
    episodes: &mut CheckEpisodes,
    pr_id: &str,
    rows: &mut Vec<String>,
) -> rusqlite::Result<()> {
    let Some(pr) = read_pr(tx, pr_id)? else {
        return Ok(());
    };
    if pr.state != "open" {
        // Merged or closed: its checks no longer need anyone.
        return retire_check_alerts(tx, episodes, pr_id, None, rows);
    }
    // A new head detaches the old head's failure.
    retire_check_alerts(tx, episodes, pr_id, Some(&pr.head_oid), rows)?;
    if !audience.watches_checks_of(&pr) || pr.head_oid.is_empty() {
        return Ok(());
    }
    let state = if pr.rollup.is_failing() {
        CheckSignalState::Failing
    } else if pr.rollup == CheckRollupState::Success {
        CheckSignalState::Passing
    } else {
        CheckSignalState::Pending
    };
    let observed_at: String = tx.query_row(
        "SELECT updated_at FROM pull_request WHERE node_id = ?1",
        [pr_id],
        |r| r.get(0),
    )?;
    let recovered = state == CheckSignalState::Passing;
    let failed_check = if state == CheckSignalState::Failing {
        first_failed_check(tx, &pr.repo, &pr.head_oid)?
    } else {
        None
    };
    rows.extend(ingest_pr_check(
        tx,
        episodes,
        PrCheckAlertInput {
            repo: pr.repo,
            repo_id: non_empty(&pr.repo_id),
            pr_id: pr_id.to_string(),
            number: pr.number,
            pr_title: pr.title,
            head_oid: pr.head_oid.clone(),
            state,
            observed_at,
            failed_check,
        },
    )?);
    if recovered {
        // The failure is fixed: its alert no longer needs the viewer.
        retire_check_alerts(tx, episodes, pr_id, None, rows)?;
    }
    Ok(())
}

struct TransitionRow {
    repo: RepoRef,
    run_id: i64,
    workflow_name: String,
    run_name: String,
    attempt: i64,
    kind: String,
    occurred_at: i64,
    active: bool,
    head_branch: String,
}

fn apply_run_transition(
    tx: &Connection,
    key: &str,
    rows: &mut Vec<String>,
) -> rusqlite::Result<()> {
    let transition = tx
        .query_row(
            "SELECT repo, run_id, workflow_name, run_name, attempt, kind, occurred_at, active,
                    head_branch
             FROM actions_run_transition WHERE key = ?1",
            [key],
            |r| {
                let repo: String = r.get(0)?;
                Ok(TransitionRow {
                    repo: parse_repo(&repo),
                    run_id: r.get(1)?,
                    workflow_name: r.get(2)?,
                    run_name: r.get(3)?,
                    attempt: r.get(4)?,
                    kind: r.get(5)?,
                    occurred_at: r.get(6)?,
                    active: r.get::<_, i64>(7)? != 0,
                    head_branch: r.get(8)?,
                })
            },
        )
        .optional()?;
    let Some(t) = transition else {
        return Ok(());
    };
    let kind = if t.kind == "stuck" {
        RunAlertKind::Stuck
    } else {
        RunAlertKind::Failed
    };
    let run_id = t.run_id.to_string();
    let attempt = u32::try_from(t.attempt).unwrap_or(1);
    if !t.active {
        if kind == RunAlertKind::Stuck {
            // Progress or completion cleared the stuck condition.
            let row_key = local_row_key(
                &InboxReason::RunStuck,
                &run_id,
                &format!("attempt-{attempt}"),
            );
            if tx.execute("DELETE FROM inbox_alert WHERE row_key = ?1", [&row_key])? > 0 {
                rows.push(row_key);
            }
        }
        return Ok(());
    }
    let title = if t.run_name.trim().is_empty() {
        t.workflow_name.clone()
    } else {
        t.run_name
    };
    rows.extend(ingest_run_alert(
        tx,
        RunAlertInput {
            repo: t.repo,
            repo_id: None,
            run_id,
            attempt,
            workflow_name: t.workflow_name,
            title,
            branch: non_empty(&t.head_branch),
            kind,
            observed_at: Timestamp(t.occurred_at).to_iso(),
        },
    )?);
    Ok(())
}

/// A run whose current attempt completed successfully retires the failed alerts of its earlier
/// attempts: a re-run fixed them.
fn retire_recovered_run(
    tx: &Connection,
    store_key: &str,
    rows: &mut Vec<String>,
) -> rusqlite::Result<()> {
    let Some((repo, run_id)) = store_key.rsplit_once(':') else {
        return Ok(());
    };
    let Ok(run_id) = run_id.parse::<i64>() else {
        return Ok(());
    };
    let current: Option<(i64, String, Option<String>)> = tx
        .query_row(
            "SELECT attempt, status, conclusion FROM actions_run WHERE repo = ?1 AND id = ?2",
            params![repo, run_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((attempt, status, conclusion)) = current else {
        return Ok(());
    };
    if status != "completed" || conclusion.as_deref() != Some("success") {
        return Ok(());
    }
    let reason = InboxReason::RunFailed;
    let keys: Vec<String> = {
        let mut stmt = tx.prepare_cached(
            "SELECT row_key, occurrence FROM inbox_alert
             WHERE reason = ?1 AND subject_id = ?2 AND repo = ?3",
        )?;
        stmt.query_map(
            params![reason.key_segment(), run_id.to_string(), repo],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )?
        .filter_map(Result::ok)
        .filter(|(_, occurrence)| {
            occurrence
                .strip_prefix("attempt-")
                .and_then(|n| n.parse::<i64>().ok())
                .is_some_and(|n| n < attempt)
        })
        .map(|(key, _)| key)
        .collect()
    };
    for key in keys {
        tx.execute("DELETE FROM inbox_alert WHERE row_key = ?1", [&key])?;
        rows.push(key);
    }
    Ok(())
}
