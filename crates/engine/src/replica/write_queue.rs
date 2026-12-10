//! The write queue in `state.db` (ADR-0008 decision 3).
//!
//! ```text
//! pending → sending → confirmed → removed
//!              ├─ 4xx ──────→ rejected → removed (rollback event)
//!              ├─ network error → pending (backoff)
//!              └─ timeout → unknown → one cheap read → confirmed (found) | pending (not found)
//! ```
//!
//! Confirming touches both files, and no transaction is atomic across them in WAL mode. So it
//! takes three ordered steps, each safe to repeat after a crash:
//!
//! 1. [`mark_confirmed`]: in `state.db`, the entry becomes `confirmed` with GitHub's response.
//! 2. [`apply_response`]: in `cache.db`, upsert of the response, only if it is newer.
//! 3. [`remove`]: in `state.db`, the entry is deleted.
//!
//! [`recover`] runs on open: it finishes every `confirmed` entry, and turns every `sending` entry
//! into `unknown`, because GitHub may or may not have received it. Nothing is sent twice.

use rusqlite::{OptionalExtension, params};

use crate::db::{DbError, Storage, Writer};

/// The id of a write queue entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MutationId(pub(crate) i64);

/// What GitHub returned for a confirmed mutation: the object as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Response {
    pub(crate) node_id: String,
    pub(crate) updated_at: String,
    pub(crate) body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryState {
    Pending,
    Sending,
    Confirmed,
    Rejected,
    Unknown,
}

impl EntryState {
    fn parse(text: &str) -> Option<EntryState> {
        match text {
            "pending" => Some(EntryState::Pending),
            "sending" => Some(EntryState::Sending),
            "confirmed" => Some(EntryState::Confirmed),
            "rejected" => Some(EntryState::Rejected),
            "unknown" => Some(EntryState::Unknown),
            _ => None,
        }
    }
}

/// Adds a mutation as `pending`. `payload` is opaque here; the Sender defines it (milestone 3).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called by Engine::execute from milestone 3 on")
)]
pub(crate) fn enqueue(state: &Writer, payload: String) -> Result<MutationId, DbError> {
    state.call(move |c| {
        c.execute(
            "INSERT INTO write_queue (state, payload) VALUES ('pending', ?1)",
            [payload],
        )?;
        Ok(MutationId(c.last_insert_rowid()))
    })
}

/// Takes the oldest `pending` entry and marks it `sending`, in one transaction.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called by the Sender from milestone 3 on")
)]
pub(crate) fn take_next(state: &Writer) -> Result<Option<(MutationId, String)>, DbError> {
    state.call(|c| {
        let tx = c.transaction()?;
        let next = tx
            .query_row(
                "SELECT id, payload FROM write_queue WHERE state = 'pending' ORDER BY id LIMIT 1",
                [],
                |r| Ok((MutationId(r.get(0)?), r.get::<_, String>(1)?)),
            )
            .optional()?;
        if let Some((id, _)) = &next {
            tx.execute(
                "UPDATE write_queue SET state = 'sending' WHERE id = ?1",
                [id.0],
            )?;
        }
        tx.commit()?;
        Ok(next)
    })
}

/// Step 1: the entry becomes `confirmed` and keeps the response, so steps 2 and 3 can be
/// finished after a crash without asking GitHub again.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called by the Sender from milestone 3 on")
)]
pub(crate) fn mark_confirmed(
    state: &Writer,
    id: MutationId,
    response: Response,
) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "UPDATE write_queue
             SET state = 'confirmed', response_node_id = ?2, response_updated_at = ?3,
                 response_body = ?4
             WHERE id = ?1",
            params![id.0, response.node_id, response.updated_at, response.body],
        )?;
        Ok(())
    })
}

/// Step 2: upsert of the response into `cache.db`, only if it is newer than what is stored
/// (ADR-0005 point 6). Returns whether the row changed. Repeating it changes nothing.
pub(crate) fn apply_response(cache: &Writer, response: Response) -> Result<bool, DbError> {
    cache.call(move |c| {
        let changed = c
            .query_row(
                "INSERT INTO issue (node_id, updated_at, body) VALUES (?1, ?2, ?3)
                 ON CONFLICT (node_id) DO UPDATE
                 SET updated_at = excluded.updated_at, body = excluded.body
                 WHERE excluded.updated_at > issue.updated_at
                 RETURNING node_id",
                params![response.node_id, response.updated_at, response.body],
                |_| Ok(()),
            )
            .optional()?;
        Ok(changed.is_some())
    })
}

/// Step 3: the entry leaves the queue.
pub(crate) fn remove(state: &Writer, id: MutationId) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute("DELETE FROM write_queue WHERE id = ?1", [id.0])?;
        Ok(())
    })
}

/// The three steps in order, for the Sender once GitHub confirms.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called by the Sender from milestone 3 on")
)]
pub(crate) fn confirm(
    storage: &Storage,
    id: MutationId,
    response: Response,
) -> Result<(), DbError> {
    mark_confirmed(&storage.state, id, response.clone())?;
    apply_response(&storage.cache, response)?;
    remove(&storage.state, id)
}

/// What [`recover`] did on open.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Recovered {
    /// `confirmed` entries finished (steps 2 and 3).
    pub(crate) finished: usize,
    /// `sending` entries now `unknown`: one cheap read will tell whether GitHub has them.
    pub(crate) unknown: usize,
}

/// Runs on open, before anything is sent.
pub(crate) fn recover(storage: &Storage) -> Result<Recovered, DbError> {
    let unknown = storage.state.call(|c| {
        c.execute(
            "UPDATE write_queue SET state = 'unknown' WHERE state = 'sending'",
            [],
        )
    })?;
    let confirmed = storage.state.call(|c| {
        let mut stmt = c.prepare(
            "SELECT id, response_node_id, response_updated_at, response_body
             FROM write_queue WHERE state = 'confirmed' ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                MutationId(r.get(0)?),
                Response {
                    node_id: r.get(1)?,
                    updated_at: r.get(2)?,
                    body: r.get(3)?,
                },
            ))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    let finished = confirmed.len();
    for (id, response) in confirmed {
        apply_response(&storage.cache, response)?;
        remove(&storage.state, id)?;
    }
    Ok(Recovered { finished, unknown })
}

/// The state of an entry, or `None` once it has left the queue.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read by the Sender and the overlay from milestone 3 on"
    )
)]
pub(crate) fn state_of(state: &Writer, id: MutationId) -> Result<Option<EntryState>, DbError> {
    state.call(move |c| {
        let text = c
            .query_row("SELECT state FROM write_queue WHERE id = ?1", [id.0], |r| {
                r.get::<_, String>(0)
            })
            .optional()?;
        Ok(text.as_deref().and_then(EntryState::parse))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(updated_at: &str, title: &str) -> Response {
        Response {
            node_id: "I_kwDOA1".to_string(),
            updated_at: updated_at.to_string(),
            body: format!(r#"{{"title":"{title}"}}"#),
        }
    }

    fn cached(storage: &Storage) -> Option<(String, String)> {
        storage
            .cache
            .call(|c| {
                c.query_row(
                    "SELECT updated_at, body FROM issue WHERE node_id = 'I_kwDOA1'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
            })
            .unwrap()
    }

    fn queue_len(storage: &Storage) -> i64 {
        storage
            .state
            .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
            .unwrap()
    }

    /// The process dies: every connection and writer thread goes away, then the app opens again.
    fn crash_and_reopen(storage: Storage, dir: &std::path::Path) -> (Storage, Recovered) {
        drop(storage);
        let storage = Storage::open(dir).unwrap();
        let recovered = recover(&storage).unwrap();
        (storage, recovered)
    }

    #[test]
    fn a_full_confirmation_updates_the_cache_and_empties_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set title".into()).unwrap();
        assert_eq!(
            take_next(&storage.state).unwrap(),
            Some((id, "set title".into()))
        );

        confirm(&storage, id, response("2026-12-09T10:00:00Z", "New")).unwrap();

        assert_eq!(cached(&storage).unwrap().1, r#"{"title":"New"}"#);
        assert_eq!(queue_len(&storage), 0);
    }

    #[test]
    fn a_crash_after_step_1_is_finished_on_open_without_resending() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set title".into()).unwrap();
        take_next(&storage.state).unwrap();
        mark_confirmed(&storage.state, id, response("2026-12-09T10:00:00Z", "New")).unwrap();

        let (storage, recovered) = crash_and_reopen(storage, dir.path());

        assert_eq!(
            recovered,
            Recovered {
                finished: 1,
                unknown: 0
            }
        );
        assert_eq!(
            cached(&storage).unwrap().1,
            r#"{"title":"New"}"#,
            "not lost"
        );
        assert_eq!(queue_len(&storage), 0);
        assert_eq!(take_next(&storage.state).unwrap(), None, "not sent again");
    }

    #[test]
    fn a_crash_after_step_2_repeats_it_harmlessly() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set title".into()).unwrap();
        take_next(&storage.state).unwrap();
        let confirmed = response("2026-12-09T10:00:00Z", "New");
        mark_confirmed(&storage.state, id, confirmed.clone()).unwrap();
        assert!(apply_response(&storage.cache, confirmed).unwrap());

        let (storage, recovered) = crash_and_reopen(storage, dir.path());

        assert_eq!(recovered.finished, 1);
        assert_eq!(
            cached(&storage),
            Some(("2026-12-09T10:00:00Z".into(), r#"{"title":"New"}"#.into()))
        );
        assert_eq!(queue_len(&storage), 0);
        assert_eq!(take_next(&storage.state).unwrap(), None);
    }

    #[test]
    fn a_crash_while_sending_becomes_unknown_and_is_not_resent() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "create issue".into()).unwrap();
        take_next(&storage.state).unwrap();

        let (storage, recovered) = crash_and_reopen(storage, dir.path());

        assert_eq!(
            recovered,
            Recovered {
                finished: 0,
                unknown: 1
            }
        );
        assert_eq!(
            state_of(&storage.state, id).unwrap(),
            Some(EntryState::Unknown)
        );
        assert_eq!(
            take_next(&storage.state).unwrap(),
            None,
            "not sent again blindly"
        );
    }

    #[test]
    fn a_pending_entry_survives_a_crash_and_is_sent_once() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let id = enqueue(&storage.state, "set title".into()).unwrap();

        let (storage, _) = crash_and_reopen(storage, dir.path());

        assert_eq!(
            take_next(&storage.state).unwrap(),
            Some((id, "set title".into()))
        );
        assert_eq!(take_next(&storage.state).unwrap(), None);
    }

    #[test]
    fn a_confirmation_older_than_the_cache_does_not_overwrite_it() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        // A read brought a newer version before the confirmation was applied.
        apply_response(&storage.cache, response("2026-12-09T11:00:00Z", "Newer")).unwrap();
        let id = enqueue(&storage.state, "set title".into()).unwrap();
        take_next(&storage.state).unwrap();

        confirm(&storage, id, response("2026-12-09T10:00:00Z", "Older")).unwrap();

        assert_eq!(cached(&storage).unwrap().1, r#"{"title":"Newer"}"#);
        assert_eq!(queue_len(&storage), 0);
    }

    #[test]
    fn the_schema_refuses_a_confirmed_entry_without_its_response() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let result = storage.state.call(|c| {
            c.execute(
                "INSERT INTO write_queue (state, payload) VALUES ('confirmed', 'x')",
                [],
            )
        });
        assert!(result.is_err());
    }
}
