//! Drafts: text being written in pard and not sent yet, in `state.db`'s `draft` table, so it
//! survives closing the detail and restarting (ADR-0003: what only the app knows).
//!
//! The comment box of an issue keeps its text under [`comment_key`]. Posting clears it in the
//! same transaction that queues the post; a post GitHub refuses puts its text back
//! ([`restore_in`]), so nothing typed is ever lost.

use rusqlite::{Connection, OptionalExtension, params};

use crate::db::{DbError, Writer};

/// The draft of the comment box under the issue `issue_id` (its `node_id`).
pub(crate) fn comment_key(issue_id: &str) -> String {
    format!("comment:{issue_id}")
}

/// The draft under `key`; empty when there is none.
pub(crate) fn load(state: &Writer, key: String) -> Result<String, DbError> {
    state.call(move |c| {
        let body: Option<String> = c
            .query_row("SELECT body FROM draft WHERE key = ?1", [key], |r| r.get(0))
            .optional()?;
        Ok(body.unwrap_or_default())
    })
}

/// Keeps `body` under `key`; a blank one removes the draft.
pub(crate) fn save(state: &Writer, key: String, body: String) -> Result<(), DbError> {
    state.call(move |c| save_in(c, &key, &body))
}

/// [`save`] inside a transaction the caller holds.
pub(crate) fn save_in(c: &Connection, key: &str, body: &str) -> rusqlite::Result<()> {
    if body.trim().is_empty() {
        c.execute("DELETE FROM draft WHERE key = ?1", [key])?;
    } else {
        c.execute(
            "INSERT INTO draft (key, body) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET body = excluded.body",
            params![key, body],
        )?;
    }
    Ok(())
}

/// Puts `refused` back in the draft under `key`, before whatever was typed since, with a blank
/// line between them. The UI does the same with the text on screen ([`merge`]).
pub(crate) fn restore_in(c: &Connection, key: &str, refused: &str) -> rusqlite::Result<()> {
    let now: Option<String> = c
        .query_row("SELECT body FROM draft WHERE key = ?1", [key], |r| r.get(0))
        .optional()?;
    save_in(c, key, &merge(refused, now.as_deref().unwrap_or("")))
}

/// A refused text in front of the text typed since.
pub(crate) fn merge(refused: &str, typed: &str) -> String {
    if typed.trim().is_empty() {
        refused.to_string()
    } else {
        format!("{refused}\n\n{typed}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Storage;

    #[test]
    fn a_draft_survives_a_restart_and_a_blank_one_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let key = comment_key("I_1");
        {
            let storage = Storage::open(dir.path()).unwrap();
            assert_eq!(load(&storage.state, key.clone()).unwrap(), "");
            save(&storage.state, key.clone(), "Half a thought".into()).unwrap();
        }
        let storage = Storage::open(dir.path()).unwrap();
        assert_eq!(load(&storage.state, key.clone()).unwrap(), "Half a thought");
        save(&storage.state, key.clone(), "  \n".into()).unwrap();
        let rows: i64 = storage
            .state
            .call(|c| c.query_row("SELECT count(*) FROM draft", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(rows, 0);
        assert_eq!(load(&storage.state, comment_key("I_2")).unwrap(), "");
    }

    #[test]
    fn a_refused_text_goes_back_in_front_of_what_was_typed_since() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let key = comment_key("I_1");
        storage
            .state
            .call({
                let key = key.clone();
                move |c| restore_in(c, &key, "Refused")
            })
            .unwrap();
        assert_eq!(load(&storage.state, key.clone()).unwrap(), "Refused");
        save(&storage.state, key.clone(), "Typed since".into()).unwrap();
        storage
            .state
            .call({
                let key = key.clone();
                move |c| restore_in(c, &key, "Refused again")
            })
            .unwrap();
        assert_eq!(
            load(&storage.state, key).unwrap(),
            "Refused again\n\nTyped since"
        );
    }
}
