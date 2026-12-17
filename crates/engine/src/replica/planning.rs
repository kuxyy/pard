//! What each chosen repository offers to plan with (`planning::RepoPlanning`), kept in
//! `cache.db` as GitHub last said, and the lookups the writes and the Reader need.

use rusqlite::{Connection, OptionalExtension, params};

use super::Changed;
use crate::db::{DbError, Writer};
use crate::model::RepoRef;
use crate::planning::RepoPlanning;

fn to_text(definition: &RepoPlanning) -> rusqlite::Result<String> {
    serde_json::to_string(definition)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

fn from_text(text: &str) -> rusqlite::Result<RepoPlanning> {
    serde_json::from_str(text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

/// Stores what GitHub answered for `read`, and drops the definitions of every repository not in
/// `chosen`. Only the repositories whose definitions differ from the stored ones come back as
/// changed, the dropped ones included, so an unchanged read makes no event.
pub(crate) fn apply(
    cache: &Writer,
    chosen: Vec<String>,
    read: Vec<RepoPlanning>,
) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        for definition in read {
            let repo = definition.repo.full_name();
            let text = to_text(&definition)?;
            let stored: Option<String> = tx
                .query_row(
                    "SELECT definition FROM repo_planning WHERE repo = ?1",
                    [&repo],
                    |r| r.get(0),
                )
                .optional()?;
            if stored.as_deref() != Some(text.as_str()) {
                tx.execute(
                    "INSERT INTO repo_planning (repo, definition) VALUES (?1, ?2)
                     ON CONFLICT (repo) DO UPDATE SET definition = excluded.definition",
                    params![repo, text],
                )?;
                changed.push(repo);
            }
        }
        changed.extend(forget_except(&tx, &chosen)?);
        tx.commit()?;
        Ok(Changed {
            planning: changed,
            ..Changed::default()
        })
    })
}

/// Drops the definitions of the repositories not in `chosen`; says which were dropped.
fn forget_except(conn: &Connection, chosen: &[String]) -> rusqlite::Result<Vec<String>> {
    let chosen = serde_json::to_string(chosen)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let mut stmt = conn.prepare(
        "DELETE FROM repo_planning
         WHERE repo NOT IN (SELECT value FROM json_each(?1)) RETURNING repo",
    )?;
    stmt.query_map([chosen], |r| r.get(0))?.collect()
}

/// The sources changed: definitions of a repository no longer chosen go.
pub(crate) fn forget_unchosen(cache: &Writer, chosen: Vec<String>) -> Result<Changed, DbError> {
    cache.call(move |c| {
        let dropped = forget_except(c, &chosen)?;
        Ok(Changed {
            planning: dropped,
            ..Changed::default()
        })
    })
}

/// The definitions of `repos` (as `owner/name`), in repository order; with `only`, just those.
pub(crate) fn read_all(
    conn: &Connection,
    repos: &[String],
    only: Option<&[String]>,
) -> rusqlite::Result<Vec<RepoPlanning>> {
    let repos = serde_json::to_string(repos)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let mut stmt = conn.prepare_cached(
        "SELECT definition FROM repo_planning
         WHERE repo IN (SELECT value FROM json_each(?1)) ORDER BY repo",
    )?;
    let mut rows = stmt.query([repos])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let definition = from_text(&row.get::<_, String>(0)?)?;
        if only.is_none_or(|o| o.contains(&definition.repo.full_name())) {
            out.push(definition);
        }
    }
    Ok(out)
}

/// One repository's definitions, if GitHub has said.
pub(crate) fn read_one(
    conn: &Connection,
    repo: &RepoRef,
) -> rusqlite::Result<Option<RepoPlanning>> {
    conn.query_row(
        "SELECT definition FROM repo_planning WHERE repo = ?1",
        [repo.full_name()],
        |r| from_text(&r.get::<_, String>(0)?),
    )
    .optional()
}

/// The milestone of `repo` titled `title`, ignoring case: its `node_id`, number and own title. An
/// open one first.
pub(crate) fn milestone_titled(
    conn: &Connection,
    repo: &RepoRef,
    title: &str,
) -> rusqlite::Result<Option<(String, u64, String)>> {
    conn.query_row(
        "SELECT node_id, number, title FROM milestone WHERE repo = ?1 AND title = ?2 COLLATE NOCASE
         ORDER BY state = 'open' DESC, title = ?2 DESC LIMIT 1",
        params![repo.full_name(), title],
        |r| {
            Ok((
                r.get(0)?,
                u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                r.get(2)?,
            ))
        },
    )
    .optional()
}

/// Whether any of the issues `ids` shows a status, priority or effort its repository's
/// definitions do not hold, or its repository has no definitions yet.
pub(crate) fn any_unknown(cache: &Writer, ids: Vec<String>) -> Result<bool, DbError> {
    cache.call(move |c| {
        for id in ids {
            let Some(issue) = super::read_issue(c, &id)? else {
                continue;
            };
            let known = match read_one(c, &issue.repo)? {
                Some(definition) => definition.knows(&issue.planning),
                None => false,
            };
            if !known {
                return Ok(true);
            }
        }
        Ok(false)
    })
}
