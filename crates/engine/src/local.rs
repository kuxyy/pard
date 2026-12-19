//! What only the app knows, besides the write queue and the sources (architecture.md › Data
//! model, `state.db`): drafts, appearance (active theme, fonts, custom themes), and who the
//! signed-in user is.

pub(crate) mod appearance;
pub(crate) mod draft;
pub(crate) mod sidebar;

use rusqlite::OptionalExtension;

use crate::db::{DbError, Writer};

/// The `preference` key of the signed-in user's login. `state.db` is per account, so it never
/// changes once learned.
const VIEWER_KEY: &str = "viewer_login";

/// The signed-in user's login, once learned from GitHub.
pub(crate) fn viewer_login(state: &Writer) -> Result<Option<String>, DbError> {
    state.call(|c| {
        c.query_row(
            "SELECT value FROM preference WHERE key = ?1",
            [VIEWER_KEY],
            |r| r.get(0),
        )
        .optional()
    })
}

pub(crate) fn save_viewer_login(state: &Writer, login: String) -> Result<(), DbError> {
    state.call(move |c| {
        c.execute(
            "INSERT INTO preference (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [VIEWER_KEY, login.as_str()],
        )
        .map(|_| ())
    })
}
