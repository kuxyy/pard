//! Milestone 8: Inbox — GitHub notification threads, derived alerts (M7 PRs & checks, M9 Actions
//! runs, M10 draft releases), and local visibility state (`state.db`).

pub mod model;
pub(crate) mod producers;
pub(crate) mod store;

#[cfg(test)]
mod tests;

pub use model::{
    CheckSignalState, FailedCheckDetail, InboxInput, InboxItem, InboxReason, InboxSource,
    InboxTarget, InboxVisibility, InboxWrite, PrAlertInput, PrCheckAlertInput,
    ReleaseDraftAlertInput, RemoteNotification, RunAlertInput, RunAlertKind, local_row_key,
    local_state_key, parse_subject_number, thread_state_key,
};

use crate::clock::Timestamp;
use crate::db::Storage;
use crate::replica::Changed;
use crate::replica::write_queue;
use crate::send::{ActionError, Mutation};

/// Proposes marking an inbox row read.
///
/// - If `key` is a GitHub thread, validates `observed_revision` and queues a `MarkThreadRead`
///   PATCH in `state.db` (`write_queue`).
/// - If `key` is a local-only alert, persists `observed_revision` in `state.db`
///   (`inbox_local_read`) with no remote call.
/// - Returns `ActionError::Invalid` without queueing anything on validation failure.
pub(crate) fn propose_mark_read(
    storage: &Storage,
    key: String,
    observed_revision: String,
) -> Result<Changed, ActionError> {
    if key.trim().is_empty() || observed_revision.trim().is_empty() {
        return Err(ActionError::Invalid(
            "inbox key and observed revision are required".to_string(),
        ));
    }

    let thread = storage
        .cache_reader
        .call(|c| store::read_thread_revision(c, &key))?;
    if let Some((_updated_at, _unread)) = thread {
        let mutation = Mutation::MarkThreadRead {
            key: key.clone(),
            thread_id: key.clone(),
            observed_revision,
        };
        let payload = serde_json::to_string(&mutation)
            .map_err(|e| ActionError::Invalid(format!("could not encode mark-read write: {e}")))?;
        write_queue::enqueue(&storage.state, payload)?;
        return Ok(Changed {
            inbox: vec![key],
            ..Changed::default()
        });
    }

    let alert = storage
        .cache_reader
        .call(|c| store::read_alert_revision(c, &key))?;
    if alert.is_some() {
        store::mark_local_read(&storage.state, key.clone(), observed_revision)?;
        return Ok(Changed {
            inbox: vec![key],
            ..Changed::default()
        });
    }

    Err(ActionError::Invalid(format!(
        "inbox item {key} was not found"
    )))
}

/// Proposes marking an inbox row done; the row leaves the Inbox at once.
///
/// - If `key` is a GitHub thread, queues a `MarkThreadDone` DELETE in `state.db`
///   (`write_queue`); the overlay hides the thread while it is pending and a refusal brings it
///   back with the reason.
/// - If `key` is a local-only alert, persists `observed_revision` in `state.db`
///   (`inbox_local_done`) with no remote call.
/// - Returns `ActionError::Invalid` without queueing anything on validation failure.
pub(crate) fn propose_mark_done(
    storage: &Storage,
    key: String,
    observed_revision: String,
) -> Result<Changed, ActionError> {
    if key.trim().is_empty() || observed_revision.trim().is_empty() {
        return Err(ActionError::Invalid(
            "inbox key and observed revision are required".to_string(),
        ));
    }

    let thread = storage
        .cache_reader
        .call(|c| store::read_thread_revision(c, &key))?;
    if thread.is_some() {
        let mutation = Mutation::MarkThreadDone {
            key: key.clone(),
            thread_id: key.clone(),
            observed_revision,
        };
        let payload = serde_json::to_string(&mutation)
            .map_err(|e| ActionError::Invalid(format!("could not encode mark-done write: {e}")))?;
        write_queue::enqueue(&storage.state, payload)?;
        return Ok(Changed {
            inbox: vec![key],
            ..Changed::default()
        });
    }

    let alert = storage
        .cache_reader
        .call(|c| store::read_alert_revision(c, &key))?;
    if alert.is_some() {
        store::mark_local_done(&storage.state, key.clone(), observed_revision)?;
        return Ok(Changed {
            inbox: vec![key],
            ..Changed::default()
        });
    }

    Err(ActionError::Invalid(format!(
        "inbox item {key} was not found"
    )))
}

/// Snoozes a thread or local subject/reason `state_key` until a future UTC deadline (`until_ms`).
/// Does not mark anything read or change remote subscriptions.
/// 9999-12-31T23:59:59.999Z: a later deadline has no ISO 8601 date the UI can show.
pub(crate) const LATEST_SNOOZE_MS: i64 = 253_402_300_799_999;

pub(crate) fn propose_snooze(
    storage: &Storage,
    state_key: String,
    until_ms: i64,
    now: Timestamp,
) -> Result<Changed, ActionError> {
    if state_key.trim().is_empty() {
        return Err(ActionError::Invalid(
            "snooze key must not be empty".to_string(),
        ));
    }
    if until_ms <= now.0 {
        return Err(ActionError::Invalid(
            "snooze deadline must be in the future".to_string(),
        ));
    }
    if until_ms > LATEST_SNOOZE_MS {
        return Err(ActionError::Invalid(
            "snooze deadline must be before the year 10000".to_string(),
        ));
    }
    store::set_snooze(&storage.state, state_key.clone(), until_ms)?;
    let affected = store::row_keys_for_state_keys(storage, &[state_key])?;
    Ok(Changed {
        inbox: affected,
        ..Changed::default()
    })
}

/// Clears a snooze on `state_key` (undo snooze).
pub(crate) fn propose_unsnooze(
    storage: &Storage,
    state_key: String,
) -> Result<Changed, ActionError> {
    if state_key.trim().is_empty() {
        return Err(ActionError::Invalid(
            "snooze key must not be empty".to_string(),
        ));
    }
    store::clear_snooze(&storage.state, state_key.clone())?;
    let affected = store::row_keys_for_state_keys(storage, &[state_key])?;
    Ok(Changed {
        inbox: affected,
        ..Changed::default()
    })
}

/// Mutes a thread or local subject/reason `state_key` until unmuted, hiding future occurrences.
/// Mute wins over snooze. Does not mark anything read or change remote subscriptions.
pub(crate) fn propose_mute(storage: &Storage, state_key: String) -> Result<Changed, ActionError> {
    if state_key.trim().is_empty() {
        return Err(ActionError::Invalid(
            "mute key must not be empty".to_string(),
        ));
    }
    store::set_muted(&storage.state, state_key.clone(), true)?;
    let affected = store::row_keys_for_state_keys(storage, &[state_key])?;
    Ok(Changed {
        inbox: affected,
        ..Changed::default()
    })
}

/// Unmutes a previously muted `state_key`.
pub(crate) fn propose_unmute(storage: &Storage, state_key: String) -> Result<Changed, ActionError> {
    if state_key.trim().is_empty() {
        return Err(ActionError::Invalid(
            "mute key must not be empty".to_string(),
        ));
    }
    store::set_muted(&storage.state, state_key.clone(), false)?;
    let affected = store::row_keys_for_state_keys(storage, &[state_key])?;
    Ok(Changed {
        inbox: affected,
        ..Changed::default()
    })
}
