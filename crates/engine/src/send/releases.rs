//! Release draft & publication lifecycle in the Sender (Milestone 10).
//!
//! - Create remote draft (`POST /releases` with `draft=true`), replacing temporary ID with GitHub's
//!   `node_id` / `database_id` and rebinding any queued edits/publish in the same `state.db` tx.
//! - Edit remote draft (`PATCH /releases/{id}`), patching only changed fields, persisting unsent
//!   text in `state.db` across restart/refusal, and surfacing conflicting remote edits with both
//!   versions.
//! - Explicit publish (`PATCH /releases/{id}` with `draft=false`), waiting for earlier edits to
//!   settle, blocking target drift or unresolved conflicts, showing published only from a
//!   confirmed published object, and retiring the draft alert via `ReleaseTransition::Published`.
//! - Reconciles uncertain creates against visible repository releases (including drafts) and
//!   uncertain publications by release ID (`get_release`).

use serde::{Deserialize, Serialize};

use super::{
    ActionError, Flow, Mutation, Outcome, Sending, Sent, after_write, backoff, classify,
    classify_idempotent, retry, spend, to_payload,
};
use crate::clock::Timestamp;
use crate::db::{DbError, Storage, Writer};
use crate::github::{Github, GithubError, NewReleaseDraft, ReleasePatch, ReleasesQuery};
use crate::local::draft;
use crate::model::RepoRef;
use crate::releases::{
    LocalReleaseDraft, NEW_RELEASE_PREFIX, Release, ReleaseConflict, RemoteRelease,
    is_temporary_release_id,
};
use crate::replica::write_queue::{self, EntryState, MutationId, Response};
use crate::replica::{self, Changed};
use crate::sync::budget::Budget;

/// Wait before reconciling an uncertain create/publish after `NoAnswer`.
pub(crate) const RECONCILE_WAIT_MS: i64 = 5_000;

/// Key under which unsent release draft text lives in `state.db`'s `draft` table; with an empty
/// `draft_id`, the prefix every draft of `repo` shares.
pub(crate) fn local_draft_key(repo: &RepoRef, draft_id: &str) -> String {
    format!("release_draft:{}:{draft_id}", repo.full_name())
}

fn parse_local_draft(raw: &str) -> Result<LocalReleaseDraft, DbError> {
    serde_json::from_str(raw).map_err(|e| {
        DbError::Sqlite(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(e),
        ))
    })
}

/// Every local release draft of `repo`, the last one typed in first.
pub(crate) fn load_local_drafts(
    state: &Writer,
    repo: &RepoRef,
) -> Result<Vec<LocalReleaseDraft>, DbError> {
    let mut drafts = draft::load_all(state, local_draft_key(repo, ""))?
        .iter()
        .map(|raw| parse_local_draft(raw))
        .collect::<Result<Vec<_>, _>>()?;
    drafts.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
    Ok(drafts)
}

/// Loads an unsent local release draft from `state.db`.
pub(crate) fn load_local_draft(
    state: &Writer,
    repo: &RepoRef,
    draft_id: &str,
) -> Result<Option<LocalReleaseDraft>, DbError> {
    let raw = draft::load(state, local_draft_key(repo, draft_id))?;
    if raw.trim().is_empty() {
        return Ok(None);
    }
    parse_local_draft(&raw).map(Some)
}

/// Persists an unsent local release draft in `state.db` across restart or refusal, as of `now`.
pub(crate) fn save_local_draft(
    state: &Writer,
    local: LocalReleaseDraft,
    now: Timestamp,
) -> Result<(), DbError> {
    put_local_draft(
        state,
        &LocalReleaseDraft {
            saved_at: now.to_iso(),
            ..local
        },
    )
}

fn put_local_draft(state: &Writer, local: &LocalReleaseDraft) -> Result<(), DbError> {
    let json = serde_json::to_string(local)
        .map_err(|e| DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))?;
    draft::save(state, local_draft_key(&local.repo, &local.draft_id), json)
}

/// Removes an unsent local release draft from `state.db`.
pub(crate) fn delete_local_draft(
    state: &Writer,
    repo: &RepoRef,
    draft_id: &str,
) -> Result<(), DbError> {
    draft::save(state, local_draft_key(repo, draft_id), String::new())
}

/// The text of a draft, as a write sent it and as the editor keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DraftText {
    tag_name: String,
    target_commitish: String,
    name: String,
    body: String,
    prerelease: bool,
}

/// Keeps the text being sent, so it survives a restart or a refusal, with the previous tag and
/// the milestone the editor had chosen for it.
fn keep_sent_text(
    state: &Writer,
    repo: &RepoRef,
    draft_id: &str,
    text: DraftText,
    now: Timestamp,
) -> Result<(), DbError> {
    let (base_tag, milestone_id) = load_local_draft(state, repo, draft_id)?
        .map(|kept| (kept.base_tag, kept.milestone_id))
        .unwrap_or_default();
    save_local_draft(
        state,
        LocalReleaseDraft {
            draft_id: draft_id.to_string(),
            repo: repo.clone(),
            tag_name: text.tag_name,
            target_commitish: text.target_commitish,
            name: text.name,
            body: text.body,
            prerelease: text.prerelease,
            base_tag,
            milestone_id,
            saved_at: String::new(),
        },
        now,
    )
}

/// GitHub took `sent`: its local copy goes. Text typed since the send is newer than what GitHub
/// has, so it stays, under `release_id` (a new draft leaves its temporary id here).
fn settle_local_draft(
    state: &Writer,
    repo: &RepoRef,
    draft_id: &str,
    release_id: &str,
    sent: &DraftText,
) -> Result<(), DbError> {
    let Some(kept) = load_local_draft(state, repo, draft_id)? else {
        return Ok(());
    };
    let typed = DraftText {
        tag_name: kept.tag_name.clone(),
        target_commitish: kept.target_commitish.clone(),
        name: kept.name.clone(),
        body: kept.body.clone(),
        prerelease: kept.prerelease,
    };
    if typed == *sent {
        return delete_local_draft(state, repo, draft_id);
    }
    if draft_id != release_id {
        put_local_draft(
            state,
            &LocalReleaseDraft {
                draft_id: release_id.to_string(),
                ..kept
            },
        )?;
        delete_local_draft(state, repo, draft_id)?;
    }
    Ok(())
}

/// Queued creation of a remote draft release (`draft=true`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CreateDraft {
    pub(crate) temporary_id: String,
    pub(crate) repo: RepoRef,
    pub(crate) tag_name: String,
    pub(crate) target_commitish: String,
    pub(crate) name: String,
    pub(crate) body: String,
    pub(crate) prerelease: bool,
    pub(crate) author_login: String,
    pub(crate) queued_at: Timestamp,
    #[serde(default)]
    pub(crate) lookups: u32,
}

/// Queued patch of only changed fields on a release draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EditDraft {
    pub(crate) release_id: String,
    pub(crate) database_id: u64,
    pub(crate) repo: RepoRef,
    pub(crate) tag_name: Option<String>,
    pub(crate) target_commitish: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) body: Option<String>,
    pub(crate) prerelease: Option<bool>,
    pub(crate) base_tag_name: String,
    pub(crate) base_target_commitish: String,
    pub(crate) base_name: String,
    pub(crate) base_body: String,
    pub(crate) base_prerelease: bool,
}

impl EditDraft {
    /// The whole text the draft has once this edit is on GitHub.
    fn sent_text(&self) -> DraftText {
        fn of(changed: &Option<String>, base: &str) -> String {
            changed.clone().unwrap_or_else(|| base.to_string())
        }
        DraftText {
            tag_name: of(&self.tag_name, &self.base_tag_name),
            target_commitish: of(&self.target_commitish, &self.base_target_commitish),
            name: of(&self.name, &self.base_name),
            body: of(&self.body, &self.base_body),
            prerelease: self.prerelease.unwrap_or(self.base_prerelease),
        }
    }
}

/// Queued explicit publication (`draft=false`) of a saved draft at a reviewed revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PublishDraft {
    pub(crate) release_id: String,
    pub(crate) database_id: u64,
    pub(crate) repo: RepoRef,
    /// The `updated_at` revision reviewed by the user before publishing.
    pub(crate) reviewed_revision: String,
    /// Resolved commit OID of the target tag at review time, to detect target drift.
    pub(crate) expected_target_oid: Option<String>,
}

/// Detects whether any field edited in `edit` was modified remotely since `base_*`.
pub(crate) fn detect_conflict(edit: &EditDraft, remote: &Release) -> Option<ReleaseConflict> {
    let mut fields = Vec::new();
    if edit.tag_name.is_some() && remote.tag_name != edit.base_tag_name {
        fields.push("tag_name".to_string());
    }
    if edit.target_commitish.is_some() && remote.target_commitish != edit.base_target_commitish {
        fields.push("target_commitish".to_string());
    }
    if edit.name.is_some() && remote.name != edit.base_name {
        fields.push("name".to_string());
    }
    if edit.body.is_some() && remote.body != edit.base_body {
        fields.push("body".to_string());
    }
    if edit.prerelease.is_some() && remote.prerelease != edit.base_prerelease {
        fields.push("prerelease".to_string());
    }
    if fields.is_empty() {
        return None;
    }
    Some(ReleaseConflict {
        fields,
        remote_tag_name: remote.tag_name.clone(),
        remote_target_commitish: remote.target_commitish.clone(),
        remote_name: remote.name.clone(),
        remote_body: remote.body.clone(),
        remote_prerelease: remote.prerelease,
        remote_updated_at: remote.updated_at.clone(),
        local_tag_name: edit
            .tag_name
            .clone()
            .unwrap_or_else(|| edit.base_tag_name.clone()),
        local_target_commitish: edit
            .target_commitish
            .clone()
            .unwrap_or_else(|| edit.base_target_commitish.clone()),
        local_name: edit.name.clone().unwrap_or_else(|| edit.base_name.clone()),
        local_body: edit.body.clone().unwrap_or_else(|| edit.base_body.clone()),
        local_prerelease: edit.prerelease.unwrap_or(edit.base_prerelease),
    })
}

/// Queues creation of a remote draft release (`draft=true`). Validates tag name and explicit
/// target commitish; validation failure queues nothing.
#[expect(clippy::too_many_arguments, reason = "explicit release draft fields")]
pub(crate) fn propose_create_draft(
    storage: &Storage,
    temporary_id: String,
    repo: RepoRef,
    tag_name: String,
    target_commitish: String,
    name: String,
    body: String,
    prerelease: bool,
    now: Timestamp,
) -> Result<Changed, ActionError> {
    if !temporary_id.starts_with(NEW_RELEASE_PREFIX)
        || temporary_id.len() == NEW_RELEASE_PREFIX.len()
    {
        return Err(ActionError::InvalidRelease(format!(
            "temporary draft id must start with {NEW_RELEASE_PREFIX}"
        )));
    }
    if tag_name.trim().is_empty() {
        return Err(ActionError::InvalidRelease(
            "A tag name is required to create a release draft.".into(),
        ));
    }
    if target_commitish.trim().is_empty() {
        return Err(ActionError::InvalidRelease(
            "An explicit target commit or branch is required to create a release draft.".into(),
        ));
    }
    let author_login =
        crate::local::viewer_login(&storage.state)?.unwrap_or_else(|| "octocat".to_string());

    // Persist unsent draft in state.db so text survives restart or refusal.
    keep_sent_text(
        &storage.state,
        &repo,
        &temporary_id,
        DraftText {
            tag_name: tag_name.clone(),
            target_commitish: target_commitish.clone(),
            name: name.clone(),
            body: body.clone(),
            prerelease,
        },
        now,
    )?;

    let payload = to_payload(&Mutation::CreateReleaseDraft(CreateDraft {
        temporary_id: temporary_id.clone(),
        repo,
        tag_name,
        target_commitish,
        name,
        body,
        prerelease,
        author_login,
        queued_at: now,
        lookups: 0,
    }))?;
    write_queue::enqueue(&storage.state, payload)?;
    Ok(Changed {
        releases: vec![temporary_id],
        ..Changed::default()
    })
}

/// Queues an edit of a saved (or pending-create) release draft, patching only changed fields.
#[expect(clippy::too_many_arguments, reason = "explicit release draft fields")]
pub(crate) fn propose_edit_draft(
    storage: &Storage,
    release_id: String,
    tag_name: Option<String>,
    target_commitish: Option<String>,
    name: Option<String>,
    body: Option<String>,
    prerelease: Option<bool>,
    now: Timestamp,
) -> Result<Changed, ActionError> {
    if tag_name.as_deref().is_some_and(|t| t.trim().is_empty()) {
        return Err(ActionError::InvalidRelease(
            "Tag name cannot be empty.".into(),
        ));
    }
    if target_commitish
        .as_deref()
        .is_some_and(|t| t.trim().is_empty())
    {
        return Err(ActionError::InvalidRelease(
            "Target commitish cannot be empty.".into(),
        ));
    }

    let entries = write_queue::entries(&storage.state)?;
    let parsed = replica::overlay::parse(&entries);
    let shown = shown_release(storage, &release_id, &parsed)?
        .ok_or_else(|| ActionError::UnknownRelease(release_id.clone()))?;
    if !shown.draft {
        return Err(ActionError::InvalidRelease(
            "Only draft releases can be edited here.".into(),
        ));
    }

    let tag_diff = tag_name.filter(|v| v != &shown.tag_name);
    let target_diff = target_commitish.filter(|v| v != &shown.target_commitish);
    let name_diff = name.filter(|v| v != &shown.name);
    let body_diff = body.filter(|v| v != &shown.body);
    let pre_diff = prerelease.filter(|v| *v != shown.prerelease);

    // GitHub refused the create of this temporary draft: nothing exists to edit, so the create
    // is queued again with the new text, or the same
    // one (the branch it names may exist by now), under the same temporary id. A
    // create still pending, sending or unknown takes the edit below, rebound to the real id once
    // it is confirmed.
    let refused_create = parsed.iter().find_map(|(entry, mutation)| match mutation {
        Mutation::CreateReleaseDraft(create)
            if create.temporary_id == release_id && entry.state == EntryState::Rejected =>
        {
            Some(create.clone())
        }
        _ => None,
    });

    if refused_create.is_none()
        && tag_diff.is_none()
        && target_diff.is_none()
        && name_diff.is_none()
        && body_diff.is_none()
        && pre_diff.is_none()
    {
        return Ok(Changed::default());
    }

    let next_tag = tag_diff.clone().unwrap_or_else(|| shown.tag_name.clone());
    let next_target = target_diff
        .clone()
        .unwrap_or_else(|| shown.target_commitish.clone());
    let next_name = name_diff.clone().unwrap_or_else(|| shown.name.clone());
    let next_body = body_diff.clone().unwrap_or_else(|| shown.body.clone());
    let next_pre = pre_diff.unwrap_or(shown.prerelease);

    // The previous refusals for this release leave as the new change comes in.
    let refused: Vec<MutationId> = parsed
        .iter()
        .filter(|(entry, mutation)| {
            entry.state == EntryState::Rejected
                && mutation.release_id() == Some(release_id.as_str())
        })
        .map(|(entry, _)| entry.id)
        .collect();

    if is_temporary_release_id(&release_id)
        && let Some(create) = refused_create
    {
        keep_sent_text(
            &storage.state,
            &create.repo,
            &release_id,
            DraftText {
                tag_name: next_tag.clone(),
                target_commitish: next_target.clone(),
                name: next_name.clone(),
                body: next_body.clone(),
                prerelease: next_pre,
            },
            now,
        )?;
        let payload = to_payload(&Mutation::CreateReleaseDraft(CreateDraft {
            temporary_id: release_id.clone(),
            tag_name: next_tag,
            target_commitish: next_target,
            name: next_name,
            body: next_body,
            prerelease: next_pre,
            lookups: 0,
            ..create
        }))?;
        write_queue::enqueue_all_and_remove(&storage.state, vec![payload], refused)?;
        return Ok(Changed {
            releases: vec![release_id],
            ..Changed::default()
        });
    }
    for id in refused {
        write_queue::remove(&storage.state, id)?;
    }

    // Keep unsent text in state.db across restart or refusal.
    keep_sent_text(
        &storage.state,
        &shown.repo,
        &release_id,
        DraftText {
            tag_name: next_tag,
            target_commitish: next_target,
            name: next_name,
            body: next_body,
            prerelease: next_pre,
        },
        now,
    )?;

    let payload = to_payload(&Mutation::EditReleaseDraft(EditDraft {
        release_id: release_id.clone(),
        database_id: shown.database_id,
        repo: shown.repo,
        tag_name: tag_diff,
        target_commitish: target_diff,
        name: name_diff,
        body: body_diff,
        prerelease: pre_diff,
        base_tag_name: shown.tag_name,
        base_target_commitish: shown.target_commitish,
        base_name: shown.name,
        base_body: shown.body,
        base_prerelease: shown.prerelease,
    }))?;
    write_queue::enqueue(&storage.state, payload)?;
    Ok(Changed {
        releases: vec![release_id],
        ..Changed::default()
    })
}

/// Queues explicit publication (`draft=false`) of a saved draft at `reviewed_revision`.
pub(crate) fn propose_publish(
    storage: &Storage,
    release_id: String,
    reviewed_revision: String,
    expected_target_oid: Option<String>,
) -> Result<Changed, ActionError> {
    let entries = write_queue::entries(&storage.state)?;
    let parsed = replica::overlay::parse(&entries);
    let shown = shown_release(storage, &release_id, &parsed)?
        .ok_or_else(|| ActionError::UnknownRelease(release_id.clone()))?;
    if !shown.draft {
        return Err(ActionError::InvalidRelease(
            "Release is already published.".into(),
        ));
    }
    // Block if there is an unresolved conflict or refusal on this draft.
    for (entry, mutation) in &parsed {
        if entry.state == EntryState::Rejected && mutation.release_id() == Some(release_id.as_str())
        {
            return Err(ActionError::InvalidRelease(
                "Resolve draft conflicts or refused edits before publishing.".into(),
            ));
        }
    }
    // Block known target drift immediately on enqueue.
    if let Some(expected) = &expected_target_oid {
        let current_oid = storage.cache_reader.call({
            let repo = shown.repo.clone();
            let tag = shown.tag_name.clone();
            move |c| replica::releases::read_tag_oid(c, &repo, &tag)
        })?;
        if let Some(actual) = current_oid
            && &actual != expected
        {
            return Err(ActionError::InvalidRelease(format!(
                "Target tag {} moved from {} to {}; review the updated comparison before publishing.",
                shown.tag_name, expected, actual
            )));
        }
    }

    let payload = to_payload(&Mutation::PublishRelease(PublishDraft {
        release_id: release_id.clone(),
        database_id: shown.database_id,
        repo: shown.repo,
        reviewed_revision,
        expected_target_oid,
    }))?;
    write_queue::enqueue(&storage.state, payload)?;
    Ok(Changed {
        releases: vec![release_id],
        ..Changed::default()
    })
}

/// Discards a local rejected/unconfirmed draft creation and its unsent draft state.
pub(crate) fn discard_draft(
    storage: &Storage,
    repo: &RepoRef,
    release_id: &str,
) -> Result<Changed, ActionError> {
    let entries = write_queue::entries(&storage.state)?;
    let parsed = replica::overlay::parse(&entries);
    for (entry, mutation) in &parsed {
        if mutation.release_id() == Some(release_id) {
            write_queue::remove(&storage.state, entry.id)?;
        }
    }
    delete_local_draft(&storage.state, repo, release_id)?;
    Ok(Changed {
        releases: vec![release_id.to_string()],
        ..Changed::default()
    })
}

fn shown_release(
    storage: &Storage,
    release_id: &str,
    parsed: &[(write_queue::Entry, Mutation)],
) -> Result<Option<Release>, DbError> {
    let remote = storage.cache_reader.call({
        let id = release_id.to_string();
        move |c| replica::releases::read_release_by_id(c, &id)
    })?;
    let mut repos = Vec::new();
    if let Some(r) = &remote {
        repos.push(r.repo.full_name());
    }
    for (_, m) in parsed {
        if let Mutation::CreateReleaseDraft(c) = m
            && c.temporary_id == release_id
        {
            repos.push(c.repo.full_name());
        }
    }
    let only = [release_id.to_string()];
    let mut overlaid = replica::releases::apply_release_overlay(
        remote.into_iter().collect(),
        &repos,
        Some(&only),
        parsed,
    );
    Ok(overlaid.pop())
}

/// After a lookup read: the headers' rate-limit readings, without counting a write.
fn observe_rates(github: &dyn Github, budget: &mut Budget, sent: &mut Sent) {
    for reading in github.rate_limits() {
        if budget.observe(reading) {
            sent.readings.push(reading);
        }
    }
}

/// After a write that failed: one that left (GitHub answered an error, or its answer was lost)
/// counts for the secondary limits and its headers are read; one that never left does not.
fn after_failed_write(
    github: &dyn Github,
    budget: &mut Budget,
    now: Timestamp,
    sent: &mut Sent,
    error: &GithubError,
) {
    if !matches!(error, GithubError::Network(_)) {
        after_write(github, budget, now, sent);
    }
}

/// [`after_failed_write`], then what the error means for the entry.
fn failed_outcome(
    github: &dyn Github,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: &Sending,
    err: &GithubError,
    classify_with: fn(&GithubError, Timestamp, u32) -> Outcome,
) -> Outcome {
    after_failed_write(github, budget, entry.now, sent, err);
    classify_with(err, entry.now, entry.attempts)
}

fn wake_at(sent: &mut Sent, at: Timestamp) {
    sent.next_wake = Some(sent.next_wake.map_or(at, |w| w.min(at)));
}

/// Sends a release mutation (`CreateReleaseDraft`, `EditReleaseDraft`, `PublishRelease`).
pub(crate) async fn send(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mutation: Mutation,
) -> Result<Flow, DbError> {
    match mutation {
        Mutation::CreateReleaseDraft(create) => {
            send_create(github, storage, budget, sent, entry, create).await
        }
        Mutation::EditReleaseDraft(edit) => {
            send_edit(github, storage, budget, sent, entry, edit).await
        }
        Mutation::PublishRelease(pub_m) => {
            send_publish(github, storage, budget, sent, entry, pub_m).await
        }
        _ => Ok(Flow::Next),
    }
}

/// Reconciles an `unknown` release create or publish after `NoAnswer` or restart.
pub(crate) async fn look_up(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mutation: Mutation,
) -> Result<Flow, DbError> {
    match mutation {
        Mutation::CreateReleaseDraft(create) => {
            look_up_create(github, storage, budget, sent, entry, create).await
        }
        Mutation::PublishRelease(pub_m) => {
            look_up_publish(github, storage, budget, sent, entry, pub_m).await
        }
        _ => {
            write_queue::resend(&storage.state, vec![entry.id])?;
            Ok(Flow::Next)
        }
    }
}

async fn send_create(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    create: CreateDraft,
) -> Result<Flow, DbError> {
    let res = github
        .create_release_draft(NewReleaseDraft {
            repo: create.repo.clone(),
            tag_name: create.tag_name.clone(),
            target_commitish: create.target_commitish.clone(),
            name: create.name.clone(),
            body: create.body.clone(),
            prerelease: create.prerelease,
        })
        .await;
    match res {
        Ok(metered) => {
            spend(budget, entry.now, sent, metered.usage);
            after_write(github, budget, entry.now, sent);
            confirm_create(storage, sent, entry.id, &create, metered.value)?;
            Ok(Flow::Next)
        }
        Err(err @ GithubError::NoAnswer(_)) => {
            after_failed_write(github, budget, entry.now, sent, &err);
            let wait = Timestamp(entry.now.0 + RECONCILE_WAIT_MS);
            write_queue::mark_unknown(
                &storage.state,
                entry.id,
                0,
                "Sent; GitHub has not answered, reconciling draft release.".into(),
                wait,
            )?;
            sent.changed.releases.push(create.temporary_id);
            wake_at(sent, wait);
            Ok(Flow::Stop)
        }
        Err(err) => match failed_outcome(github, budget, sent, &entry, &err, classify) {
            Outcome::Rejected(reason) => {
                reject_dependent_chain(storage, sent, entry.id, &create.temporary_id, reason)?;
                Ok(Flow::Next)
            }
            Outcome::Retry {
                not_before,
                attempts,
            } => {
                sent.changed.releases.push(create.temporary_id);
                retry(storage, sent, entry, err, not_before, attempts)
            }
        },
    }
}

async fn look_up_create(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mut create: CreateDraft,
) -> Result<Flow, DbError> {
    let mut page: u32 = 1;
    let mut visible = Vec::new();
    loop {
        match github
            .list_releases(ReleasesQuery {
                repo: create.repo.clone(),
                page,
                etag: None,
            })
            .await
        {
            Ok(metered) => {
                spend(budget, entry.now, sent, metered.usage);
                observe_rates(github, budget, sent);
                match metered.value {
                    crate::github::Conditional::NotModified => break,
                    crate::github::Conditional::Modified { value, .. } => {
                        let has_next = value.has_next;
                        visible.extend(value.releases);
                        if !has_next {
                            break;
                        }
                        page += 1;
                    }
                }
            }
            Err(err) => {
                // Neither success nor absence could be established: keep unknown, never replay!
                let attempts = entry.attempts + 1;
                let wait = Timestamp(entry.now.0 + backoff(attempts));
                write_queue::mark_unknown(
                    &storage.state,
                    entry.id,
                    attempts,
                    format!("Could not reconcile draft release yet: {err}"),
                    wait,
                )?;
                sent.changed.releases.push(create.temporary_id);
                wake_at(sent, wait);
                return Ok(Flow::Stop);
            }
        }
    }

    let exact_matches: Vec<&RemoteRelease> = visible
        .iter()
        .filter(|r| {
            r.draft
                && r.tag_name == create.tag_name
                && r.target_commitish == create.target_commitish
                && r.name == create.name
                && r.body == create.body
                && r.prerelease == create.prerelease
        })
        .collect();

    let tag_collisions: Vec<&RemoteRelease> = visible
        .iter()
        .filter(|r| {
            r.tag_name == create.tag_name
                && !(r.draft
                    && r.target_commitish == create.target_commitish
                    && r.name == create.name
                    && r.body == create.body
                    && r.prerelease == create.prerelease)
        })
        .collect();

    if exact_matches.len() == 1 && tag_collisions.is_empty() {
        let found = exact_matches[0].clone();
        confirm_create(storage, sent, entry.id, &create, found)?;
        return Ok(Flow::Next);
    }

    if !tag_collisions.is_empty() || exact_matches.len() > 1 {
        // Collision or ambiguous match: keep local draft available for manual resolution, never
        // overwrite an existing release or publish a replacement!
        let reason = if exact_matches.len() > 1 {
            format!(
                "Ambiguous reconciliation: found {} matching draft releases for tag {}. Local draft preserved for manual resolution.",
                exact_matches.len(),
                create.tag_name
            )
        } else {
            format!(
                "Collision detected: tag {} already has another release on GitHub. Local draft preserved for manual resolution.",
                create.tag_name
            )
        };
        reject_dependent_chain(storage, sent, entry.id, &create.temporary_id, reason)?;
        return Ok(Flow::Next);
    }

    // Confirmed absent from visible repository releases.
    create.lookups += 1;
    let payload = to_payload(&Mutation::CreateReleaseDraft(create.clone()))?;
    if create.lookups < 2 {
        let wait = Timestamp(entry.now.0 + RECONCILE_WAIT_MS);
        write_queue::look_up_later(
            &storage.state,
            entry.id,
            payload,
            0,
            "Draft not visible on GitHub yet; checking once more before retry.".into(),
            wait,
        )?;
        sent.changed.releases.push(create.temporary_id);
        wake_at(sent, wait);
        Ok(Flow::Stop)
    } else {
        write_queue::send_again(
            &storage.state,
            entry.id,
            payload,
            "Draft was not found on GitHub; retrying creation.".into(),
        )?;
        sent.changed.releases.push(create.temporary_id);
        Ok(Flow::Next)
    }
}

async fn send_edit(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    edit: EditDraft,
) -> Result<Flow, DbError> {
    // Check remote cache for conflicting edits before sending.
    let remote = storage.cache_reader.call({
        let id = edit.release_id.clone();
        move |c| replica::releases::read_release_by_id(c, &id)
    })?;
    if let Some(remote_rel) = remote {
        let as_release = Release::from(remote_rel.clone());
        if let Some(conflict) = detect_conflict(&edit, &as_release) {
            let reason = serde_json::to_string(&conflict)
                .unwrap_or_else(|_| "Conflicting remote edit on draft release.".to_string());
            reject_edit(storage, sent, entry.id, &edit, reason)?;
            return Ok(Flow::Next);
        }
    }

    let res = github
        .update_release(ReleasePatch {
            repo: edit.repo.clone(),
            database_id: edit.database_id,
            tag_name: edit.tag_name.clone(),
            target_commitish: edit.target_commitish.clone(),
            name: edit.name.clone(),
            body: edit.body.clone(),
            draft: None,
            prerelease: edit.prerelease,
        })
        .await;
    match res {
        Ok(metered) => {
            spend(budget, entry.now, sent, metered.usage);
            after_write(github, budget, entry.now, sent);
            let updated = metered.value;
            let response = Response::ReleaseUpdated {
                updated_release: updated.clone(),
            };
            // Rewrite any queued publish's reviewed_revision to our own confirmed edit revision so
            // our own edit does not look like unexpected remote drift!
            let rewrites =
                rewrite_publish_revision(storage, entry.id, &edit.release_id, &updated.updated_at)?;
            write_queue::mark_confirmed_and_rewrite(
                &storage.state,
                entry.id,
                response.clone(),
                rewrites,
            )?;
            write_queue::apply_response(&storage.cache, response.clone())?;
            write_queue::remove(&storage.state, entry.id)?;
            forget_older_release_refusals(storage, entry.id, &edit.release_id)?;
            let _ = settle_local_draft(
                &storage.state,
                &edit.repo,
                &edit.release_id,
                &edit.release_id,
                &edit.sent_text(),
            );
            sent.changed.extend(response.changed());
            Ok(Flow::Next)
        }
        Err(err) => match failed_outcome(github, budget, sent, &entry, &err, classify_idempotent) {
            Outcome::Rejected(reason) => {
                // Keep unsent text in state.db on refusal, and hand this edit's base to the
                // edits queued on top of it.
                reject_edit(storage, sent, entry.id, &edit, reason)?;
                Ok(Flow::Next)
            }
            Outcome::Retry {
                not_before,
                attempts,
            } => {
                sent.changed.releases.push(edit.release_id);
                retry(storage, sent, entry, err, not_before, attempts)
            }
        },
    }
}

async fn send_publish(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    pub_m: PublishDraft,
) -> Result<Flow, DbError> {
    // 0. Only a release GitHub created can be published: never `PATCH /releases/0`.
    if pub_m.database_id == 0 || is_temporary_release_id(&pub_m.release_id) {
        write_queue::reject(
            &storage.state,
            entry.id,
            "Blocked publication: this draft was never created on GitHub.".into(),
        )?;
        sent.changed.releases.push(pub_m.release_id);
        return Ok(Flow::Next);
    }

    // 1. Block if any earlier edit for this release is rejected / conflicted.
    let prior_rejected = write_queue::rejected_before(&storage.state, entry.id)?;
    let parsed_rejected = replica::overlay::parse(&prior_rejected);
    if parsed_rejected
        .iter()
        .any(|(_, m)| m.release_id() == Some(pub_m.release_id.as_str()))
    {
        write_queue::reject(
            &storage.state,
            entry.id,
            "Blocked publication: unresolved conflict or refused edit on this draft.".into(),
        )?;
        sent.changed.releases.push(pub_m.release_id);
        return Ok(Flow::Next);
    }

    // 2. Check cached remote release for revision drift or already-published state.
    let remote = storage.cache_reader.call({
        let id = pub_m.release_id.clone();
        move |c| replica::releases::read_release_by_id(c, &id)
    })?;
    if let Some(remote_rel) = &remote {
        if !remote_rel.draft {
            let response = Response::ReleaseUpdated {
                updated_release: remote_rel.clone(),
            };
            write_queue::mark_confirmed_and_rewrite(
                &storage.state,
                entry.id,
                response.clone(),
                Vec::new(),
            )?;
            write_queue::apply_response(&storage.cache, response.clone())?;
            write_queue::remove(&storage.state, entry.id)?;
            forget_older_release_refusals(storage, entry.id, &pub_m.release_id)?;
            let _ = delete_local_draft(&storage.state, &pub_m.repo, &pub_m.release_id);
            sent.changed.extend(response.changed());
            return Ok(Flow::Next);
        }
        if !pub_m.reviewed_revision.is_empty() && remote_rel.updated_at != pub_m.reviewed_revision {
            write_queue::reject(
                &storage.state,
                entry.id,
                format!(
                    "Blocked publication: draft changed remotely (reviewed {}, remote {}).",
                    pub_m.reviewed_revision, remote_rel.updated_at
                ),
            )?;
            sent.changed.releases.push(pub_m.release_id);
            return Ok(Flow::Next);
        }
        // 3. Check target drift against cached tag OID.
        if let Some(expected_oid) = &pub_m.expected_target_oid {
            let actual_oid = storage.cache_reader.call({
                let repo = pub_m.repo.clone();
                let tag = remote_rel.tag_name.clone();
                move |c| replica::releases::read_tag_oid(c, &repo, &tag)
            })?;
            if let Some(actual) = actual_oid
                && &actual != expected_oid
            {
                write_queue::reject(
                    &storage.state,
                    entry.id,
                    format!(
                        "Blocked publication: target tag {} drifted from {} to {}.",
                        remote_rel.tag_name, expected_oid, actual
                    ),
                )?;
                sent.changed.releases.push(pub_m.release_id);
                return Ok(Flow::Next);
            }
        }
    }

    // Patch the SAME release with `draft=false` (no other fields).
    let res = github
        .update_release(ReleasePatch {
            repo: pub_m.repo.clone(),
            database_id: pub_m.database_id,
            tag_name: None,
            target_commitish: None,
            name: None,
            body: None,
            draft: Some(false),
            prerelease: None,
        })
        .await;
    match res {
        Ok(metered) => {
            spend(budget, entry.now, sent, metered.usage);
            after_write(github, budget, entry.now, sent);
            let response = Response::ReleaseUpdated {
                updated_release: metered.value,
            };
            write_queue::mark_confirmed_and_rewrite(
                &storage.state,
                entry.id,
                response.clone(),
                Vec::new(),
            )?;
            write_queue::apply_response(&storage.cache, response.clone())?;
            write_queue::remove(&storage.state, entry.id)?;
            forget_older_release_refusals(storage, entry.id, &pub_m.release_id)?;
            let _ = delete_local_draft(&storage.state, &pub_m.repo, &pub_m.release_id);
            sent.changed.extend(response.changed());
            Ok(Flow::Next)
        }
        Err(err @ GithubError::NoAnswer(_)) => {
            after_failed_write(github, budget, entry.now, sent, &err);
            let wait = Timestamp(entry.now.0 + RECONCILE_WAIT_MS);
            write_queue::mark_unknown(
                &storage.state,
                entry.id,
                0,
                "Publish sent; GitHub has not answered, reconciling by release ID.".into(),
                wait,
            )?;
            sent.changed.releases.push(pub_m.release_id);
            wake_at(sent, wait);
            Ok(Flow::Stop)
        }
        Err(err) => match failed_outcome(github, budget, sent, &entry, &err, classify) {
            Outcome::Rejected(reason) => {
                write_queue::reject(&storage.state, entry.id, reason)?;
                sent.changed.releases.push(pub_m.release_id);
                Ok(Flow::Next)
            }
            Outcome::Retry {
                not_before,
                attempts,
            } => {
                sent.changed.releases.push(pub_m.release_id);
                retry(storage, sent, entry, err, not_before, attempts)
            }
        },
    }
}

async fn look_up_publish(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    pub_m: PublishDraft,
) -> Result<Flow, DbError> {
    match github
        .get_release(pub_m.repo.clone(), pub_m.database_id)
        .await
    {
        Ok(metered) => {
            spend(budget, entry.now, sent, metered.usage);
            observe_rates(github, budget, sent);
            match metered.value {
                Some(rel) if !rel.draft => {
                    // Confirmed published on GitHub! Settle without re-patching.
                    let response = Response::ReleaseUpdated {
                        updated_release: rel,
                    };
                    write_queue::mark_confirmed_and_rewrite(
                        &storage.state,
                        entry.id,
                        response.clone(),
                        Vec::new(),
                    )?;
                    write_queue::apply_response(&storage.cache, response.clone())?;
                    write_queue::remove(&storage.state, entry.id)?;
                    forget_older_release_refusals(storage, entry.id, &pub_m.release_id)?;
                    let _ = delete_local_draft(&storage.state, &pub_m.repo, &pub_m.release_id);
                    sent.changed.extend(response.changed());
                    Ok(Flow::Next)
                }
                Some(rel) => {
                    // Still a draft on GitHub: verify no revision drift before retrying publish.
                    if !pub_m.reviewed_revision.is_empty()
                        && rel.updated_at != pub_m.reviewed_revision
                    {
                        write_queue::reject(
                            &storage.state,
                            entry.id,
                            format!(
                                "Draft changed remotely during uncertain publish (reviewed {}, remote {}).",
                                pub_m.reviewed_revision, rel.updated_at
                            ),
                        )?;
                        sent.changed.releases.push(pub_m.release_id);
                        return Ok(Flow::Next);
                    }
                    let payload = to_payload(&Mutation::PublishRelease(pub_m.clone()))?;
                    write_queue::send_again(
                        &storage.state,
                        entry.id,
                        payload,
                        "Release is still a draft on GitHub; retrying publication.".into(),
                    )?;
                    sent.changed.releases.push(pub_m.release_id);
                    Ok(Flow::Next)
                }
                None => {
                    write_queue::reject(
                        &storage.state,
                        entry.id,
                        "Draft release was deleted on GitHub before publication.".into(),
                    )?;
                    sent.changed.releases.push(pub_m.release_id);
                    Ok(Flow::Next)
                }
            }
        }
        Err(err) => {
            let attempts = entry.attempts + 1;
            let wait = Timestamp(entry.now.0 + backoff(attempts));
            write_queue::mark_unknown(
                &storage.state,
                entry.id,
                attempts,
                format!("Could not reconcile publication yet: {err}"),
                wait,
            )?;
            sent.changed.releases.push(pub_m.release_id);
            wake_at(sent, wait);
            Ok(Flow::Stop)
        }
    }
}

/// Clears prior rejected mutations for `release_id` once a newer edit or publication confirms.
fn forget_older_release_refusals(
    storage: &Storage,
    before: MutationId,
    release_id: &str,
) -> Result<(), DbError> {
    for entry in write_queue::rejected_before(&storage.state, before)? {
        if let Some(m) = Mutation::parse(&entry.payload)
            && m.release_id() == Some(release_id)
        {
            write_queue::remove(&storage.state, entry.id)?;
        }
    }
    Ok(())
}

fn confirm_create(
    storage: &Storage,
    sent: &mut Sent,
    entry_id: MutationId,
    create: &CreateDraft,
    created: RemoteRelease,
) -> Result<(), DbError> {
    // Rebind any queued EditReleaseDraft / PublishRelease referencing temporary_id to GitHub's
    // real node_id, database_id and initial updated_at revision in the same state.db transaction!
    let rewrites = rebind_temporary_release(
        storage,
        entry_id,
        &create.temporary_id,
        &created.node_id,
        created.database_id,
        &created.updated_at,
    )?;
    let release_id = created.node_id.clone();
    let response = Response::ReleaseDraftCreated {
        temporary_id: create.temporary_id.clone(),
        created_release: created,
    };
    write_queue::mark_confirmed_and_rewrite(&storage.state, entry_id, response.clone(), rewrites)?;
    write_queue::apply_response(&storage.cache, response.clone())?;
    write_queue::remove(&storage.state, entry_id)?;
    let _ = settle_local_draft(
        &storage.state,
        &create.repo,
        &create.temporary_id,
        &release_id,
        &DraftText {
            tag_name: create.tag_name.clone(),
            target_commitish: create.target_commitish.clone(),
            name: create.name.clone(),
            body: create.body.clone(),
            prerelease: create.prerelease,
        },
    );
    sent.changed.extend(response.changed());
    Ok(())
}

fn rebind_temporary_release(
    storage: &Storage,
    after: MutationId,
    temporary_id: &str,
    real_node_id: &str,
    real_database_id: u64,
    initial_revision: &str,
) -> Result<Vec<(MutationId, String)>, DbError> {
    let candidates = write_queue::entries_holding(&storage.state, after, temporary_id.to_string())?;
    let mut rewrites = Vec::new();
    for entry in candidates {
        let Some(mut mutation) = Mutation::parse(&entry.payload) else {
            continue;
        };
        let changed = match &mut mutation {
            Mutation::EditReleaseDraft(edit) if edit.release_id == temporary_id => {
                edit.release_id = real_node_id.to_string();
                edit.database_id = real_database_id;
                true
            }
            Mutation::PublishRelease(pub_m) if pub_m.release_id == temporary_id => {
                pub_m.release_id = real_node_id.to_string();
                pub_m.database_id = real_database_id;
                if is_temporary_release_id(&pub_m.reviewed_revision)
                    || pub_m.reviewed_revision.is_empty()
                {
                    pub_m.reviewed_revision = initial_revision.to_string();
                }
                true
            }
            _ => false,
        };
        if changed && let Ok(payload) = serde_json::to_string(&mutation) {
            rewrites.push((entry.id, payload));
        }
    }
    Ok(rewrites)
}

fn rewrite_publish_revision(
    storage: &Storage,
    after: MutationId,
    release_id: &str,
    new_revision: &str,
) -> Result<Vec<(MutationId, String)>, DbError> {
    let candidates = write_queue::entries_holding(&storage.state, after, release_id.to_string())?;
    let mut rewrites = Vec::new();
    for entry in candidates {
        let Some(mut mutation) = Mutation::parse(&entry.payload) else {
            continue;
        };
        if let Mutation::PublishRelease(pub_m) = &mut mutation
            && pub_m.release_id == release_id
        {
            pub_m.reviewed_revision = new_revision.to_string();
            if let Ok(payload) = serde_json::to_string(&mutation) {
                rewrites.push((entry.id, payload));
            }
        }
    }
    Ok(rewrites)
}

/// Rejects `edit` and, in the same `state.db` transaction, rebases the later edits of the same
/// release that were made on top of it: a field whose base is this edit's new value gets this
/// edit's base back, so the refusal does not look like a remote change to them.
fn reject_edit(
    storage: &Storage,
    sent: &mut Sent,
    entry_id: MutationId,
    edit: &EditDraft,
    reason: String,
) -> Result<(), DbError> {
    let later = write_queue::entries_holding(&storage.state, entry_id, edit.release_id.clone())?;
    let mut rewrites = Vec::new();
    for entry in later {
        if entry.state == EntryState::Rejected {
            continue;
        }
        let Some(mut mutation) = Mutation::parse(&entry.payload) else {
            continue;
        };
        let Mutation::EditReleaseDraft(next) = &mut mutation else {
            continue;
        };
        if next.release_id != edit.release_id || !rebase_onto_refused(next, edit) {
            continue;
        }
        if let Ok(payload) = serde_json::to_string(&mutation) {
            rewrites.push((entry.id, payload));
        }
    }
    write_queue::reject_and_rewrite(&storage.state, entry_id, reason, rewrites)?;
    sent.changed.releases.push(edit.release_id.clone());
    Ok(())
}

/// Moves `next`'s base off what the refused `edit` would have set. True when anything moved.
fn rebase_onto_refused(next: &mut EditDraft, refused: &EditDraft) -> bool {
    fn back<T: PartialEq + Clone>(
        base: &mut T,
        refused_value: Option<&T>,
        refused_base: &T,
    ) -> bool {
        match refused_value {
            Some(value) if base == value && value != refused_base => {
                *base = refused_base.clone();
                true
            }
            _ => false,
        }
    }
    let mut moved = back(
        &mut next.base_tag_name,
        refused.tag_name.as_ref(),
        &refused.base_tag_name,
    );
    moved |= back(
        &mut next.base_target_commitish,
        refused.target_commitish.as_ref(),
        &refused.base_target_commitish,
    );
    moved |= back(
        &mut next.base_name,
        refused.name.as_ref(),
        &refused.base_name,
    );
    moved |= back(
        &mut next.base_body,
        refused.body.as_ref(),
        &refused.base_body,
    );
    moved |= back(
        &mut next.base_prerelease,
        refused.prerelease.as_ref(),
        &refused.base_prerelease,
    );
    moved
}

fn reject_dependent_chain(
    storage: &Storage,
    sent: &mut Sent,
    entry_id: MutationId,
    temporary_id: &str,
    reason: String,
) -> Result<(), DbError> {
    let dependents =
        write_queue::entries_holding(&storage.state, entry_id, temporary_id.to_string())?;
    let mut rejected = vec![(entry_id, reason.clone())];
    for dep in dependents {
        if let Some(m) = Mutation::parse(&dep.payload)
            && m.release_id() == Some(temporary_id)
        {
            rejected.push((dep.id, reason.clone()));
        }
    }
    write_queue::reject_all_and_rewrite(&storage.state, rejected, Vec::new())?;
    sent.changed.releases.push(temporary_id.to_string());
    Ok(())
}
