//! The Sender: write queue entry → GitHub call → settle (ADR-0005, ADR-0008 decision 3).
//!
//! An action ([`propose`]) never touches the network: it checks what it can, keeps the base
//! value of the field it changes, adds a `pending` entry to the write queue and says which item
//! changed. The overlay (`replica::overlay`) shows the change at once.
//!
//! [`send_due`] runs inside `advance`, before the Readers. It takes the entries in order, paced
//! by the Budget under the secondary limits (ADR-0011), and settles each one:
//!
//! - GitHub's answer carries the item with every field the cache keeps: it is written to the
//!   cache in the three confirmation steps and the entry leaves the queue. The item is never
//!   read again for it (ADR-0005 point 3).
//! - A refusal: the entry becomes `rejected` with GitHub's reason, which takes it out of the
//!   overlay, so the field shows GitHub's value again.
//! - The network, GitHub's own trouble or a refused token: the entry waits and is sent again,
//!   2 s after the first failure and twice as long after each next one, up to 5 minutes. A rate
//!   limit waits for the time GitHub gives.
//!
//! Before sending, the remote value is compared with the entry's base value (architecture.md ›
//! Conflicts): if GitHub changed the field since, GitHub's value wins and the entry is rejected
//! with a reason that says so; if GitHub already holds the target, nothing is sent.

pub(crate) mod comments;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::clock::Timestamp;
use crate::db::{DbError, Storage};
use crate::github::{Github, GithubError, ItemFieldChange, RateReading, Usage};
use crate::model::{ProjectFieldType, ProjectInfo};
use crate::replica::write_queue::{self, MutationId, Next, Response};
use crate::replica::{self, Changed, overlay};
use crate::sync::SyncError;
use crate::sync::budget::Budget;

/// A single-select option: its id for GitHub and its name, which the cache keeps as the
/// field's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OptionValue {
    pub(crate) id: String,
    pub(crate) name: String,
}

/// What a write queue entry asks of GitHub, kept as JSON in its `payload`. Each kind keeps the
/// base value of every field it changes: the value shown when the user made the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Mutation {
    /// Sets a single-select field of a Project item to an option, or clears it.
    SetItemOption {
        project_id: String,
        item_id: String,
        field_id: String,
        /// The field's name: the key of its value in the cached item's `fields`.
        field_name: String,
        /// `None` clears the field.
        target: Option<OptionValue>,
        /// The field's value when the change was made; `None` when it was empty.
        base: Option<String>,
    },
    /// Posts a comment on an issue (`send::comments`).
    PostComment(comments::Post),
    /// Replaces the body of one of the viewer's comments.
    EditComment(comments::Edit),
    /// Deletes one of the viewer's comments.
    DeleteComment(comments::Delete),
}

impl Mutation {
    /// The Project item it changes, if it changes one.
    pub(crate) fn item_id(&self) -> Option<&str> {
        match self {
            Mutation::SetItemOption { item_id, .. } => Some(item_id),
            Mutation::PostComment(_) | Mutation::EditComment(_) | Mutation::DeleteComment(_) => {
                None
            }
        }
    }

    /// Applies the change to an item's fields, as the overlay shows it.
    pub(crate) fn apply(&self, fields: &mut BTreeMap<String, String>) {
        if let Mutation::SetItemOption {
            field_name, target, ..
        } = self
        {
            match target {
                Some(option) => {
                    fields.insert(field_name.clone(), option.name.clone());
                }
                None => {
                    fields.remove(field_name);
                }
            }
        }
    }

    /// Whether sending it twice does no harm: true for every mutation that sets a value, and for
    /// a delete (a second one finds nothing). An entry left `sending` by a crash is then simply
    /// sent again. A post is not: GitHub would make a second comment, so a lost one is looked
    /// up first (`comments::look_up`).
    pub(crate) fn is_idempotent(&self) -> bool {
        match self {
            Mutation::SetItemOption { .. }
            | Mutation::EditComment(_)
            | Mutation::DeleteComment(_) => true,
            Mutation::PostComment(_) => false,
        }
    }

    pub(crate) fn parse(payload: &str) -> Option<Mutation> {
        serde_json::from_str(payload).ok()
    }
}

/// Which of pard's fields an action changes, through the Project's mapping (ADR-0013 decision 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldRole {
    Status,
    Priority,
}

impl FieldRole {
    fn name(self) -> &'static str {
        match self {
            FieldRole::Status => "status",
            FieldRole::Priority => "priority",
        }
    }
}

/// A change the user makes, for [`crate::Engine::execute`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Sets an issue's status or priority in one of the chosen Projects to an option of the
    /// field the Project maps to that role, or clears it (`option_id: None`). Only for an issue
    /// that already has an item in that Project.
    SetField {
        issue_id: String,
        project_id: String,
        role: FieldRole,
        option_id: Option<String>,
    },
    /// Posts a comment on an issue of the chosen sources. `local_id` is the id the comment
    /// carries until GitHub gives it one, chosen by the UI so its own copy and the engine's are
    /// the same comment; it must start with `pending:`. Clears the issue's comment draft.
    PostComment {
        issue_id: String,
        local_id: String,
        body: String,
    },
    /// Replaces the body of one of the viewer's comments.
    EditComment { comment_id: String, body: String },
    /// Deletes one of the viewer's comments.
    DeleteComment { comment_id: String },
}

/// Why an action was not taken. Nothing was queued.
#[derive(Debug, thiserror::Error)]
pub enum ActionError {
    #[error("the Project {0} is not among the chosen sources")]
    ProjectNotChosen(String),
    #[error("the issue is not in this Project; adding it comes later")]
    NotInProject {
        issue_id: String,
        project_id: String,
    },
    #[error("no field plays {} in this Project", .0.name())]
    NoField(FieldRole),
    #[error("{option_id} is not an option of the field {field}")]
    UnknownOption { option_id: String, field: String },
    #[error("the issue {0} is not in the local copy")]
    UnknownIssue(String),
    #[error("the comment {0} is not in the local copy, or is not posted yet")]
    UnknownComment(String),
    #[error("a comment needs some text")]
    EmptyComment,
    #[error("only your own comments can be changed here")]
    NotYourComment,
    #[error("pard does not know yet who you are on GitHub; try again after the next sync")]
    ViewerUnknown,
    #[error("{0} is not an id pard can give a new comment")]
    BadLocalId(String),
    #[error(transparent)]
    Db(#[from] DbError),
}

/// Queues `action` against `project` (a chosen Project, with its fields and mapping) and says
/// which item now shows something else. A change to the value already shown queues nothing.
pub(crate) fn propose(
    storage: &Storage,
    project: &ProjectInfo,
    action: Action,
) -> Result<Changed, ActionError> {
    let Action::SetField {
        issue_id,
        project_id: _,
        role,
        option_id,
    } = action
    else {
        // Comment actions need no Project: `Engine::execute` sends them to `comments::propose`.
        return Ok(Changed::default());
    };
    let field_id = match role {
        FieldRole::Status => project.mapping.status_field_id.as_ref(),
        FieldRole::Priority => project.mapping.priority_field_id.as_ref(),
    };
    let field = field_id
        .and_then(|id| project.fields.iter().find(|f| &f.id == id))
        .filter(|f| f.data_type == ProjectFieldType::SingleSelect)
        .ok_or(ActionError::NoField(role))?;
    let target = match option_id {
        None => None,
        Some(option_id) => Some(
            field
                .options
                .iter()
                .find(|o| o.id == option_id)
                .map(|o| OptionValue {
                    id: o.id.clone(),
                    name: o.name.clone(),
                })
                .ok_or_else(|| ActionError::UnknownOption {
                    option_id,
                    field: field.name.clone(),
                })?,
        ),
    };
    // The queue first, then the cache: an entry settled in between shows up in the cache.
    let entries = write_queue::entries(&storage.state)?;
    let item = storage.cache_reader.call(|c| {
        let Some(item_id) = replica::item_of_issue(c, &project.id, &issue_id)? else {
            return Ok(None);
        };
        replica::read_item(c, &item_id)
    })?;
    let Some(mut item) = item else {
        return Err(ActionError::NotInProject {
            issue_id,
            project_id: project.id.clone(),
        });
    };
    let parsed = overlay::parse(&entries);
    overlay::apply(std::slice::from_mut(&mut item), &parsed);
    let base = item.fields.get(&field.name).cloned();
    if base.as_deref() == target.as_ref().map(|t| t.name.as_str()) {
        return Ok(Changed::default());
    }
    // A new change replaces the last refusal shown for the item.
    for (entry, mutation) in &parsed {
        if entry.state == write_queue::EntryState::Rejected
            && mutation.item_id() == Some(item.node_id.as_str())
        {
            write_queue::remove(&storage.state, entry.id)?;
        }
    }
    let mutation = Mutation::SetItemOption {
        project_id: project.id.clone(),
        item_id: item.node_id.clone(),
        field_id: field.id.clone(),
        field_name: field.name.clone(),
        target,
        base,
    };
    let payload = serde_json::to_string(&mutation)
        .map_err(|e| DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))?;
    write_queue::enqueue(&storage.state, payload)?;
    Ok(Changed {
        project_items: vec![item.node_id],
        ..Changed::default()
    })
}

/// Sends again every entry a crash or a database error left `unknown` whose mutation is
/// idempotent, in its place in the queue. Runs on open, after `write_queue::recover`, and at the
/// start of every send.
pub(crate) fn resume(storage: &Storage) -> Result<(), DbError> {
    let ids = write_queue::entries(&storage.state)?
        .into_iter()
        .filter(|e| e.state == write_queue::EntryState::Unknown)
        .filter(|e| Mutation::parse(&e.payload).is_some_and(|m| m.is_idempotent()))
        .map(|e| e.id)
        .collect();
    write_queue::resend(&storage.state, ids)
}

/// What one [`send_due`] did.
#[derive(Debug, Default)]
pub(crate) struct Sent {
    /// Items whose visible value or write state changed.
    pub(crate) changed: Changed,
    pub(crate) spent: Usage,
    /// When an entry waiting for its backoff or for the Budget may go.
    pub(crate) next_wake: Option<Timestamp>,
    /// Sends that will be tried again (the network, a refused token), and storage failures.
    pub(crate) failed: Vec<SyncError>,
    /// The rate-limit readings that said something new, taken after each write.
    pub(crate) readings: Vec<RateReading>,
}

/// The first wait after a failed send; each next one doubles, up to [`MAX_BACKOFF_MS`].
pub(crate) const FIRST_BACKOFF_MS: i64 = 2_000;
pub(crate) const MAX_BACKOFF_MS: i64 = 5 * 60_000;

/// How long to wait after the `attempts`-th failed send in a row.
pub(crate) fn backoff(attempts: u32) -> i64 {
    let doublings = attempts.saturating_sub(1).min(16);
    (FIRST_BACKOFF_MS << doublings).min(MAX_BACKOFF_MS)
}

/// What GitHub's answer means for the entry.
pub(crate) enum Outcome {
    Retry {
        not_before: Timestamp,
        attempts: u32,
    },
    Rejected(String),
}

/// A failed send: tried again later, or refused for good.
pub(crate) fn classify(error: &GithubError, now: Timestamp, attempts: u32) -> Outcome {
    match error {
        GithubError::Network(_) | GithubError::Unauthorized => {
            let attempts = attempts.saturating_add(1);
            Outcome::Retry {
                not_before: Timestamp(now.0 + backoff(attempts)),
                attempts,
            }
        }
        GithubError::RateLimited {
            retry_after_secs,
            reset_at,
        } => Outcome::Retry {
            not_before: retry_after_secs
                .map(|secs| Timestamp(now.0 + secs.max(0) * 1000))
                .or(reset_at.filter(|reset| *reset > now))
                .unwrap_or(Timestamp(now.0 + 60_000)),
            attempts,
        },
        GithubError::Unexpected(message) => Outcome::Rejected(message.clone()),
        other => Outcome::Rejected(other.to_string()),
    }
}

/// Sends every due entry, in order, while the Budget allows (ADR-0011). Stops at the first
/// entry that must wait, so the queue keeps its order.
pub(crate) async fn send_due(
    github: &dyn Github,
    storage: &Storage,
    now: Timestamp,
    budget: &mut Budget,
) -> Sent {
    let mut sent = Sent::default();
    if let Err(error) = send_each(github, storage, now, budget, &mut sent).await {
        // The entry it cut short is finished at the next send (`write_queue::finish_halfway`):
        // soon, not at the readers' next wake.
        let soon = Timestamp(now.0 + FIRST_BACKOFF_MS);
        sent.next_wake = Some(sent.next_wake.map_or(soon, |wake| wake.min(soon)));
        sent.failed.push(SyncError::Db(error));
    }
    sent.changed.dedup();
    sent
}

async fn send_each(
    github: &dyn Github,
    storage: &Storage,
    now: Timestamp,
    budget: &mut Budget,
    sent: &mut Sent,
) -> Result<(), DbError> {
    // What a database error left halfway in this run goes first, in its place in the queue.
    let (finished, _) = write_queue::finish_halfway(storage)?;
    for response in finished {
        sent.changed.extend(response.changed());
    }
    resume(storage)?;
    loop {
        if let Some(until) = budget.write_held_until(now) {
            sent.next_wake = Some(until);
            return Ok(());
        }
        let (id, payload, attempts, unknown) = match write_queue::take_next(&storage.state, now)? {
            Next::Empty => return Ok(()),
            Next::Wait(until) => {
                sent.next_wake = Some(until);
                return Ok(());
            }
            Next::Unknown {
                id,
                payload,
                attempts,
            } => (id, payload, attempts, true),
            Next::Due {
                id,
                payload,
                attempts,
            } => (id, payload, attempts, false),
        };
        let Some(mutation) = Mutation::parse(&payload) else {
            write_queue::reject(&storage.state, id, "pard cannot read this change".into())?;
            continue;
        };
        let entry = Sending { id, attempts, now };
        let flow = match mutation {
            Mutation::PostComment(post) if unknown => {
                comments::look_up(github, storage, budget, sent, entry, post).await?
            }
            // Only a post stays `unknown` (`resume`); anything else is safe to send again.
            _ if unknown => {
                write_queue::resend(&storage.state, vec![id])?;
                Flow::Next
            }
            Mutation::PostComment(post) => {
                comments::post(github, storage, budget, sent, entry, post).await?
            }
            Mutation::EditComment(edit) => {
                comments::edit(github, storage, budget, sent, entry, edit).await?
            }
            Mutation::DeleteComment(delete) => {
                comments::delete(github, storage, budget, sent, entry, delete).await?
            }
            set @ Mutation::SetItemOption { .. } => {
                send_item_option(github, storage, budget, sent, entry, set).await?
            }
        };
        if flow == Flow::Stop {
            return Ok(());
        }
    }
}

/// The entry being sent: its id, how many sends failed before, and the time of this `advance`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sending {
    pub(crate) id: MutationId,
    pub(crate) attempts: u32,
    pub(crate) now: Timestamp,
}

/// Whether the Sender goes on with the next entry or stops for now (the entry waits, and the
/// ones after it too).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Next,
    Stop,
}

/// After every write call: counts it for the secondary limits and reads the headers its answer
/// brought, so a limit emptied by this write holds the next one (`write_held_until`) instead of
/// sending it into a rate limit.
pub(crate) fn after_write(
    github: &dyn Github,
    budget: &mut Budget,
    now: Timestamp,
    sent: &mut Sent,
) {
    budget.record_write(now);
    for reading in github.rate_limits() {
        if budget.observe(reading) {
            sent.readings.push(reading);
        }
    }
}

/// Counts what a call that answered spent.
pub(crate) fn spend(budget: &mut Budget, now: Timestamp, sent: &mut Sent, usage: Usage) {
    budget.record(now, usage);
    sent.spent = sent.spent.plus(usage);
}

/// A failed send that may work later: the entry waits and is sent again; the queue stops.
pub(crate) fn retry(
    storage: &Storage,
    sent: &mut Sent,
    entry: Sending,
    error: GithubError,
    not_before: Timestamp,
    attempts: u32,
) -> Result<Flow, DbError> {
    write_queue::retry_later(
        &storage.state,
        entry.id,
        attempts,
        error.to_string(),
        not_before,
    )?;
    sent.next_wake = Some(not_before);
    sent.failed.push(SyncError::Github(error));
    Ok(Flow::Stop)
}

/// What GitHub's error means for an entry that is safe to send again: a lost answer is treated
/// like the network.
pub(crate) fn classify_idempotent(error: &GithubError, now: Timestamp, attempts: u32) -> Outcome {
    match error {
        GithubError::NoAnswer(message) => {
            classify(&GithubError::Network(message.clone()), now, attempts)
        }
        other => classify(other, now, attempts),
    }
}

async fn send_item_option(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mutation: Mutation,
) -> Result<Flow, DbError> {
    let id = entry.id;
    let Mutation::SetItemOption {
        project_id,
        item_id,
        field_id,
        target,
        ..
    } = mutation.clone()
    else {
        return Ok(Flow::Next);
    };
    sent.changed.project_items.push(item_id.clone());
    if settled_without_sending(storage, id, &mutation)? {
        return Ok(Flow::Next);
    }
    let answer = github
        .set_item_field(ItemFieldChange {
            project_id,
            item_id,
            field_id,
            option_id: target.map(|t| t.id),
        })
        .await;
    after_write(github, budget, entry.now, sent);
    match answer {
        Ok(confirmed) => {
            spend(budget, entry.now, sent, confirmed.usage);
            write_queue::confirm(storage, id, Response::ProjectItem(confirmed.value))?;
            forget_older_refusals(storage, id, &mutation)?;
            Ok(Flow::Next)
        }
        Err(error) => match classify_idempotent(&error, entry.now, entry.attempts) {
            Outcome::Rejected(reason) => {
                reject(storage, id, &mutation, reason)?;
                Ok(Flow::Next)
            }
            Outcome::Retry {
                not_before,
                attempts,
            } => retry(storage, sent, entry, error, not_before, attempts),
        },
    }
}

/// Compares GitHub's value, as last read, with the entry (architecture.md › Conflicts). True
/// when the entry is settled without a call: removed because GitHub already holds the target,
/// or rejected because GitHub changed the field since the base value. False: send it.
fn settled_without_sending(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
) -> Result<bool, DbError> {
    let Mutation::SetItemOption {
        item_id,
        field_name,
        target,
        base,
        ..
    } = mutation
    else {
        return Ok(false);
    };
    let Some(remote) = storage
        .cache_reader
        .call(|c| replica::read_item(c, item_id))?
    else {
        // Not read yet: GitHub decides.
        return Ok(false);
    };
    let remote = remote.fields.get(field_name);
    if remote.map(String::as_str) == target.as_ref().map(|t| t.name.as_str()) {
        write_queue::remove(&storage.state, id)?;
        return Ok(true);
    }
    if remote != base.as_ref() {
        let reason = match remote {
            Some(value) => format!("{field_name} was changed on GitHub to {value} first"),
            None => format!("{field_name} was cleared on GitHub first"),
        };
        reject(storage, id, mutation, reason)?;
        return Ok(true);
    }
    Ok(false)
}

/// A change to a field went through: a refusal of an earlier change to the same field no longer
/// explains what the item shows, so it leaves the queue.
fn forget_older_refusals(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
) -> Result<(), DbError> {
    let Mutation::SetItemOption {
        item_id, field_id, ..
    } = mutation
    else {
        return Ok(());
    };
    for entry in write_queue::entries(&storage.state)? {
        let same_field = Mutation::parse(&entry.payload).is_some_and(|m| match m {
            Mutation::SetItemOption {
                item_id: other_item,
                field_id: other_field,
                ..
            } => &other_item == item_id && &other_field == field_id,
            _ => false,
        });
        if entry.id.0 < id.0 && entry.state == write_queue::EntryState::Rejected && same_field {
            write_queue::remove(&storage.state, entry.id)?;
        }
    }
    Ok(())
}

/// Rejects the entry `id` (its `mutation`) with `reason`. The later changes to the same field
/// that were made on top of it (their base is its target) take its base instead, so they are
/// compared with what GitHub held before it, not with a value GitHub never had
/// (architecture.md › Conflicts).
fn reject(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
    reason: String,
) -> Result<(), DbError> {
    let Mutation::SetItemOption {
        item_id,
        field_id,
        target,
        base,
        ..
    } = mutation
    else {
        return write_queue::reject(&storage.state, id, reason);
    };
    let on_top = target.as_ref().map(|t| t.name.as_str());
    let mut rewrites = Vec::new();
    for entry in write_queue::entries(&storage.state)? {
        if entry.id.0 <= id.0 || entry.state == write_queue::EntryState::Rejected {
            continue;
        }
        let Some(Mutation::SetItemOption {
            project_id,
            item_id: later_item,
            field_id: later_field,
            field_name,
            target: later_target,
            base: later_base,
        }) = Mutation::parse(&entry.payload)
        else {
            continue;
        };
        if &later_item != item_id || &later_field != field_id || later_base.as_deref() != on_top {
            continue;
        }
        let rebased = Mutation::SetItemOption {
            project_id,
            item_id: later_item,
            field_id: later_field,
            field_name,
            target: later_target,
            base: base.clone(),
        };
        rewrites.push((entry.id, to_payload(&rebased)?));
    }
    write_queue::reject_and_rewrite(&storage.state, id, reason, rewrites)
}

/// A mutation as the write queue keeps it.
pub(crate) fn to_payload(mutation: &Mutation) -> Result<String, DbError> {
    serde_json::to_string(mutation)
        .map_err(|e| DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))
}

#[cfg(test)]
mod tests;
