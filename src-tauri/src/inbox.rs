//! Inbox IPC views and commands (Milestone 8).
//!
//! All actions go through `Engine::execute` (no network wait): local visibility changes apply in
//! `state.db` at once, and remote thread mark-read writes are queued and sent by `advance`.

use engine::inbox::{InboxItem, InboxSource, InboxTarget, InboxVisibility, InboxWrite};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};

use crate::{App, emit_changed};

/// Where an [`InboxItemView`] originated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum InboxSourceView {
    GitHubThread,
    PullRequest,
    PullRequestCheck,
    ActionsRun,
    ReleaseDraft,
}

impl InboxSourceView {
    fn from_engine(source: InboxSource) -> Self {
        match source {
            InboxSource::GitHubThread => InboxSourceView::GitHubThread,
            InboxSource::PullRequest => InboxSourceView::PullRequest,
            InboxSource::PullRequestCheck => InboxSourceView::PullRequestCheck,
            InboxSource::ActionsRun => InboxSourceView::ActionsRun,
            InboxSource::ReleaseDraft => InboxSourceView::ReleaseDraft,
        }
    }
}

/// Typed navigation destination for an [`InboxItemView`]. `None` leaves the row readable with an
/// unavailable open action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind")]
pub enum InboxTargetView {
    Issue {
        repo: String,
        repo_id: Option<String>,
        issue_id: Option<String>,
        number: u32,
    },
    PullRequest {
        repo: String,
        repo_id: Option<String>,
        pr_id: Option<String>,
        number: u32,
    },
    PullRequestChecks {
        repo: String,
        repo_id: Option<String>,
        pr_id: Option<String>,
        number: u32,
        head_oid: String,
        check_id: Option<String>,
        job_id: Option<String>,
    },
    RunAttempt {
        repo: String,
        repo_id: Option<String>,
        run_id: String,
        attempt: u32,
    },
    Release {
        repo: String,
        repo_id: Option<String>,
        release_id: String,
        tag_name: String,
    },
}

impl InboxTargetView {
    fn from_engine(target: InboxTarget) -> Self {
        match target {
            InboxTarget::Issue {
                repo,
                repo_id,
                issue_id,
                number,
            } => InboxTargetView::Issue {
                repo: repo.full_name(),
                repo_id,
                issue_id,
                number: u32::try_from(number).unwrap_or(u32::MAX),
            },
            InboxTarget::PullRequest {
                repo,
                repo_id,
                pr_id,
                number,
            } => InboxTargetView::PullRequest {
                repo: repo.full_name(),
                repo_id,
                pr_id,
                number: u32::try_from(number).unwrap_or(u32::MAX),
            },
            InboxTarget::PullRequestChecks {
                repo,
                repo_id,
                pr_id,
                number,
                head_oid,
                check_id,
                job_id,
            } => InboxTargetView::PullRequestChecks {
                repo: repo.full_name(),
                repo_id,
                pr_id,
                number: u32::try_from(number).unwrap_or(u32::MAX),
                head_oid,
                check_id,
                job_id: job_id.map(|id| id.to_string()),
            },
            InboxTarget::RunAttempt {
                repo,
                repo_id,
                run_id,
                attempt,
            } => InboxTargetView::RunAttempt {
                repo: repo.full_name(),
                repo_id,
                run_id,
                attempt,
            },
            InboxTarget::Release {
                repo,
                repo_id,
                release_id,
                tag_name,
            } => InboxTargetView::Release {
                repo: repo.full_name(),
                repo_id,
                release_id,
                tag_name,
            },
        }
    }
}

/// Local visibility of an [`InboxItemView`], stored in `state.db`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind")]
pub enum InboxVisibilityView {
    Visible,
    /// Hidden until `until`, GitHub-style ISO 8601 UTC text.
    Snoozed {
        until: String,
    },
    Muted,
}

impl InboxVisibilityView {
    fn from_engine(vis: InboxVisibility) -> Self {
        match vis {
            InboxVisibility::Visible => InboxVisibilityView::Visible,
            InboxVisibility::Snoozed { until_ms } => InboxVisibilityView::Snoozed {
                until: engine::clock::Timestamp(until_ms).to_iso(),
            },
            InboxVisibility::Muted => InboxVisibilityView::Muted,
        }
    }
}

/// Write status for a queued GitHub thread mark-read PATCH, or a refused mark-done DELETE (a
/// pending one hides its row).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "state")]
pub enum InboxWriteView {
    Pending,
    Retrying { error: String },
    Rejected { reason: String },
    DoneRejected { reason: String },
}

impl InboxWriteView {
    fn from_engine(write: InboxWrite) -> Self {
        match write {
            InboxWrite::Pending => InboxWriteView::Pending,
            InboxWrite::Retrying { error } => InboxWriteView::Retrying { error },
            InboxWrite::Rejected { reason } => InboxWriteView::Rejected { reason },
            InboxWrite::DoneRejected { reason } => InboxWriteView::DoneRejected { reason },
        }
    }
}

/// One projected row in the Inbox, sorted newest first then by key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct InboxItemView {
    pub key: String,
    pub state_key: String,
    pub thread_id: Option<String>,
    pub source: InboxSourceView,
    pub repo: String,
    pub repo_id: Option<String>,
    pub reason: String,
    pub title: String,
    pub detail: Option<String>,
    pub event_time: String,
    pub revision: String,
    pub unread: bool,
    pub target: Option<InboxTargetView>,
    pub visibility: InboxVisibilityView,
    pub write: Option<InboxWriteView>,
}

impl InboxItemView {
    pub(crate) fn from_engine(item: InboxItem) -> Self {
        InboxItemView {
            key: item.key,
            state_key: item.state_key,
            thread_id: item.thread_id,
            source: InboxSourceView::from_engine(item.source),
            repo: item.repo.full_name(),
            repo_id: item.repo_id,
            reason: item.reason.key_segment().to_string(),
            title: item.title,
            detail: item.detail,
            event_time: item.event_time,
            revision: item.revision,
            unread: item.unread,
            target: item.target.map(InboxTargetView::from_engine),
            visibility: InboxVisibilityView::from_engine(item.visibility),
            write: item.write.map(InboxWriteView::from_engine),
        }
    }
}

/// Marks an Inbox item read. For a GitHub thread, queues `PATCH /notifications/threads/{id}`
/// with `observed_revision`; for a local-only alert, persists the read revision in `state.db`.
#[tauri::command]
pub(crate) fn mark_inbox_read(
    app: AppHandle,
    state: State<'_, App>,
    key: String,
    observed_revision: String,
) -> Result<bool, String> {
    execute(
        &app,
        &state,
        engine::Action::MarkInboxRead {
            key,
            observed_revision,
        },
        true,
    )
}

/// Marks an Inbox item done: it leaves the Inbox at once. For a GitHub thread, queues
/// `DELETE /notifications/threads/{id}` with `observed_revision`; for a local-only alert, persists
/// the done revision in `state.db`.
#[tauri::command]
pub(crate) fn mark_inbox_done(
    app: AppHandle,
    state: State<'_, App>,
    key: String,
    observed_revision: String,
) -> Result<bool, String> {
    execute(
        &app,
        &state,
        engine::Action::MarkInboxDone {
            key,
            observed_revision,
        },
        true,
    )
}

/// Snoozes a thread or local subject/reason `state_key` until a future UTC timestamp (`until_ms`).
#[tauri::command]
pub(crate) fn snooze_inbox(
    app: AppHandle,
    state: State<'_, App>,
    state_key: String,
    until_ms: f64,
) -> Result<bool, String> {
    let deadline = snooze_deadline(until_ms)?;
    execute(
        &app,
        &state,
        engine::Action::SnoozeInbox {
            state_key,
            until_ms: deadline,
        },
        true,
    )
}

/// The snooze deadline the UI sent, in whole milliseconds. JavaScript numbers can be NaN,
/// infinite, negative or beyond `i64`, which a cast would silently saturate: those are refused
/// here, and the engine refuses a deadline in the past or after year 9999.
fn snooze_deadline(until_ms: f64) -> Result<i64, String> {
    // 2^63 is exactly representable; anything at or above it does not fit in an i64.
    const I64_LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if !until_ms.is_finite() || until_ms < 0.0 || until_ms >= I64_LIMIT {
        return Err("snooze deadline must be a valid timestamp".to_string());
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "checked above: finite, not negative and below 2^63"
    )]
    Ok(until_ms.trunc() as i64)
}

/// Clears a snooze on `state_key` (undo snooze).
#[tauri::command]
pub(crate) fn unsnooze_inbox(
    app: AppHandle,
    state: State<'_, App>,
    state_key: String,
) -> Result<bool, String> {
    execute(
        &app,
        &state,
        engine::Action::UnsnoozeInbox { state_key },
        false,
    )
}

/// Mutes a thread or local subject/reason `state_key` until unmuted, hiding future occurrences.
#[tauri::command]
pub(crate) fn mute_inbox(
    app: AppHandle,
    state: State<'_, App>,
    state_key: String,
) -> Result<bool, String> {
    execute(&app, &state, engine::Action::MuteInbox { state_key }, false)
}

/// Unmutes a previously muted `state_key`.
#[tauri::command]
pub(crate) fn unmute_inbox(
    app: AppHandle,
    state: State<'_, App>,
    state_key: String,
) -> Result<bool, String> {
    execute(
        &app,
        &state,
        engine::Action::UnmuteInbox { state_key },
        false,
    )
}

fn execute(
    app: &AppHandle,
    state: &State<'_, App>,
    action: engine::Action,
    wake_sync: bool,
) -> Result<bool, String> {
    let changed = state.engine.execute(action).map_err(|e| e.to_string())?;
    let any = !changed.is_empty();
    if any {
        emit_changed(app, &changed);
    }
    if wake_sync {
        state.wake.notify_one();
    }
    Ok(any)
}

#[cfg(test)]
mod tests {
    use super::snooze_deadline;

    #[test]
    fn a_snooze_deadline_from_the_ui_is_a_whole_finite_millisecond_in_i64() {
        assert_eq!(snooze_deadline(1_797_120_000_000.0), Ok(1_797_120_000_000));
        assert_eq!(snooze_deadline(1.5), Ok(1));
        for bad in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -1.0,
            1e20,
            9_223_372_036_854_775_808.0,
        ] {
            assert!(snooze_deadline(bad).is_err(), "{bad} must be refused");
        }
    }
}
