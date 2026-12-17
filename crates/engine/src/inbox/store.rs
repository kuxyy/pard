//! SQLite persistence and projection for Milestone 8 (Inbox).
//!
//! Remote threads and derived alert occurrences live in `cache.db` (rebuildable); snooze, mute,
//! local-only read and done revisions and queued remote mark-read and mark-done writes live in
//! `state.db` (ADR-0003).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, params};

use crate::clock::Timestamp;
use crate::db::{DbError, Storage, Writer};
use crate::model::RepoRef;
use crate::releases::ReleaseTransition;
use crate::replica::Changed;
use crate::replica::write_queue::{self, EntryState};
use crate::send::Mutation;

#[cfg(test)]
use super::model::InboxInput;
use super::model::{
    CheckSignalState, FailedCheckDetail, InboxItem, InboxReason, InboxSource, InboxTarget,
    InboxVisibility, InboxWrite, PrAlertInput, PrCheckAlertInput, ReleaseDraftAlertInput,
    RemoteNotification, RunAlertInput, RunAlertKind, local_row_key, local_state_key,
    parse_subject_number, thread_state_key,
};

/// Local visibility row from `state.db`'s `notification_state`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LocalStateRow {
    pub(crate) snoozed_until_ms: Option<i64>,
    pub(crate) muted: bool,
}

impl LocalStateRow {
    pub(crate) fn visibility(self, now: Timestamp) -> InboxVisibility {
        if self.muted {
            InboxVisibility::Muted
        } else if let Some(until_ms) = self.snoozed_until_ms
            && now.0 < until_ms
        {
            InboxVisibility::Snoozed { until_ms }
        } else {
            InboxVisibility::Visible
        }
    }
}

/// What a write-queue `MarkThreadRead` or `MarkThreadDone` entry overlays on a thread.
#[derive(Debug, Clone)]
struct ThreadWriteOverlay {
    observed_revision: String,
    write: InboxWrite,
}

/// Persists GitHub notification threads into `cache.db` in one transaction.
/// Returns `Changed { inbox }` with only the thread IDs that were inserted or updated.
pub(crate) fn apply_notifications(
    cache: &Writer,
    threads: Vec<RemoteNotification>,
) -> Result<Changed, DbError> {
    if threads.is_empty() {
        return Ok(Changed::default());
    }
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        {
            let mut upsert = tx.prepare_cached(
                "INSERT INTO notification
                     (thread_id, repo, repo_id, reason, subject_type, subject_title,
                      subject_url, latest_comment_url, subject_id, subject_number,
                      unread, updated_at, last_read_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT (thread_id) DO UPDATE SET
                     repo = excluded.repo,
                     repo_id = COALESCE(excluded.repo_id, notification.repo_id),
                     reason = excluded.reason,
                     subject_type = excluded.subject_type,
                     subject_title = excluded.subject_title,
                     subject_url = excluded.subject_url,
                     latest_comment_url = excluded.latest_comment_url,
                     subject_id = COALESCE(excluded.subject_id, notification.subject_id),
                     subject_number = COALESCE(excluded.subject_number, notification.subject_number),
                     unread = excluded.unread,
                     updated_at = excluded.updated_at,
                     last_read_at = excluded.last_read_at
                 WHERE excluded.updated_at > notification.updated_at
                    OR (excluded.updated_at = notification.updated_at
                        AND (excluded.unread <> notification.unread
                             OR excluded.subject_title <> notification.subject_title
                             OR excluded.reason <> notification.reason
                             OR COALESCE(excluded.subject_url, '') <> COALESCE(notification.subject_url, '')))
                 RETURNING thread_id",
            )?;
            for thread in threads {
                let number = thread
                    .subject_number
                    .or_else(|| parse_subject_number(thread.subject_url.as_deref()))
                    .map(|n| i64::try_from(n).unwrap_or(i64::MAX));
                let row: Option<String> = upsert
                    .query_row(
                        params![
                            thread.thread_id,
                            thread.repo.full_name(),
                            thread.repo_id,
                            thread.reason,
                            thread.subject_type,
                            thread.subject_title,
                            thread.subject_url,
                            thread.latest_comment_url,
                            thread.subject_id,
                            number,
                            i64::from(thread.unread),
                            thread.updated_at,
                            thread.last_read_at,
                        ],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(id) = row {
                    changed.push(id);
                }
            }
        }
        tx.commit()?;
        Ok(Changed {
            inbox: changed,
            ..Changed::default()
        })
    })
}

/// Settles a confirmed `205 Reset Content` mark-read on a GitHub thread without a response body.
/// Only marks the thread read if its cached `updated_at <= observed_revision`, preserving any
/// newer unread update that arrived while the PATCH was in flight.
pub(crate) fn settle_thread_read(
    cache: &Writer,
    thread_id: String,
    observed_revision: String,
) -> Result<bool, DbError> {
    cache.call(move |c| {
        let rows = c.execute(
            "UPDATE notification
             SET unread = 0, last_read_at = COALESCE(last_read_at, ?2)
             WHERE thread_id = ?1 AND updated_at <= ?2 AND unread = 1",
            params![thread_id, observed_revision],
        )?;
        Ok(rows > 0)
    })
}

/// Settles a confirmed `204 No Content` mark-done on a GitHub thread: keeps `observed_revision`
/// as the thread's done mark, so it stays out of the Inbox while its `updated_at` is not newer.
/// A newer update that arrived while the DELETE was in flight keeps the thread in the Inbox.
/// Returns whether the done mark moved.
pub(crate) fn settle_thread_done(
    cache: &Writer,
    thread_id: String,
    observed_revision: String,
) -> Result<bool, DbError> {
    cache.call(move |c| {
        let rows = c.execute(
            "UPDATE notification SET done_revision = ?2
             WHERE thread_id = ?1 AND (done_revision IS NULL OR done_revision < ?2)",
            params![thread_id, observed_revision],
        )?;
        Ok(rows > 0)
    })
}

/// Looks up the cached `thread_id` and current `updated_at` of a notification thread.
pub(crate) fn read_thread_revision(
    conn: &Connection,
    thread_id: &str,
) -> rusqlite::Result<Option<(String, bool)>> {
    conn.query_row(
        "SELECT updated_at, unread FROM notification WHERE thread_id = ?1",
        [thread_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0)),
    )
    .optional()
}

/// Checks whether a local alert with `row_key` exists in `cache.db`, returning its revision.
pub(crate) fn read_alert_revision(
    conn: &Connection,
    row_key: &str,
) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT revision FROM inbox_alert WHERE row_key = ?1",
        [row_key],
        |r| r.get(0),
    )
    .optional()
}

/// Ingests typed producer inputs from M7 (PRs & checks), M9 (Actions runs) and M10 (draft
/// releases) into `cache.db`, preserving occurrence identity across replays and restarts. The
/// producers reach the same rows through `advance` (`inbox::producers`); the tests of the Inbox
/// hand inputs in directly.
#[cfg(test)]
pub(crate) fn ingest_inputs(
    storage: &Storage,
    inputs: Vec<InboxInput>,
) -> Result<Changed, DbError> {
    if inputs.is_empty() {
        return Ok(Changed::default());
    }
    let episodes = CheckEpisodes::load(&storage.state)?;
    let (changed, episodes) = storage.cache.call(move |c| {
        let mut episodes = episodes;
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        for input in inputs {
            match input {
                InboxInput::Pr(pr) => {
                    if let Some(key) = ingest_pr_alert(&tx, pr)? {
                        changed.push(key);
                    }
                }
                InboxInput::PrCheck(check) => {
                    if let Some(key) = ingest_pr_check(&tx, &mut episodes, check)? {
                        changed.push(key);
                    }
                }
                InboxInput::Run(run) => {
                    if let Some(key) = ingest_run_alert(&tx, run)? {
                        changed.push(key);
                    }
                }
                InboxInput::ReleaseDraft(release) => {
                    if let Some(key) = ingest_release_draft(&tx, release)? {
                        changed.push(key);
                    }
                }
            }
        }
        tx.commit()?;
        let mut result = Changed {
            inbox: changed,
            ..Changed::default()
        };
        result.dedup();
        Ok((result, episodes))
    })?;
    episodes.save(&storage.state)?;
    Ok(changed)
}

/// PR check failure episodes per `(pr_id, head_oid)`, kept in `state.db` (`inbox_check_state`)
/// so a cache rebuild never restarts them. Loaded before the `cache.db` transaction that raises
/// or retires check alerts, changed in memory there, and saved after it: each transaction stays
/// on one file. A crash between the two keeps the episode as it was, so the next sample raises
/// the same occurrence again (a replay updates the same row).
#[derive(Debug, Default)]
pub(crate) struct CheckEpisodes {
    rows: BTreeMap<(String, String), (Option<String>, i64)>,
    dirty: BTreeSet<(String, String)>,
}

impl CheckEpisodes {
    pub(crate) fn load(state: &Writer) -> Result<CheckEpisodes, DbError> {
        state.call(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT pr_id, head_oid, active_occurrence, episode FROM inbox_check_state",
            )?;
            let rows = stmt
                .query_map([], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?))))?
                .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
            Ok(CheckEpisodes {
                rows,
                dirty: BTreeSet::new(),
            })
        })
    }

    /// Writes the episodes that changed, in one `state.db` transaction.
    pub(crate) fn save(self, state: &Writer) -> Result<(), DbError> {
        if self.dirty.is_empty() {
            return Ok(());
        }
        state.call(move |c| {
            let tx = c.transaction()?;
            for key in &self.dirty {
                let Some((active, episode)) = self.rows.get(key) else {
                    continue;
                };
                tx.execute(
                    "INSERT INTO inbox_check_state (pr_id, head_oid, active_occurrence, episode)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (pr_id, head_oid) DO UPDATE SET
                         active_occurrence = excluded.active_occurrence,
                         episode = excluded.episode",
                    params![key.0, key.1, active, episode],
                )?;
            }
            tx.commit()
        })
    }

    fn get(&self, pr_id: &str, head_oid: &str) -> (Option<String>, i64) {
        self.rows
            .get(&(pr_id.to_string(), head_oid.to_string()))
            .cloned()
            .unwrap_or((None, 0))
    }

    fn set(&mut self, pr_id: &str, head_oid: &str, active: Option<String>, episode: i64) {
        let key = (pr_id.to_string(), head_oid.to_string());
        if self.rows.get(&key) != Some(&(active.clone(), episode)) {
            self.rows.insert(key.clone(), (active, episode));
            self.dirty.insert(key);
        }
    }

    /// Ends the open episode of every head of `pr_id` but `keep_head` (all of them when `None`):
    /// its alert was retired, so the next failure there is a new occurrence (a PR closed and
    /// reopened on the same failing head starts again).
    pub(crate) fn close_heads(&mut self, pr_id: &str, keep_head: Option<&str>) {
        let closing: Vec<(String, String)> = self
            .rows
            .iter()
            .filter(|((pr, head), (active, _))| {
                pr == pr_id && active.is_some() && keep_head.is_none_or(|keep| keep != head)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in closing {
            if let Some((active, _)) = self.rows.get_mut(&key) {
                *active = None;
            }
            self.dirty.insert(key);
        }
    }
}

struct AlertRowWrite {
    row_key: String,
    state_key: String,
    source: InboxSource,
    repo: RepoRef,
    repo_id: Option<String>,
    reason: InboxReason,
    subject_id: String,
    occurrence: String,
    title: String,
    detail: Option<String>,
    event_time: String,
    revision: String,
    target: Option<InboxTarget>,
    /// When true, preserves the original `event_time` on replay (e.g. draft first observed).
    preserve_first_time: bool,
}

/// Title, detail, event time, revision and target JSON of a stored alert.
type AlertSnapshot = (String, Option<String>, String, String, Option<String>);

fn upsert_alert(tx: &Connection, row: AlertRowWrite) -> rusqlite::Result<Option<String>> {
    let target_json = row
        .target
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;

    let existing: Option<AlertSnapshot> = tx
        .query_row(
            "SELECT title, detail, event_time, revision, target_json
             FROM inbox_alert WHERE row_key = ?1",
            [&row.row_key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;

    match existing {
        None => {
            tx.execute(
                "INSERT INTO inbox_alert
                     (row_key, state_key, source, repo, repo_id, reason, subject_id, occurrence,
                      title, detail, event_time, revision, target_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    row.row_key,
                    row.state_key,
                    row.source.as_str(),
                    row.repo.full_name(),
                    row.repo_id,
                    row.reason.key_segment(),
                    row.subject_id,
                    row.occurrence,
                    row.title,
                    row.detail,
                    row.event_time,
                    row.revision,
                    target_json,
                ],
            )?;
            Ok(Some(row.row_key))
        }
        Some((old_title, old_detail, old_time, old_rev, old_target)) => {
            let next_time = if row.preserve_first_time {
                old_time.clone()
            } else if row.event_time > old_time {
                row.event_time.clone()
            } else {
                old_time.clone()
            };
            let next_rev = if row.preserve_first_time {
                old_rev.clone()
            } else if row.revision > old_rev {
                row.revision.clone()
            } else {
                old_rev.clone()
            };
            let next_detail = row.detail.or(old_detail.clone());
            let next_target = target_json.or(old_target.clone());
            if old_title == row.title
                && old_detail == next_detail
                && old_time == next_time
                && old_rev == next_rev
                && old_target == next_target
            {
                return Ok(None);
            }
            tx.execute(
                "UPDATE inbox_alert
                 SET repo = ?2,
                     repo_id = COALESCE(?3, repo_id),
                     title = ?4,
                     detail = ?5,
                     event_time = ?6,
                     revision = ?7,
                     target_json = ?8
                 WHERE row_key = ?1",
                params![
                    row.row_key,
                    row.repo.full_name(),
                    row.repo_id,
                    row.title,
                    next_detail,
                    next_time,
                    next_rev,
                    next_target,
                ],
            )?;
            Ok(Some(row.row_key))
        }
    }
}

pub(super) fn ingest_pr_alert(
    tx: &Connection,
    pr: PrAlertInput,
) -> rusqlite::Result<Option<String>> {
    let row = match pr {
        PrAlertInput::AgentPrOpened {
            repo,
            repo_id,
            pr_id,
            number,
            title,
            author_login,
            observed_at,
        } => {
            let reason = InboxReason::AgentPrOpened;
            let occurrence = "opened".to_string();
            AlertRowWrite {
                row_key: local_row_key(&reason, &pr_id, &occurrence),
                state_key: local_state_key(&reason, &pr_id),
                source: InboxSource::PullRequest,
                target: Some(InboxTarget::PullRequest {
                    repo: repo.clone(),
                    repo_id: repo_id.clone(),
                    pr_id: Some(pr_id.clone()),
                    number,
                }),
                repo,
                repo_id,
                reason,
                subject_id: pr_id,
                occurrence,
                title,
                detail: Some(format!("Opened by {author_login}")),
                revision: observed_at.clone(),
                event_time: observed_at,
                preserve_first_time: true,
            }
        }
        PrAlertInput::ReviewRequested {
            repo,
            repo_id,
            pr_id,
            number,
            title,
            event_id,
            requester_login,
            observed_at,
        } => {
            let reason = InboxReason::ReviewRequested;
            AlertRowWrite {
                row_key: local_row_key(&reason, &pr_id, &event_id),
                state_key: local_state_key(&reason, &pr_id),
                source: InboxSource::PullRequest,
                target: Some(InboxTarget::PullRequest {
                    repo: repo.clone(),
                    repo_id: repo_id.clone(),
                    pr_id: Some(pr_id.clone()),
                    number,
                }),
                repo,
                repo_id,
                reason,
                subject_id: pr_id,
                occurrence: event_id,
                title,
                detail: requester_login.map(|who| format!("Review requested by {who}")),
                revision: observed_at.clone(),
                event_time: observed_at,
                preserve_first_time: false,
            }
        }
        PrAlertInput::ReviewReceived {
            repo,
            repo_id,
            pr_id,
            number,
            title,
            event_id,
            reviewer_login,
            review_state,
            observed_at,
        } => {
            let reason = InboxReason::ReviewReceived;
            AlertRowWrite {
                row_key: local_row_key(&reason, &pr_id, &event_id),
                state_key: local_state_key(&reason, &pr_id),
                source: InboxSource::PullRequest,
                target: Some(InboxTarget::PullRequest {
                    repo: repo.clone(),
                    repo_id: repo_id.clone(),
                    pr_id: Some(pr_id.clone()),
                    number,
                }),
                repo,
                repo_id,
                reason,
                subject_id: pr_id,
                occurrence: event_id,
                title,
                detail: Some(format!("{reviewer_login}: {review_state}")),
                revision: observed_at.clone(),
                event_time: observed_at,
                preserve_first_time: false,
            }
        }
    };
    upsert_alert(tx, row)
}

pub(super) fn ingest_pr_check(
    tx: &Connection,
    episodes: &mut CheckEpisodes,
    check: PrCheckAlertInput,
) -> rusqlite::Result<Option<String>> {
    let (active_occurrence, episode) = episodes.get(&check.pr_id, &check.head_oid);

    match check.state {
        CheckSignalState::Passing => {
            // Recovery: clear active_occurrence so a subsequent failure starts a new occurrence.
            if active_occurrence.is_some() {
                episodes.set(&check.pr_id, &check.head_oid, None, episode);
            }
            Ok(None)
        }
        CheckSignalState::Pending => Ok(None),
        CheckSignalState::Failing => {
            let (occurrence, next_episode) = match active_occurrence {
                Some(occ) => (occ, episode),
                None => {
                    let next_ep = episode + 1;
                    let occ = match check
                        .failed_check
                        .as_ref()
                        .and_then(|d| d.attempt_id.as_deref())
                        .filter(|s| !s.is_empty())
                    {
                        Some(attempt) if next_ep == 1 => attempt.to_string(),
                        Some(attempt) => format!("{attempt}#{next_ep}"),
                        None => format!("rollup-{next_ep}"),
                    };
                    (occ, next_ep)
                }
            };
            episodes.set(
                &check.pr_id,
                &check.head_oid,
                Some(occurrence.clone()),
                next_episode,
            );

            let reason = InboxReason::CheckFailed;
            let occ_key = format!("{}:{}", check.head_oid, occurrence);
            let detail = format_check_detail(check.failed_check.as_ref());
            let target = InboxTarget::PullRequestChecks {
                repo: check.repo.clone(),
                repo_id: check.repo_id.clone(),
                pr_id: Some(check.pr_id.clone()),
                number: check.number,
                head_oid: check.head_oid,
                check_id: check.failed_check.as_ref().and_then(|d| d.check_id.clone()),
                job_id: check.failed_check.as_ref().and_then(|d| d.job_id),
            };

            upsert_alert(
                tx,
                AlertRowWrite {
                    row_key: local_row_key(&reason, &check.pr_id, &occ_key),
                    state_key: local_state_key(&reason, &check.pr_id),
                    source: InboxSource::PullRequestCheck,
                    repo: check.repo,
                    repo_id: check.repo_id,
                    reason,
                    subject_id: check.pr_id,
                    occurrence: occ_key,
                    title: check.pr_title,
                    detail,
                    event_time: check.observed_at.clone(),
                    revision: check.observed_at,
                    target: Some(target),
                    preserve_first_time: false,
                },
            )
        }
    }
}

fn format_check_detail(detail: Option<&FailedCheckDetail>) -> Option<String> {
    let d = detail?;
    match &d.failed_step {
        Some(step) if !step.is_empty() => Some(format!("{} — failed at {step}", d.name)),
        _ => Some(format!("Check failed: {}", d.name)),
    }
}

pub(super) fn ingest_run_alert(
    tx: &Connection,
    run: RunAlertInput,
) -> rusqlite::Result<Option<String>> {
    let reason = match run.kind {
        RunAlertKind::Failed => InboxReason::RunFailed,
        RunAlertKind::Stuck => InboxReason::RunStuck,
    };
    let occurrence = format!("attempt-{}", run.attempt);
    let detail = match (&run.branch, run.kind) {
        (Some(branch), RunAlertKind::Failed) => Some(format!(
            "{} on {branch} failed (attempt {})",
            run.workflow_name, run.attempt
        )),
        (Some(branch), RunAlertKind::Stuck) => Some(format!(
            "{} on {branch} stuck (attempt {})",
            run.workflow_name, run.attempt
        )),
        (None, RunAlertKind::Failed) => Some(format!(
            "{} failed (attempt {})",
            run.workflow_name, run.attempt
        )),
        (None, RunAlertKind::Stuck) => Some(format!(
            "{} stuck (attempt {})",
            run.workflow_name, run.attempt
        )),
    };
    upsert_alert(
        tx,
        AlertRowWrite {
            row_key: local_row_key(&reason, &run.run_id, &occurrence),
            state_key: local_state_key(&reason, &run.run_id),
            source: InboxSource::ActionsRun,
            target: Some(InboxTarget::RunAttempt {
                repo: run.repo.clone(),
                repo_id: run.repo_id.clone(),
                run_id: run.run_id.clone(),
                attempt: run.attempt,
            }),
            repo: run.repo,
            repo_id: run.repo_id,
            reason,
            subject_id: run.run_id,
            occurrence,
            title: run.title,
            detail,
            revision: run.observed_at.clone(),
            event_time: run.observed_at,
            preserve_first_time: false,
        },
    )
}

fn ingest_release_draft(
    tx: &Connection,
    release: ReleaseDraftAlertInput,
) -> rusqlite::Result<Option<String>> {
    let reason = InboxReason::ReleaseDraft;
    let occurrence = "observed".to_string();
    let detail = Some(format!("Draft release {}", release.tag_name));
    upsert_alert(
        tx,
        AlertRowWrite {
            row_key: local_row_key(&reason, &release.release_id, &occurrence),
            state_key: local_state_key(&reason, &release.release_id),
            source: InboxSource::ReleaseDraft,
            target: Some(InboxTarget::Release {
                repo: release.repo.clone(),
                repo_id: release.repo_id.clone(),
                release_id: release.release_id.clone(),
                tag_name: release.tag_name,
            }),
            repo: release.repo,
            repo_id: release.repo_id,
            reason,
            subject_id: release.release_id,
            occurrence,
            title: release.title,
            detail,
            revision: release.observed_at.clone(),
            event_time: release.observed_at,
            // Draft first observed, once per release ID.
            preserve_first_time: true,
        },
    )
}

/// Wires M10's release lifecycle into the Inbox, in order: a draft created or edited raises or
/// refreshes its alert (first observation keeps its time and revision, so an edit never brings
/// it back as unread); a publication or deletion retires it. Returns the Inbox rows touched.
pub(crate) fn apply_release_transitions(
    cache: &Writer,
    transitions: &[ReleaseTransition],
) -> Result<Changed, DbError> {
    if transitions.is_empty() {
        return Ok(Changed::default());
    }
    let transitions = transitions.to_vec();
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        for transition in transitions {
            match transition {
                ReleaseTransition::DraftCreated {
                    release_id,
                    repo,
                    tag_name,
                    name,
                    at,
                }
                | ReleaseTransition::DraftUpdated {
                    release_id,
                    repo,
                    tag_name,
                    name,
                    at,
                } => {
                    let title = if name.trim().is_empty() {
                        tag_name.clone()
                    } else {
                        name
                    };
                    let input = ReleaseDraftAlertInput {
                        repo,
                        repo_id: None,
                        release_id,
                        tag_name,
                        title,
                        observed_at: at,
                    };
                    if let Some(key) = ingest_release_draft(&tx, input)? {
                        changed.push(key);
                    }
                }
                ReleaseTransition::Published { release_id, .. }
                | ReleaseTransition::DraftDeleted { release_id, .. } => {
                    let reason = InboxReason::ReleaseDraft;
                    let key = local_row_key(&reason, &release_id, "observed");
                    if tx.execute("DELETE FROM inbox_alert WHERE row_key = ?1", [&key])? > 0 {
                        changed.push(key);
                    }
                }
            }
        }
        tx.commit()?;
        let mut result = Changed {
            inbox: changed,
            ..Changed::default()
        };
        result.dedup();
        Ok(result)
    })
}

/// Stores a snooze deadline in `state.db`. Does not affect mute or remote read state.
pub(crate) fn set_snooze(state: &Writer, state_key: String, until_ms: i64) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "INSERT INTO notification_state (state_key, snoozed_until_ms, muted)
             VALUES (?1, ?2, 0)
             ON CONFLICT (state_key) DO UPDATE SET snoozed_until_ms = excluded.snoozed_until_ms",
            params![state_key, until_ms],
        )?;
        Ok(())
    })
}

/// Clears a snooze in `state.db` (undo snooze). Keeps mute intact if muted.
pub(crate) fn clear_snooze(state: &Writer, state_key: String) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "UPDATE notification_state SET snoozed_until_ms = NULL WHERE state_key = ?1",
            [&state_key],
        )?;
        c.execute(
            "DELETE FROM notification_state
             WHERE state_key = ?1 AND snoozed_until_ms IS NULL AND muted = 0",
            [&state_key],
        )?;
        Ok(())
    })
}

/// Sets or clears mute in `state.db`. Mute wins over snooze and hides later occurrences.
pub(crate) fn set_muted(state: &Writer, state_key: String, muted: bool) -> Result<(), DbError> {
    state.call(move |c| {
        if muted {
            c.execute(
                "INSERT INTO notification_state (state_key, snoozed_until_ms, muted)
                 VALUES (?1, NULL, 1)
                 ON CONFLICT (state_key) DO UPDATE SET muted = 1",
                [&state_key],
            )?;
        } else {
            c.execute(
                "UPDATE notification_state SET muted = 0 WHERE state_key = ?1",
                [&state_key],
            )?;
            c.execute(
                "DELETE FROM notification_state
                 WHERE state_key = ?1 AND snoozed_until_ms IS NULL AND muted = 0",
                [&state_key],
            )?;
        }
        Ok(())
    })
}

/// Stores the observed read revision of a local-only alert in `state.db`.
pub(crate) fn mark_local_read(
    state: &Writer,
    row_key: String,
    observed_revision: String,
) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "INSERT INTO inbox_local_read (row_key, read_revision)
             VALUES (?1, ?2)
             ON CONFLICT (row_key) DO UPDATE SET
                 read_revision = CASE
                     WHEN excluded.read_revision > inbox_local_read.read_revision
                     THEN excluded.read_revision
                     ELSE inbox_local_read.read_revision
                 END",
            params![row_key, observed_revision],
        )?;
        Ok(())
    })
}

/// Stores the observed done revision of a local-only alert in `state.db`: the alert leaves the
/// Inbox until a newer revision.
pub(crate) fn mark_local_done(
    state: &Writer,
    row_key: String,
    observed_revision: String,
) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "INSERT INTO inbox_local_done (row_key, done_revision)
             VALUES (?1, ?2)
             ON CONFLICT (row_key) DO UPDATE SET
                 done_revision = CASE
                     WHEN excluded.done_revision > inbox_local_done.done_revision
                     THEN excluded.done_revision
                     ELSE inbox_local_done.done_revision
                 END",
            params![row_key, observed_revision],
        )?;
        Ok(())
    })
}

/// Clears expired snooze deadlines (`snoozed_until_ms <= now`) in `state.db` and returns:
/// `(expired_state_keys, earliest_future_snooze_ms)`.
pub(crate) fn expire_snoozes(
    state: &Writer,
    now: Timestamp,
) -> Result<(Vec<String>, Option<Timestamp>), DbError> {
    state.call(move |c| {
        let tx = c.transaction()?;
        let expired: Vec<String> = {
            let mut stmt = tx.prepare_cached(
                "SELECT state_key FROM notification_state
                 WHERE snoozed_until_ms IS NOT NULL AND snoozed_until_ms <= ?1",
            )?;
            stmt.query_map([now.0], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        if !expired.is_empty() {
            tx.execute(
                "UPDATE notification_state
                 SET snoozed_until_ms = NULL
                 WHERE snoozed_until_ms IS NOT NULL AND snoozed_until_ms <= ?1",
                [now.0],
            )?;
            tx.execute(
                "DELETE FROM notification_state
                 WHERE snoozed_until_ms IS NULL AND muted = 0",
                [],
            )?;
        }
        let next: Option<i64> = tx
            .query_row(
                "SELECT MIN(snoozed_until_ms) FROM notification_state
                 WHERE snoozed_until_ms IS NOT NULL AND muted = 0 AND snoozed_until_ms > ?1",
                [now.0],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        tx.commit()?;
        Ok((expired, next.map(Timestamp)))
    })
}

/// Finds all current inbox row keys matching any of the given `state_keys`, for emitting
/// `Changed { inbox }` when local visibility changes.
pub(crate) fn row_keys_for_state_keys(
    storage: &Storage,
    state_keys: &[String],
) -> Result<Vec<String>, DbError> {
    if state_keys.is_empty() {
        return Ok(Vec::new());
    }
    let wanted: BTreeSet<&str> = state_keys.iter().map(String::as_str).collect();
    let mut keys = Vec::new();
    storage.cache_reader.call(|c| {
        {
            let mut stmt = c.prepare_cached("SELECT thread_id FROM notification")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                if wanted.contains(thread_state_key(&id).as_str()) {
                    keys.push(id);
                }
            }
        }
        {
            let mut stmt = c.prepare_cached("SELECT row_key, state_key FROM inbox_alert")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let row_key: String = row.get(0)?;
                let state_key: String = row.get(1)?;
                if wanted.contains(state_key.as_str()) {
                    keys.push(row_key);
                }
            }
        }
        Ok(())
    })?;
    Ok(keys)
}

fn load_visibility_map(state: &Writer) -> Result<HashMap<String, LocalStateRow>, DbError> {
    state.call(|c| {
        let mut stmt =
            c.prepare_cached("SELECT state_key, snoozed_until_ms, muted FROM notification_state")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    LocalStateRow {
                        snoozed_until_ms: r.get(1)?,
                        muted: r.get::<_, i64>(2)? != 0,
                    },
                ))
            })?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    })
}

fn load_local_reads(state: &Writer) -> Result<HashMap<String, String>, DbError> {
    state.call(|c| {
        let mut stmt = c.prepare_cached("SELECT row_key, read_revision FROM inbox_local_read")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    })
}

fn load_local_dones(state: &Writer) -> Result<HashMap<String, String>, DbError> {
    state.call(|c| {
        let mut stmt = c.prepare_cached("SELECT row_key, done_revision FROM inbox_local_done")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    })
}

/// The write queue's thread overlays, by thread ID: mark-read ones, then mark-done ones.
type ThreadOverlays = (
    HashMap<String, ThreadWriteOverlay>,
    HashMap<String, ThreadWriteOverlay>,
);

fn load_thread_write_overlays(state: &Writer) -> Result<ThreadOverlays, DbError> {
    let entries = write_queue::entries(state)?;
    let mut reads: HashMap<String, ThreadWriteOverlay> = HashMap::new();
    let mut dones: HashMap<String, ThreadWriteOverlay> = HashMap::new();
    for entry in entries {
        let (overlays, thread_id, observed_revision) =
            match serde_json::from_str::<Mutation>(&entry.payload) {
                Ok(Mutation::MarkThreadRead {
                    thread_id,
                    observed_revision,
                    ..
                }) => (&mut reads, thread_id, observed_revision),
                Ok(Mutation::MarkThreadDone {
                    thread_id,
                    observed_revision,
                    ..
                }) => (&mut dones, thread_id, observed_revision),
                _ => continue,
            };
        let write = match entry.state {
            EntryState::Pending | EntryState::Sending | EntryState::Unknown => {
                if let Some(err) = entry.error {
                    InboxWrite::Retrying { error: err }
                } else {
                    InboxWrite::Pending
                }
            }
            EntryState::Rejected => InboxWrite::Rejected {
                reason: entry
                    .error
                    .unwrap_or_else(|| "GitHub refused the change".to_string()),
            },
            EntryState::Confirmed => InboxWrite::Pending,
        };
        overlays.insert(
            thread_id,
            ThreadWriteOverlay {
                observed_revision,
                write,
            },
        );
    }
    Ok((reads, dones))
}

struct StoredAlert {
    row_key: String,
    state_key: String,
    source: InboxSource,
    repo: RepoRef,
    repo_id: Option<String>,
    reason: InboxReason,
    subject_id: String,
    title: String,
    detail: Option<String>,
    event_time: String,
    revision: String,
    target: Option<InboxTarget>,
}

/// Projects GitHub threads + local alerts + write overlay + local visibility into sorted
/// [`InboxItem`] rows (newest first, then by key).
pub(crate) fn read_inbox(
    storage: &Storage,
    now: Timestamp,
    only_keys: Option<&[String]>,
) -> Result<Vec<InboxItem>, DbError> {
    let visibility_map = load_visibility_map(&storage.state)?;
    let local_reads = load_local_reads(&storage.state)?;
    let local_dones = load_local_dones(&storage.state)?;
    let (write_overlays, done_overlays) = load_thread_write_overlays(&storage.state)?;

    let wanted: Option<BTreeSet<String>> = only_keys.map(|keys| keys.iter().cloned().collect());
    let (threads, alerts, subjects) = storage.cache_reader.call(move |c| {
        let threads = read_notifications_raw(c)?;
        let alerts = read_alerts_raw(c)?;
        // With `only_keys`, only the threads that can show (theirs) or hide (an alert of the
        // same repository they combine with) a wanted row need their subject looked up.
        let alert_repos: Option<BTreeSet<String>> = wanted.as_ref().map(|wanted| {
            alerts
                .iter()
                .filter(|a| wanted.contains(&a.row_key))
                .map(|a| a.repo.full_name())
                .collect()
        });
        let needed = |thread: &RemoteNotification| match (&wanted, &alert_repos) {
            (Some(wanted), Some(repos)) => {
                wanted.contains(&thread.thread_id) || repos.contains(&thread.repo.full_name())
            }
            _ => true,
        };
        let subjects =
            resolve_subject_ids(c, threads.iter().map(|(t, _)| t).filter(|t| needed(t)))?;
        Ok((threads, alerts, subjects))
    })?;

    // Index local alerts by (subject_id, reason_key, event_time) so we only combine a GitHub
    // thread with a local alert when they identify the exact same occurrence via known IDs.
    let mut alerts_by_occurrence: HashMap<(String, String, String), usize> = HashMap::new();
    for (idx, alert) in alerts.iter().enumerate() {
        alerts_by_occurrence.insert(
            (
                alert.subject_id.clone(),
                alert.reason.key_segment().to_string(),
                alert.event_time.clone(),
            ),
            idx,
        );
    }
    let mut consumed_alerts = vec![false; alerts.len()];

    let mut items: Vec<InboxItem> = Vec::with_capacity(threads.len() + alerts.len());

    for (thread, done_revision) in threads {
        let reason = InboxReason::from_wire(&thread.reason);
        // GitHub's REST threads carry no node ID: the subject is resolved from the cache by
        // number (issue, PR) or release ID, tag or name.
        let subject_id = subjects.get(&thread.thread_id).cloned();
        let mut target = resolve_thread_target(&thread, subject_id.as_deref());
        let mut detail = None;

        // Combine only when known subject_id, reason, and occurrence timestamp match.
        if let Some(subject_id) = &subject_id {
            let lookup = (
                subject_id.clone(),
                reason.key_segment().to_string(),
                thread.updated_at.clone(),
            );
            if let Some(&idx) = alerts_by_occurrence.get(&lookup) {
                consumed_alerts[idx] = true;
                if let Some(alert_target) = &alerts[idx].target {
                    target = Some(alert_target.clone());
                }
                detail = alerts[idx].detail.clone();
            }
        }

        let mut unread = thread.unread;
        let mut write = None;
        if let Some(overlay) = write_overlays.get(&thread.thread_id) {
            match &overlay.write {
                InboxWrite::Pending | InboxWrite::Retrying { .. } => {
                    // Only mask unread when no newer unread update arrived in flight.
                    if thread.updated_at <= overlay.observed_revision {
                        unread = false;
                    }
                    write = Some(overlay.write.clone());
                }
                InboxWrite::Rejected { .. } | InboxWrite::DoneRejected { .. } => {
                    // Restore unread state from cache and surface rejection reason.
                    write = Some(overlay.write.clone());
                }
            }
        }

        // Done (confirmed in the cache, or queued) hides the thread, and the alert it combines
        // with, until newer activity moves `updated_at` past the revision marked done.
        if done_revision
            .as_deref()
            .is_some_and(|done| thread.updated_at.as_str() <= done)
        {
            continue;
        }
        if let Some(overlay) = done_overlays.get(&thread.thread_id) {
            match &overlay.write {
                InboxWrite::Pending | InboxWrite::Retrying { .. } => {
                    if thread.updated_at <= overlay.observed_revision {
                        continue;
                    }
                }
                InboxWrite::Rejected { reason } | InboxWrite::DoneRejected { reason } => {
                    // Back in the Inbox, saying why.
                    write = Some(InboxWrite::DoneRejected {
                        reason: reason.clone(),
                    });
                }
            }
        }

        let state_key = thread_state_key(&thread.thread_id);
        let visibility = visibility_map
            .get(&state_key)
            .copied()
            .unwrap_or_default()
            .visibility(now);

        items.push(InboxItem {
            key: thread.thread_id.clone(),
            state_key,
            thread_id: Some(thread.thread_id),
            source: InboxSource::GitHubThread,
            repo: thread.repo,
            repo_id: thread.repo_id,
            reason,
            title: thread.subject_title,
            detail,
            event_time: thread.updated_at.clone(),
            revision: thread.updated_at,
            unread,
            target,
            visibility,
            write,
        });
    }

    for (idx, alert) in alerts.into_iter().enumerate() {
        if consumed_alerts[idx]
            || local_dones
                .get(&alert.row_key)
                .is_some_and(|done_rev| alert.revision <= *done_rev)
        {
            continue;
        }
        let unread = local_reads
            .get(&alert.row_key)
            .is_none_or(|read_rev| alert.revision > *read_rev);
        let visibility = visibility_map
            .get(&alert.state_key)
            .copied()
            .unwrap_or_default()
            .visibility(now);

        items.push(InboxItem {
            key: alert.row_key,
            state_key: alert.state_key,
            thread_id: None,
            source: alert.source,
            repo: alert.repo,
            repo_id: alert.repo_id,
            reason: alert.reason,
            title: alert.title,
            detail: alert.detail,
            event_time: alert.event_time,
            revision: alert.revision,
            unread,
            target: alert.target,
            visibility,
            write: None,
        });
    }

    // Sort newest first, then by key ascending.
    items.sort_by(|a, b| {
        b.event_time
            .cmp(&a.event_time)
            .then_with(|| a.key.cmp(&b.key))
    });

    if let Some(keys) = only_keys {
        let wanted: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
        items.retain(|item| wanted.contains(item.key.as_str()));
    }

    Ok(items)
}

/// Every cached thread, with the revision GitHub confirmed as done, if any.
fn read_notifications_raw(
    conn: &Connection,
) -> rusqlite::Result<Vec<(RemoteNotification, Option<String>)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT thread_id, repo, repo_id, reason, subject_type, subject_title,
                subject_url, latest_comment_url, subject_id, subject_number,
                unread, updated_at, last_read_at, done_revision
         FROM notification",
    )?;
    stmt.query_map([], |r| {
        let repo_str: String = r.get(1)?;
        let repo = parse_repo(&repo_str)?;
        let number: Option<i64> = r.get(9)?;
        let thread = RemoteNotification {
            thread_id: r.get(0)?,
            repo,
            repo_id: r.get(2)?,
            reason: r.get(3)?,
            subject_type: r.get(4)?,
            subject_title: r.get(5)?,
            subject_url: r.get(6)?,
            latest_comment_url: r.get(7)?,
            subject_id: r.get(8)?,
            subject_number: number.and_then(|n| u64::try_from(n).ok()),
            unread: r.get::<_, i64>(10)? != 0,
            updated_at: r.get(11)?,
            last_read_at: r.get(12)?,
        };
        Ok((thread, r.get(13)?))
    })?
    .collect()
}

fn read_alerts_raw(conn: &Connection) -> rusqlite::Result<Vec<StoredAlert>> {
    let mut stmt = conn.prepare_cached(
        "SELECT row_key, state_key, source, repo, repo_id, reason, subject_id,
                title, detail, event_time, revision, target_json
         FROM inbox_alert",
    )?;
    stmt.query_map([], |r| {
        let source_str: String = r.get(2)?;
        let source = InboxSource::parse(&source_str).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                2,
                Type::Text,
                format!("unknown inbox source {source_str}").into(),
            )
        })?;
        let repo_str: String = r.get(3)?;
        let repo = parse_repo(&repo_str)?;
        let reason_str: String = r.get(5)?;
        let target_json: Option<String> = r.get(11)?;
        let target = target_json
            .map(|raw| serde_json::from_str::<InboxTarget>(&raw))
            .transpose()
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(11, Type::Text, Box::new(e)))?;
        Ok(StoredAlert {
            row_key: r.get(0)?,
            state_key: r.get(1)?,
            source,
            repo,
            repo_id: r.get(4)?,
            reason: InboxReason::from_wire(&reason_str),
            subject_id: r.get(6)?,
            title: r.get(7)?,
            detail: r.get(8)?,
            event_time: r.get(9)?,
            revision: r.get(10)?,
            target,
        })
    })?
    .collect()
}

/// The node ID of each thread's subject, by thread ID: GitHub's when the thread has it, or
/// the one the cache knows for its number (issue, pull request) or its release (database ID
/// from the subject URL, then tag, then name). A subject the cache does not know is left out:
/// links go only through known IDs.
fn resolve_subject_ids<'a>(
    conn: &Connection,
    threads: impl Iterator<Item = &'a RemoteNotification>,
) -> rusqlite::Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    for thread in threads {
        if let Some(id) = &thread.subject_id {
            out.insert(thread.thread_id.clone(), id.clone());
            continue;
        }
        let repo = thread.repo.full_name();
        let number = thread
            .subject_number
            .or_else(|| parse_subject_number(thread.subject_url.as_deref()))
            .and_then(|n| i64::try_from(n).ok());
        let found: Option<String> = match thread.subject_type.as_str() {
            "Issue" => match number {
                Some(number) => conn
                    .prepare_cached("SELECT node_id FROM issue WHERE repo = ?1 AND number = ?2")?
                    .query_row(params![repo, number], |r| r.get(0))
                    .optional()?,
                None => None,
            },
            "PullRequest" => match number {
                Some(number) => conn
                    .prepare_cached(
                        "SELECT node_id FROM pull_request WHERE repo = ?1 AND number = ?2",
                    )?
                    .query_row(params![repo, number], |r| r.get(0))
                    .optional()?,
                None => None,
            },
            "Release" => resolve_release_id(conn, &repo, thread)?,
            _ => None,
        };
        if let Some(id) = found {
            out.insert(thread.thread_id.clone(), id);
        }
    }
    Ok(out)
}

fn resolve_release_id(
    conn: &Connection,
    repo: &str,
    thread: &RemoteNotification,
) -> rusqlite::Result<Option<String>> {
    if let Some(database_id) = parse_release_database_id(thread.subject_url.as_deref()) {
        let found = conn
            .prepare_cached("SELECT node_id FROM release WHERE repo = ?1 AND database_id = ?2")?
            .query_row(params![repo, database_id], |r| r.get(0))
            .optional()?;
        if found.is_some() {
            return Ok(found);
        }
    }
    // The thread's title is the release's name, or its tag when it has none.
    for column in ["tag_name", "name"] {
        let found: Vec<String> = conn
            .prepare_cached(&format!(
                "SELECT node_id FROM release WHERE repo = ?1 AND {column} = ?2 LIMIT 2"
            ))?
            .query_map(params![repo, thread.subject_title], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        // Only a single match identifies the release.
        if let [only] = found.as_slice() {
            return Ok(Some(only.clone()));
        }
    }
    Ok(None)
}

/// The release database ID of a subject URL such as
/// `https://api.github.com/repos/owner/name/releases/123`.
fn parse_release_database_id(subject_url: Option<&str>) -> Option<i64> {
    let url = subject_url?;
    let (_, id) = url.trim_end_matches('/').rsplit_once("/releases/")?;
    id.parse::<i64>().ok()
}

fn resolve_thread_target(
    thread: &RemoteNotification,
    subject_id: Option<&str>,
) -> Option<InboxTarget> {
    let number = thread
        .subject_number
        .or_else(|| parse_subject_number(thread.subject_url.as_deref()));

    match thread.subject_type.as_str() {
        "Issue" => {
            let num = number?;
            Some(InboxTarget::Issue {
                repo: thread.repo.clone(),
                repo_id: thread.repo_id.clone(),
                issue_id: subject_id.map(str::to_string),
                number: num,
            })
        }
        "PullRequest" => {
            let num = number?;
            Some(InboxTarget::PullRequest {
                repo: thread.repo.clone(),
                repo_id: thread.repo_id.clone(),
                pr_id: subject_id.map(str::to_string),
                number: num,
            })
        }
        "Release" => {
            let release_id = subject_id?.to_string();
            Some(InboxTarget::Release {
                repo: thread.repo.clone(),
                repo_id: thread.repo_id.clone(),
                release_id,
                tag_name: thread.subject_title.clone(),
            })
        }
        // CheckSuite notifications arrive with null URLs (M6 API proof); never guess links.
        _ => None,
    }
}

fn parse_repo(full_name: &str) -> rusqlite::Result<RepoRef> {
    full_name
        .split_once('/')
        .map(|(owner, name)| RepoRef::new(owner, name))
        .ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                1,
                Type::Text,
                format!("{full_name} is not owner/name").into(),
            )
        })
}
