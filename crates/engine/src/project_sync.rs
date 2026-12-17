//! Keeping the pard projects in step through a private repository (ADR-0013 decision 7).
//!
//! Projects live in `state.db`. When the user asks, they are also kept in one file,
//! `projects.json`, at the root of a private repository of theirs (`pard-data` by default), so
//! another computer, or a team invited to that repository, has them too. pard never depends on
//! a server of its own, and creates a repository only in [`Engine::enable_project_sync`].
//!
//! # No write queue
//!
//! This is not a `write_queue` entry. What is pending is the difference between the file as it
//! was last read or written (kept in `state.db`, [`store`]) and the projects. So a crash, a
//! restart or a day offline needs no recovery of its own: the next step sees the difference and
//! closes it. A crash after a write went in and before its `sha` was kept costs one read, which
//! finds the file already holds everything.
//!
//! # A step
//!
//! One runs inside [`Engine::advance`](crate::Engine::advance), through the Budget like every
//! read and write ([`step`]): a conditional read every 60 s while focused and every 10 min in
//! the background, and after `refresh_now`; a free `304` when nothing changed. A `200` is merged
//! into the projects in one transaction ([`merge`]), and when the merge differs from the file it
//! is written with the `sha` that was read. A local change is sent about 2 s after the last one,
//! so dragging ten projects makes one commit. A `409` or `422` reads again, merges and writes,
//! three times at most, then waits for the next interval.
//!
//! # A refusal is not a race
//!
//! GitHub answers `409` or `422` both when the file moved and when a rule of the repository
//! (branch protection, a ruleset, a required signature) refuses the commit, and keeps its
//! message in the answer. So a stale write is told apart by reading again: when the read finds
//! the file at the same `sha` the write named (or still missing, when the write meant to create
//! it), the file did not move. One such read is not proof, since a read may answer from a cache
//! right after another computer wrote; **two in a row are** (the second write is the proof the
//! first was not a fluke, and costs one more request, not a loop). Then the step stops with a
//! stored problem, "GitHub refused to save your projects in `owner/name`: GitHub's message.",
//! and the projects here stay. A `sha` that did move is a real race and keeps the three
//! attempts.
//!
//! A refused sync does not write every interval. Reading goes on (a free `304` while nothing
//! changed, so what other computers write still arrives), but a write is tried again only when
//! the user changes a project, asks to sync now (`refresh_now`), or restarts the app. The
//! background interval does not retry: a rule is changed by a person, who can say "sync now",
//! and a commit attempt a minute is noise in the repository's rule log. The problem lifts by
//! itself when a write goes through, or when the file and the projects match again.
//!
//! Before each write the repository is checked: still private and still writable, or the step
//! stops with the reason and writes nothing. A file this build cannot read is never overwritten.

mod enable;
pub(crate) mod file;
pub(crate) mod merge;
pub(crate) mod step;
pub(crate) mod store;

#[cfg(test)]
mod tests;

pub(crate) use enable::{resolve_create, resolve_existing};
pub(crate) use step::{Ctx, Outcome, Runtime, step};

use crate::clock::Timestamp;
use crate::db::{DbError, Writer};
use crate::model::RepoRef;

/// The id `changed { entity: ProjectSync }` carries: there is one sync.
pub const PROJECT_SYNC_ID: &str = "project_sync";

/// The name of the repository pard creates for the projects.
pub const DATA_REPO: &str = "pard-data";

/// Where [`Engine::enable_project_sync`](crate::Engine::enable_project_sync) keeps the projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncTarget {
    /// A private `pard-data` under the signed-in account, made with a README when it is not
    /// there. One that is there and private is used.
    Create,
    /// A private repository the user chose, that they can write to.
    Existing(RepoRef),
}

/// How the sync stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ProjectSyncStatus {
    /// Not asked for.
    #[default]
    Off,
    /// On, and the file was not read yet.
    Waiting,
    /// The projects matched the file at `at`.
    InStep { at: Timestamp },
    /// Stopped. Local projects stay as they are. `reason` is for people.
    Failed { reason: String },
}

/// The sync in the snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectSync {
    pub repo: Option<RepoRef>,
    pub status: ProjectSyncStatus,
}

impl ProjectSync {
    pub(crate) fn of(config: Option<&store::Config>) -> ProjectSync {
        let Some(config) = config else {
            return ProjectSync::default();
        };
        let status = match (&config.problem, config.matched_at) {
            (Some(reason), _) => ProjectSyncStatus::Failed {
                reason: reason.clone(),
            },
            (None, Some(at)) => ProjectSyncStatus::InStep { at },
            (None, None) => ProjectSyncStatus::Waiting,
        };
        ProjectSync {
            repo: Some(config.repo.clone()),
            status,
        }
    }

    /// Whether a person would see a difference: the same, ignoring when it last matched.
    pub(crate) fn looks_like(&self, other: &ProjectSync) -> bool {
        let at_ignored = |status: &ProjectSyncStatus| match status {
            ProjectSyncStatus::InStep { .. } => ProjectSyncStatus::InStep { at: Timestamp(0) },
            other => other.clone(),
        };
        self.repo == other.repo && at_ignored(&self.status) == at_ignored(&other.status)
    }
}

/// The sync as the snapshot shows it.
pub(crate) fn view(state: &Writer) -> Result<ProjectSync, DbError> {
    Ok(ProjectSync::of(store::load(state)?.as_ref()))
}

/// The one thing pard says when a repository is public.
const PUBLIC_REFUSED: &str = "pard keeps projects only in a private repository.";

/// Why a sync was not turned on. Nothing was changed. The messages are written for people;
/// [`ProjectSyncError::code`] is what the UI branches on.
#[derive(Debug, thiserror::Error)]
pub enum ProjectSyncError {
    #[error("{PUBLIC_REFUSED}")]
    Public(String),
    #[error("You cannot write to {0}. pard needs to write there to keep your projects.")]
    NotWritable(String),
    #[error("{0} does not exist, or your GitHub account cannot see it.")]
    NotFound(String),
    #[error(transparent)]
    Github(#[from] crate::github::GithubError),
    #[error("pard could not store the setting: {0}")]
    Storage(#[from] DbError),
}

impl From<crate::ViewerError> for ProjectSyncError {
    fn from(error: crate::ViewerError) -> Self {
        match error {
            crate::ViewerError::Github(error) => ProjectSyncError::Github(error),
            crate::ViewerError::Db(error) => ProjectSyncError::Storage(error),
        }
    }
}

impl ProjectSyncError {
    /// A stable name for the reason, for the UI to branch on.
    pub fn code(&self) -> &'static str {
        match self {
            ProjectSyncError::Public(_) => "public-repository",
            ProjectSyncError::NotWritable(_) => "not-writable",
            ProjectSyncError::NotFound(_) => "not-found",
            ProjectSyncError::Github(_) => "github",
            ProjectSyncError::Storage(_) => "storage",
        }
    }
}
