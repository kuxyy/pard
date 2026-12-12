//! Replica storage and overlay for Milestone 10 (Releases, Tags, Milestones, Comparisons).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension, params};

use super::write_queue::{Entry, EntryState};
use super::{Changed, Newer};
use crate::db::{DbError, Writer};
use crate::model::RepoRef;
use crate::releases::{
    ComparisonKey, Release, ReleaseComparison, ReleaseConflict, ReleaseTransition, ReleaseWrite,
    RemoteRelease, RepoMilestone, Tag, tag_key,
};
use crate::send::Mutation;
use crate::send::releases as send_releases;

fn parse_repo(full: &str) -> rusqlite::Result<RepoRef> {
    let (owner, name) = full.split_once('/').ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("invalid repo {full}").into(),
        )
    })?;
    Ok(RepoRef::new(owner, name))
}

/// Upserts releases for `repo`. When `prune_missing` is `true` (only after a complete full read),
/// removes releases absent from `releases`. Emits `Changed::releases` and typed
/// `ReleaseTransition`s for M8 (Inbox).
pub(crate) fn upsert_releases(
    cache: &Writer,
    repo: &RepoRef,
    releases: Vec<RemoteRelease>,
    newer: Newer,
    prune_missing: bool,
) -> Result<Changed, DbError> {
    if releases.is_empty() && !prune_missing {
        return Ok(Changed::default());
    }
    let repo_name = repo.full_name();
    let repo_clone = repo.clone();
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut existing: HashMap<String, (bool, String, String)> = HashMap::new();
        {
            let mut stmt =
                tx.prepare("SELECT node_id, draft, tag_name, name FROM release WHERE repo = ?1")?;
            let rows = stmt.query_map([&repo_name], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)? != 0,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (id, draft, tag, name) = row?;
                existing.insert(id, (draft, tag, name));
            }
        }

        let mut changed = Vec::new();
        let mut transitions = Vec::new();
        let mut seen = BTreeSet::new();

        {
            let mut upsert = tx.prepare_cached(&format!(
                "INSERT INTO release
                     (node_id, database_id, repo, tag_name, target_commitish, name, body,
                      draft, prerelease, author_login, author_avatar_url, created_at,
                      published_at, updated_at, html_url)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT (node_id) DO UPDATE SET
                     database_id = excluded.database_id,
                     repo = excluded.repo,
                     tag_name = excluded.tag_name,
                     target_commitish = excluded.target_commitish,
                     name = excluded.name,
                     body = excluded.body,
                     draft = excluded.draft,
                     prerelease = excluded.prerelease,
                     author_login = excluded.author_login,
                     author_avatar_url = excluded.author_avatar_url,
                     created_at = excluded.created_at,
                     published_at = excluded.published_at,
                     updated_at = excluded.updated_at,
                     html_url = excluded.html_url
                 WHERE excluded.updated_at {} release.updated_at
                    OR excluded.draft != release.draft
                    OR excluded.tag_name != release.tag_name
                    OR excluded.name != release.name
                    OR excluded.body != release.body
                 RETURNING node_id",
                newer.operator()
            ))?;
            for rel in releases {
                seen.insert(rel.node_id.clone());
                let prev = existing.get(&rel.node_id);
                let row: Option<String> = upsert
                    .query_row(
                        params![
                            rel.node_id,
                            i64::try_from(rel.database_id).unwrap_or(i64::MAX),
                            rel.repo.full_name(),
                            rel.tag_name,
                            rel.target_commitish,
                            rel.name,
                            rel.body,
                            i64::from(rel.draft),
                            i64::from(rel.prerelease),
                            rel.author_login,
                            rel.author_avatar_url,
                            rel.created_at,
                            rel.published_at,
                            rel.updated_at,
                            rel.html_url,
                        ],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(id) = row {
                    match prev {
                        None if rel.draft => {
                            transitions.push(ReleaseTransition::DraftCreated {
                                release_id: id.clone(),
                                repo: rel.repo.clone(),
                                tag_name: rel.tag_name.clone(),
                                name: rel.name.clone(),
                                at: rel.updated_at.clone(),
                            });
                        }
                        Some((true, _, _)) if !rel.draft => {
                            transitions.push(ReleaseTransition::Published {
                                release_id: id.clone(),
                                repo: rel.repo.clone(),
                                tag_name: rel.tag_name.clone(),
                                name: rel.name.clone(),
                                published_at: rel
                                    .published_at
                                    .clone()
                                    .unwrap_or_else(|| rel.updated_at.clone()),
                            });
                        }
                        Some((true, _, _)) if rel.draft => {
                            transitions.push(ReleaseTransition::DraftUpdated {
                                release_id: id.clone(),
                                repo: rel.repo.clone(),
                                tag_name: rel.tag_name.clone(),
                                name: rel.name.clone(),
                                at: rel.updated_at.clone(),
                            });
                        }
                        None if !rel.draft => {
                            transitions.push(ReleaseTransition::Published {
                                release_id: id.clone(),
                                repo: rel.repo.clone(),
                                tag_name: rel.tag_name.clone(),
                                name: rel.name.clone(),
                                published_at: rel
                                    .published_at
                                    .clone()
                                    .unwrap_or_else(|| rel.updated_at.clone()),
                            });
                        }
                        _ => {}
                    }
                    changed.push(id);
                }
            }
        }

        if prune_missing {
            for (id, (was_draft, _, _)) in existing {
                if !seen.contains(&id) {
                    tx.execute("DELETE FROM release WHERE node_id = ?1", [&id])?;
                    changed.push(id.clone());
                    if was_draft {
                        transitions.push(ReleaseTransition::DraftDeleted {
                            release_id: id,
                            repo: repo_clone.clone(),
                            at: String::new(),
                        });
                    }
                }
            }
        }

        tx.commit()?;
        Ok(Changed {
            releases: changed,
            release_transitions: transitions,
            ..Changed::default()
        })
    })
}

/// Upserts tags for `repo`. Whenever a tag's resolved `commit_oid` moves (or a tag is removed on a
/// complete scan), invalidates cached `release_comparison` rows referencing that OID.
pub(crate) fn apply_tags(
    cache: &Writer,
    repo: &RepoRef,
    tags: Vec<Tag>,
    prune_missing: bool,
) -> Result<Changed, DbError> {
    let repo_name = repo.full_name();
    let repo_clone = repo.clone();
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut existing: HashMap<String, String> = HashMap::new();
        {
            let mut stmt = tx.prepare("SELECT name, commit_oid FROM tag WHERE repo = ?1")?;
            let rows = stmt.query_map([&repo_name], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (name, oid) = row?;
                existing.insert(name, oid);
            }
        }

        let mut changed = Vec::new();
        let mut moved_oids = BTreeSet::new();
        let mut seen = BTreeSet::new();

        {
            let mut upsert = tx.prepare_cached(
                "INSERT INTO tag (repo, name, commit_oid) VALUES (?1, ?2, ?3)
                 ON CONFLICT (repo, name) DO UPDATE SET commit_oid = excluded.commit_oid
                 WHERE excluded.commit_oid != tag.commit_oid",
            )?;
            for tag in tags {
                seen.insert(tag.name.clone());
                let old_oid = existing.get(&tag.name);
                let updated = upsert.execute(params![&repo_name, &tag.name, &tag.commit_oid])? > 0;
                if updated {
                    if let Some(old) = old_oid {
                        moved_oids.insert(old.clone());
                    }
                    changed.push(tag_key(&repo_clone, &tag.name));
                }
            }
        }

        if prune_missing {
            for (name, old_oid) in existing {
                if !seen.contains(&name) {
                    tx.execute(
                        "DELETE FROM tag WHERE repo = ?1 AND name = ?2",
                        params![&repo_name, &name],
                    )?;
                    moved_oids.insert(old_oid);
                    changed.push(tag_key(&repo_clone, &name));
                }
            }
        }

        // Invalidate cached comparisons referencing any moved/deleted tag OID.
        for oid in moved_oids {
            tx.execute(
                "DELETE FROM release_comparison
                 WHERE repo = ?1 AND (base_oid = ?2 OR target_oid = ?2)",
                params![&repo_name, &oid],
            )?;
        }

        tx.commit()?;
        Ok(Changed {
            tags: changed,
            ..Changed::default()
        })
    })
}

/// Upserts repository milestones for `repo`.
pub(crate) fn apply_milestones(
    cache: &Writer,
    repo: &RepoRef,
    milestones: Vec<RepoMilestone>,
    prune_missing: bool,
) -> Result<Changed, DbError> {
    let repo_name = repo.full_name();
    cache.call(move |c| {
        let tx = c.transaction()?;
        let mut existing: BTreeSet<String> = BTreeSet::new();
        {
            let mut stmt = tx.prepare("SELECT node_id FROM milestone WHERE repo = ?1")?;
            let rows = stmt.query_map([&repo_name], |r| r.get::<_, String>(0))?;
            for row in rows {
                existing.insert(row?);
            }
        }

        let mut changed = Vec::new();
        let mut seen = BTreeSet::new();
        {
            let mut upsert = tx.prepare_cached(
                "INSERT INTO milestone
                     (node_id, repo, number, title, description, state, due_on,
                      open_issues, closed_issues, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT (node_id) DO UPDATE SET
                     repo = excluded.repo,
                     number = excluded.number,
                     title = excluded.title,
                     description = excluded.description,
                     state = excluded.state,
                     due_on = excluded.due_on,
                     open_issues = excluded.open_issues,
                     closed_issues = excluded.closed_issues,
                     updated_at = excluded.updated_at
                 WHERE excluded.updated_at > milestone.updated_at
                    OR excluded.state != milestone.state
                    OR excluded.title != milestone.title
                 RETURNING node_id",
            )?;
            for ms in milestones {
                seen.insert(ms.node_id.clone());
                let row: Option<String> = upsert
                    .query_row(
                        params![
                            ms.node_id,
                            ms.repo.full_name(),
                            i64::try_from(ms.number).unwrap_or(i64::MAX),
                            ms.title,
                            ms.description,
                            ms.state,
                            ms.due_on,
                            i64::from(ms.open_issues),
                            i64::from(ms.closed_issues),
                            ms.updated_at,
                        ],
                        |r| r.get(0),
                    )
                    .optional()?;
                changed.extend(row);
            }
        }

        if prune_missing {
            for id in existing {
                if !seen.contains(&id) {
                    tx.execute("DELETE FROM milestone WHERE node_id = ?1", [&id])?;
                    changed.push(id);
                }
            }
        }

        tx.commit()?;
        Ok(Changed {
            milestones: changed,
            ..Changed::default()
        })
    })
}

/// Reads cached releases for `repos`, optionally filtered to `only` node_ids.
pub(crate) fn read_releases(
    c: &Connection,
    repos: &[String],
    only: Option<&[String]>,
) -> rusqlite::Result<Vec<RemoteRelease>> {
    if repos.is_empty() {
        return Ok(Vec::new());
    }
    let repo_set: BTreeSet<&str> = repos.iter().map(String::as_str).collect();
    let only_set: Option<BTreeSet<&str>> = only.map(|ids| ids.iter().map(String::as_str).collect());
    let mut stmt = c.prepare(
        "SELECT node_id, database_id, repo, tag_name, target_commitish, name, body,
                draft, prerelease, author_login, author_avatar_url, created_at,
                published_at, updated_at, html_url
         FROM release
         ORDER BY repo ASC, draft DESC, COALESCE(published_at, created_at) DESC, database_id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let repo_str: String = r.get(2)?;
        Ok(RemoteRelease {
            node_id: r.get(0)?,
            database_id: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
            repo: parse_repo(&repo_str)?,
            tag_name: r.get(3)?,
            target_commitish: r.get(4)?,
            name: r.get(5)?,
            body: r.get(6)?,
            draft: r.get::<_, i64>(7)? != 0,
            prerelease: r.get::<_, i64>(8)? != 0,
            author_login: r.get(9)?,
            author_avatar_url: r.get(10)?,
            created_at: r.get(11)?,
            published_at: r.get(12)?,
            updated_at: r.get(13)?,
            html_url: r.get(14)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        let rel = row?;
        if !repo_set.contains(rel.repo.full_name().as_str()) {
            continue;
        }
        if let Some(only_ids) = &only_set
            && !only_ids.contains(rel.node_id.as_str())
        {
            continue;
        }
        out.push(rel);
    }
    Ok(out)
}

/// Reads one cached release by `node_id`.
pub(crate) fn read_release_by_id(
    c: &Connection,
    node_id: &str,
) -> rusqlite::Result<Option<RemoteRelease>> {
    c.query_row(
        "SELECT node_id, database_id, repo, tag_name, target_commitish, name, body,
                draft, prerelease, author_login, author_avatar_url, created_at,
                published_at, updated_at, html_url
         FROM release WHERE node_id = ?1",
        [node_id],
        |r| {
            let repo_str: String = r.get(2)?;
            Ok(RemoteRelease {
                node_id: r.get(0)?,
                database_id: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                repo: parse_repo(&repo_str)?,
                tag_name: r.get(3)?,
                target_commitish: r.get(4)?,
                name: r.get(5)?,
                body: r.get(6)?,
                draft: r.get::<_, i64>(7)? != 0,
                prerelease: r.get::<_, i64>(8)? != 0,
                author_login: r.get(9)?,
                author_avatar_url: r.get(10)?,
                created_at: r.get(11)?,
                published_at: r.get(12)?,
                updated_at: r.get(13)?,
                html_url: r.get(14)?,
            })
        },
    )
    .optional()
}

/// Reads cached tags for `repos`, optionally filtered to `only` tag keys.
pub(crate) fn read_tags(
    c: &Connection,
    repos: &[String],
    only: Option<&[String]>,
) -> rusqlite::Result<Vec<Tag>> {
    if repos.is_empty() {
        return Ok(Vec::new());
    }
    let repo_set: BTreeSet<&str> = repos.iter().map(String::as_str).collect();
    let only_set: Option<BTreeSet<&str>> = only.map(|ids| ids.iter().map(String::as_str).collect());
    let mut stmt =
        c.prepare("SELECT repo, name, commit_oid FROM tag ORDER BY repo ASC, name DESC")?;
    let rows = stmt.query_map([], |r| {
        let repo_str: String = r.get(0)?;
        Ok(Tag {
            repo: parse_repo(&repo_str)?,
            name: r.get(1)?,
            commit_oid: r.get(2)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        let tag = row?;
        if !repo_set.contains(tag.repo.full_name().as_str()) {
            continue;
        }
        if let Some(only_ids) = &only_set
            && !only_ids.contains(tag.key().as_str())
        {
            continue;
        }
        out.push(tag);
    }
    Ok(out)
}

/// Looks up the cached commit OID of `tag_name` in `repo`.
pub(crate) fn read_tag_oid(
    c: &Connection,
    repo: &RepoRef,
    tag_name: &str,
) -> rusqlite::Result<Option<String>> {
    c.query_row(
        "SELECT commit_oid FROM tag WHERE repo = ?1 AND name = ?2",
        params![repo.full_name(), tag_name],
        |r| r.get(0),
    )
    .optional()
}

/// Reads cached milestones for `repos`, optionally filtered to `only` node_ids.
pub(crate) fn read_milestones(
    c: &Connection,
    repos: &[String],
    only: Option<&[String]>,
) -> rusqlite::Result<Vec<RepoMilestone>> {
    if repos.is_empty() {
        return Ok(Vec::new());
    }
    let repo_set: BTreeSet<&str> = repos.iter().map(String::as_str).collect();
    let only_set: Option<BTreeSet<&str>> = only.map(|ids| ids.iter().map(String::as_str).collect());
    let mut stmt = c.prepare(
        "SELECT node_id, repo, number, title, description, state, due_on,
                open_issues, closed_issues, updated_at
         FROM milestone
         ORDER BY repo ASC, state DESC, number DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let repo_str: String = r.get(1)?;
        Ok(RepoMilestone {
            node_id: r.get(0)?,
            repo: parse_repo(&repo_str)?,
            number: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
            title: r.get(3)?,
            description: r.get(4)?,
            state: r.get(5)?,
            due_on: r.get(6)?,
            open_issues: u32::try_from(r.get::<_, i64>(7)?).unwrap_or(0),
            closed_issues: u32::try_from(r.get::<_, i64>(8)?).unwrap_or(0),
            updated_at: r.get(9)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        let ms = row?;
        if !repo_set.contains(ms.repo.full_name().as_str()) {
            continue;
        }
        if let Some(only_ids) = &only_set
            && !only_ids.contains(ms.node_id.as_str())
        {
            continue;
        }
        out.push(ms);
    }
    Ok(out)
}

/// Saves a comparison preview in `cache.db`.
pub(crate) fn save_comparison(
    cache: &Writer,
    comparison: &ReleaseComparison,
) -> Result<(), DbError> {
    let key = comparison.key.cache_key();
    let repo = comparison.key.repo.full_name();
    let base_oid = comparison.key.base_oid.clone();
    let target_oid = comparison.key.target_oid.clone();
    let milestone_id = comparison.key.milestone_id.clone();
    let updated_at = comparison.updated_at.clone();
    let payload = serde_json::to_string(comparison)
        .map_err(|e| DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))?;
    cache.call(move |c| {
        c.execute(
            "INSERT INTO release_comparison
                 (cache_key, repo, base_oid, target_oid, milestone_id, payload, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (cache_key) DO UPDATE SET
                 payload = excluded.payload,
                 updated_at = excluded.updated_at",
            params![
                key,
                repo,
                base_oid,
                target_oid,
                milestone_id,
                payload,
                updated_at
            ],
        )?;
        Ok(())
    })
}

/// Loads a cached comparison preview by its `ComparisonKey`.
pub(crate) fn load_comparison(
    c: &Connection,
    key: &ComparisonKey,
) -> rusqlite::Result<Option<ReleaseComparison>> {
    let payload: Option<String> = c
        .query_row(
            "SELECT payload FROM release_comparison WHERE cache_key = ?1",
            [key.cache_key()],
            |r| r.get(0),
        )
        .optional()?;
    match payload {
        Some(json) => {
            let parsed = serde_json::from_str(&json).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            Ok(Some(parsed))
        }
        None => Ok(None),
    }
}

/// Applies the write-queue overlay to cached releases:
/// - Synthesizes pending local drafts (`CreateReleaseDraft`) under their temporary `node_id`.
/// - Applies pending `EditReleaseDraft` field changes to the visible draft.
/// - Marks `PublishRelease` as `ReleaseWrite::Publishing` while keeping `draft == true` until
///   GitHub confirms `draft == false`!
/// - Surfaces `Retrying`, `Unconfirmed`, `Rejected` and `Conflict` (with both versions).
pub(crate) fn apply_release_overlay(
    remote: Vec<RemoteRelease>,
    repos: &[String],
    only: Option<&[String]>,
    parsed: &[(Entry, Mutation)],
) -> Vec<Release> {
    let repo_set: BTreeSet<&str> = repos.iter().map(String::as_str).collect();
    let only_set: Option<BTreeSet<&str>> = only.map(|ids| ids.iter().map(String::as_str).collect());
    let mut by_id: BTreeMap<String, Release> = remote
        .into_iter()
        .map(|r| (r.node_id.clone(), Release::from(r)))
        .collect();

    // First pass: synthesize locally queued draft creations.
    for (entry, mutation) in parsed {
        if let Mutation::CreateReleaseDraft(create) = mutation {
            if !repo_set.contains(create.repo.full_name().as_str()) {
                continue;
            }
            if let Some(only_ids) = &only_set
                && !only_ids.contains(create.temporary_id.as_str())
            {
                continue;
            }
            let write = write_state_for(entry, false);
            by_id
                .entry(create.temporary_id.clone())
                .or_insert_with(|| Release {
                    node_id: create.temporary_id.clone(),
                    database_id: 0,
                    repo: create.repo.clone(),
                    tag_name: create.tag_name.clone(),
                    target_commitish: create.target_commitish.clone(),
                    name: create.name.clone(),
                    body: create.body.clone(),
                    draft: true,
                    prerelease: create.prerelease,
                    author_login: create.author_login.clone(),
                    author_avatar_url: String::new(),
                    created_at: create.queued_at.to_iso(),
                    published_at: None,
                    updated_at: create.queued_at.to_iso(),
                    html_url: String::new(),
                    write: Some(write),
                });
        }
    }

    // Second pass: apply edits and publish states in queue order.
    for (entry, mutation) in parsed {
        match mutation {
            Mutation::CreateReleaseDraft(create) => {
                if let Some(rel) = by_id.get_mut(&create.temporary_id) {
                    rel.write = Some(write_state_for(entry, false));
                }
            }
            Mutation::EditReleaseDraft(edit) => {
                let Some(rel) = by_id.get_mut(&edit.release_id) else {
                    continue;
                };
                if entry.state == EntryState::Rejected {
                    rel.write = Some(rejected_or_conflict(entry, edit, rel));
                } else {
                    if let Some(tag_name) = &edit.tag_name {
                        rel.tag_name.clone_from(tag_name);
                    }
                    if let Some(target) = &edit.target_commitish {
                        rel.target_commitish.clone_from(target);
                    }
                    if let Some(name) = &edit.name {
                        rel.name.clone_from(name);
                    }
                    if let Some(body) = &edit.body {
                        rel.body.clone_from(body);
                    }
                    if let Some(prerelease) = edit.prerelease {
                        rel.prerelease = prerelease;
                    }
                    rel.write = Some(write_state_for(entry, false));
                }
            }
            Mutation::PublishRelease(pub_m) => {
                let Some(rel) = by_id.get_mut(&pub_m.release_id) else {
                    continue;
                };
                // IMPORTANT: never show `draft = false` optimistically before confirmation!
                rel.write = Some(write_state_for(entry, true));
            }
            _ => {}
        }
    }

    let mut out: Vec<Release> = by_id.into_values().collect();
    out.sort_by(|a, b| {
        a.repo
            .full_name()
            .cmp(&b.repo.full_name())
            .then_with(|| b.draft.cmp(&a.draft))
            .then_with(|| {
                let a_t = a.published_at.as_deref().unwrap_or(&a.created_at);
                let b_t = b.published_at.as_deref().unwrap_or(&b.created_at);
                b_t.cmp(a_t)
            })
            .then_with(|| b.database_id.cmp(&a.database_id))
            .then_with(|| a.node_id.cmp(&b.node_id))
    });
    out
}

fn write_state_for(entry: &Entry, publishing: bool) -> ReleaseWrite {
    match entry.state {
        EntryState::Pending | EntryState::Sending => {
            if let Some(error) = &entry.error {
                ReleaseWrite::Retrying {
                    error: error.clone(),
                }
            } else if publishing {
                ReleaseWrite::Publishing
            } else {
                ReleaseWrite::Pending
            }
        }
        EntryState::Unknown => ReleaseWrite::Unconfirmed {
            reason: entry.error.clone().unwrap_or_else(|| {
                "Sent; GitHub has not answered, reconciling release state.".to_string()
            }),
        },
        EntryState::Rejected => ReleaseWrite::Rejected {
            reason: entry
                .error
                .clone()
                .unwrap_or_else(|| "GitHub refused the release change.".to_string()),
        },
        EntryState::Confirmed => {
            if publishing {
                ReleaseWrite::Publishing
            } else {
                ReleaseWrite::Pending
            }
        }
    }
}

fn rejected_or_conflict(
    entry: &Entry,
    edit: &send_releases::EditDraft,
    remote: &Release,
) -> ReleaseWrite {
    if let Some(raw) = &entry.error
        && let Ok(conflict) = serde_json::from_str::<ReleaseConflict>(raw)
    {
        return ReleaseWrite::Conflict(Box::new(conflict));
    }
    if let Some(conflict) = send_releases::detect_conflict(edit, remote) {
        return ReleaseWrite::Conflict(Box::new(conflict));
    }
    ReleaseWrite::Rejected {
        reason: entry
            .error
            .clone()
            .unwrap_or_else(|| "GitHub refused the draft edit.".to_string()),
    }
}
