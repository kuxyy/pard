//! The pard engine: domain model, SQLite, sync and the write queue, behind a small facade.
//!
//! The design is in `docs/adr/0008-engine-facade-and-replica.md`. Only the facade is public;
//! every other module is internal to the crate.

pub mod actions;
pub mod clock;
pub mod color_name;
mod db;
mod fonts;
pub mod github;
pub mod icon_name;
pub mod ids;
pub mod inbox;
mod local;
pub mod model;
pub mod pard_projects;
pub mod planning;
pub mod planning_copy;
pub mod project_sync;
pub mod prs;
pub mod releases;
mod replica;
pub mod saved_views;
mod send;
mod sync;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

pub use db::DbError;
pub use fonts::{system_fonts, system_fonts_in_dirs};
pub use local::appearance::{Appearance, DEFAULT_THEME_NAME, ThemeGenerator, UserTheme};
pub use local::sidebar::SidebarPreferences;
pub use planning::{NewIssuePlanning, PlanningChange};
pub use project_sync::{ProjectSync, ProjectSyncError, ProjectSyncStatus, SyncTarget};
pub use replica::{Changed, Created, Entity};
pub use send::{Action, ActionError, RefusedCreate};
pub use sync::{Attention, InitialPhase, InitialRead, InitialReadListener};

use clock::{Clock, Timestamp};
use github::{AvailablePage, Github, GithubError, Usage};
use model::{Comment, CommentWrite, Issue, RepoIssueOptions, RepoRef};
use rusqlite::OptionalExtension;
use sync::{Scheduler, Scope};

/// Where the engine keeps its files. One directory per account.
#[derive(Debug, Clone)]
pub struct Config {
    pub data_dir: PathBuf,
}

/// What the engine needs from outside (ADR-0008): GitHub and the time.
#[derive(Clone)]
pub struct Deps {
    pub github: Arc<dyn Github>,
    pub clock: Arc<dyn Clock>,
}

/// What the user chose to sync. Kept in `state.db`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    pub repos: Vec<RepoRef>,
}

impl Sources {
    /// A repository's issues, comments and links. Issues come first, so the list fills before the
    /// detail's comments.
    fn scopes(&self) -> Vec<Scope> {
        let repos = self.repos.iter();
        repos
            .clone()
            .map(|r| Scope::Issues(r.clone()))
            .chain(repos.clone().map(|r| Scope::Comments(r.clone())))
            // One batched read for what every chosen repository offers to plan with
            // (ADR-0012): 1 GraphQL point whatever the number of repositories.
            .chain((!self.repos.is_empty()).then(|| {
                let mut all = self.repos.clone();
                all.sort();
                all.dedup();
                Scope::Planning(all)
            }))
            // One batched read for the links of every chosen repository (Issue #31): GitHub
            // charges an aliased query by the issues it asks for, not by repository.
            .chain((!self.repos.is_empty()).then(|| {
                let mut all = self.repos.clone();
                all.sort();
                all.dedup();
                Scope::Links(all)
            }))
            .chain(repos.clone().map(|r| Scope::PullRequests(r.clone())))
            // One batched read for the head checks of every chosen repository (`nodes(ids:)` is
            // global by node id), like the account's notifications.
            .chain((!self.repos.is_empty()).then_some(Scope::PrChecks))
            .chain(repos.clone().map(|r| Scope::Releases(r.clone())))
            .chain(repos.clone().map(|r| Scope::Tags(r.clone())))
            .chain(repos.clone().map(|r| Scope::Milestones(r.clone())))
            .chain(repos.clone().map(|r| Scope::ActionsWorkflows(r.clone())))
            .chain(repos.map(|r| Scope::ActionsRuns(r.clone())))
            .chain((!self.repos.is_empty()).then_some(Scope::Notifications))
            .collect()
    }
}

/// How priority is drawn in the UI: a user preference kept in `state.db`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PriorityIcons {
    /// One to three lines; urgent is three exclamation marks.
    #[default]
    Lines,
    /// Signal bars; urgent turns them into exclamation marks.
    Bars,
}

impl PriorityIcons {
    fn as_str(self) -> &'static str {
        match self {
            PriorityIcons::Lines => "lines",
            PriorityIcons::Bars => "bars",
        }
    }

    /// An unknown value (from a newer build, say) falls back to the default.
    fn parse(value: &str) -> Self {
        match value {
            "bars" => PriorityIcons::Bars,
            _ => PriorityIcons::Lines,
        }
    }
}

/// The `preference` key of [`PriorityIcons`].
const PRIORITY_ICONS_KEY: &str = "priority_icons";

/// The `preference` key of the repository the last issue created in pard went to.
const LAST_ISSUE_REPO_KEY: &str = "last_issue_repo";

/// Errors from [`Engine::open`].
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("could not create the data directory {path}: {source}")]
    DataDir {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Db(#[from] DbError),
}

/// Errors from [`Engine::viewer`].
#[derive(Debug, thiserror::Error)]
pub enum ViewerError {
    #[error(transparent)]
    Github(#[from] GithubError),
    #[error(transparent)]
    Db(#[from] DbError),
}

/// A read that failed during [`Engine::advance`]. It is tried again at its next interval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// What was being read, for people: `issues of kuxyy/pard`.
    pub what: String,
    pub cause: FailureCause,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureCause {
    /// `Unauthorized` means the token must be refreshed or the user must sign in again.
    Github(GithubError),
    Storage(String),
}

/// What one [`Engine::advance`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advanced {
    /// When to call `advance` again, unless an action or a focus change comes first.
    pub next_wake: Timestamp,
    pub spent: Usage,
    pub changed: Changed,
    pub failed: Vec<Failure>,
}

/// What one [`Engine::serve_demands`] did: the on-demand reads that clicks asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Served {
    /// When to call it again: a rate limit held the reads that are still waiting.
    pub next_wake: Option<Timestamp>,
    pub spent: Usage,
    pub changed: Changed,
    pub failed: Vec<Failure>,
}

/// The workspace entities of the chosen sources, for the UI's in-memory store (ADR-0006), or
/// the part of them a [`Engine::fetch`] asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The chosen repositories' issues, with their links, in repository and number order.
    pub issues: Vec<Issue>,
    /// The comments of the chosen repositories' issues, by issue and then oldest first, with
    /// the comment writes not confirmed yet applied: a post shows at the end of its issue under
    /// the id the UI gave it.
    pub comments: Vec<Comment>,
    /// Where each comment written in pard and not settled stands, by comment id.
    pub comment_writes: BTreeMap<String, CommentWrite>,
    /// Projected Inbox rows (GitHub threads and derived M7/M9/M10 alerts), sorted newest first,
    /// then by key. Includes snoozed and muted rows with their `visibility` so the UI can expose
    /// hidden items for undo.
    pub inbox: Vec<inbox::InboxItem>,
    /// Releases (drafts and published) of the chosen repositories (M10).
    pub releases: Vec<releases::Release>,
    /// Git tags of the chosen repositories, resolved to commit OIDs (M10).
    pub tags: Vec<releases::Tag>,
    /// Milestones of the chosen repositories (M10).
    pub milestones: Vec<releases::RepoMilestone>,
    /// Actions workflows for the chosen repositories.
    pub actions_workflows: Vec<actions::Workflow>,
    /// Actions workflow runs for the chosen repositories (log text is never in `Snapshot`).
    pub actions_runs: Vec<actions::WorkflowRun>,
    /// Actions command acceptance statuses from `state.db`, separate from run state.
    pub actions_commands: Vec<actions::ActionsCommandStatus>,
    /// Typed run failure/stuck transitions for M8 Inbox.
    pub actions_transitions: Vec<actions::RunTransition>,
    /// Pull request summaries for the chosen repositories (including closed/merged by ID).
    pub pull_requests: Vec<prs::PullRequestSummary>,
    /// The pard projects (ADR-0013), in the user's order.
    pub pard_projects: Vec<pard_projects::PardProject>,
    /// What each chosen repository offers to plan with: statuses, priority and effort options
    /// (ADR-0012). Empty until the definitions are first read.
    pub planning: Vec<planning::RepoPlanning>,
    /// Whether the projects are kept in a private repository, and how that stands (ADR-0013).
    pub project_sync: ProjectSync,
    /// Saved views in `state.db`, in the user's order.
    pub saved_views: Vec<saved_views::SavedView>,
}

/// At most this many pages of repositories (100 each) are listed for the picker.
const AVAILABLE_MAX_PAGES: usize = 10;

/// How many runs' jobs the warm-up asks for in one cycle, and how soon the next cycle follows
/// while some wait.
const WARM_RUNS_PER_CYCLE: usize = 3;
const WARM_RUNS_GAP_MS: i64 = 2_000;

/// While another `advance` runs, a second call returns at once and asks to be called this much
/// later.
const BUSY_RETRY_MS: i64 = 1_000;

/// The engine facade (ADR-0008). `subscribe` arrives with the feature that needs it; until then
/// the app turns `Advanced::changed`, and what `execute` returns, into `changed { entity, ids }`
/// events itself ([`Changed::by_entity`]).
pub struct Engine {
    storage: db::Storage,
    github: Arc<dyn Github>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn ids::IdGenerator>,
    /// Held by `advance` for a whole cycle, network included. Nothing but `advance` waits for
    /// it: everything else goes through `shared` (architecture rule 10).
    scheduler: tokio::sync::Mutex<Scheduler>,
    shared: Arc<sync::shared::Shared>,
    /// The known agent logins, for the Inbox's classification of what `serve_demands` changed.
    agents: std::sync::Mutex<Vec<String>>,
    /// Whether the jobs of the latest runs are asked for in the background. Tests of the
    /// demand path alone turn it off.
    warm_up: bool,
    release_demands: sync::releases::ReleaseDemands,
    actions_demands: actions::sync::ActionsDemandHub,
    /// When the user last saved, deleted or reordered a pard project here: project sync sends
    /// about the settle time of project sync after it.
    project_changed_at: Arc<AtomicI64>,
    /// The Projects the planning copy read, kept in memory only (`planning_copy`).
    copy_reads: planning_copy::CopyReads,
}

impl Engine {
    /// Opens (or creates) `cache.db` and `state.db` in `cfg.data_dir`.
    ///
    /// `cache.db` is deleted and created again when its schema version differs from this build's.
    /// `state.db` is migrated; a `state.db` written by a newer build is refused.
    /// Write queue entries left halfway by a crash are finished or marked unknown
    /// (`replica::write_queue::recover`) before anything else runs.
    pub fn open(cfg: Config, deps: Deps) -> Result<Engine, OpenError> {
        std::fs::create_dir_all(&cfg.data_dir).map_err(|source| OpenError::DataDir {
            path: cfg.data_dir.clone(),
            source,
        })?;
        let storage = db::Storage::open(&cfg.data_dir)?;
        replica::write_queue::recover(&storage)?;
        // What changed is in the first snapshot; nothing listens yet.
        send::resume(&storage, None)?;
        let sources = load_sources(&storage.state)?;
        let mut scheduler =
            Scheduler::new(deps.github.clone(), deps.clock.clone(), sources.scopes());
        if let Ok(viewer) = local::viewer_login(&storage.state) {
            scheduler.set_viewer_login(viewer);
        }
        let project_changed_at = Arc::new(AtomicI64::new(0));
        scheduler.set_project_sync_signal(project_changed_at.clone());
        let shared = scheduler.shared();
        Ok(Engine {
            storage,
            github: deps.github,
            clock: deps.clock,
            ids: Arc::new(ids::SystemIds),
            scheduler: tokio::sync::Mutex::new(scheduler),
            shared,
            agents: std::sync::Mutex::new(Vec::new()),
            warm_up: true,
            release_demands: sync::releases::ReleaseDemands::default(),
            actions_demands: actions::sync::ActionsDemandHub::default(),
            project_changed_at,
            copy_reads: planning_copy::CopyReads::default(),
        })
    }

    /// Turns the background warm-up of details on (the default) or off: the PRs' and the runs'
    /// details read before they are opened (architecture rule 14). Off, a detail is read when it
    /// is opened: what a test of that cold read needs.
    pub fn with_warm_up(mut self, on: bool) -> Self {
        self.warm_up = on;
        self.scheduler.get_mut().set_warm_up(on);
        self
    }

    /// Replaces where the engine gets the ids it creates. Tests use it to know them in advance.
    pub fn with_ids(mut self, ids: Arc<dyn ids::IdGenerator>) -> Self {
        self.ids = ids;
        self
    }

    /// Saves a pard project (ADR-0013): a new one at the end of the order when the draft has no
    /// id, otherwise a replacement of that project. Nothing is stored when a rule refuses it,
    /// and `changed` is empty when the draft changes nothing.
    pub fn save_pard_project(
        &self,
        draft: pard_projects::PardProjectDraft,
    ) -> Result<pard_projects::Saved, pard_projects::PardProjectError> {
        let saved = pard_projects::save(&self.storage.state, self.clock.now(), &self.ids, draft)?;
        self.note_project_change(&saved.changed);
        Ok(saved)
    }

    /// Deletes a pard project. Its issues stay where they are.
    pub fn delete_pard_project(
        &self,
        id: &str,
    ) -> Result<Changed, pard_projects::PardProjectError> {
        let changed = pard_projects::delete(&self.storage.state, self.clock.now(), id.to_string())?;
        self.note_project_change(&changed);
        Ok(changed)
    }

    /// Sets the order of the pard projects. `ids` must name every project once.
    pub fn reorder_pard_projects(
        &self,
        ids: Vec<String>,
    ) -> Result<Changed, pard_projects::PardProjectError> {
        let changed = pard_projects::reorder(&self.storage.state, self.clock.now(), ids)?;
        self.note_project_change(&changed);
        Ok(changed)
    }

    /// Creates or updates a saved view in `state.db`.
    pub fn save_saved_view(
        &self,
        draft: saved_views::SavedViewDraft,
    ) -> Result<saved_views::Saved, saved_views::SavedViewError> {
        saved_views::save(&self.storage.state, self.clock.now(), &self.ids, draft)
    }

    /// Pins or unpins a saved view in the sidebar.
    pub fn set_saved_view_pinned(
        &self,
        id: &str,
        pinned: bool,
    ) -> Result<Changed, saved_views::SavedViewError> {
        saved_views::set_pinned(
            &self.storage.state,
            self.clock.now(),
            id.to_string(),
            pinned,
        )
    }

    /// Deletes a saved view.
    pub fn delete_saved_view(&self, id: &str) -> Result<Changed, saved_views::SavedViewError> {
        saved_views::delete(&self.storage.state, id.to_string())
    }

    /// Sidebar layout preferences: collapsible sections, hidden modules and collapsed projects.
    pub fn sidebar_preferences(&self) -> Result<SidebarPreferences, DbError> {
        local::sidebar::load(&self.storage.state)
    }

    /// Stores sidebar layout preferences in `state.db`.
    pub fn set_sidebar_preferences(&self, prefs: SidebarPreferences) -> Result<(), DbError> {
        local::sidebar::save(&self.storage.state, prefs)
    }

    /// Tells project sync the projects changed now, so it sends them once the changes settle.
    fn note_project_change(&self, changed: &Changed) {
        if !changed.pard_projects.is_empty() {
            self.project_changed_at
                .store(self.clock.now().0, Ordering::SeqCst);
        }
    }

    /// Turns on keeping the pard projects in a private repository (ADR-0013). It answers after
    /// GitHub did: it looks at the repository, and creates `pard-data` when asked to
    /// ([`SyncTarget::Create`]) and there is none. A public repository is refused, always; so is
    /// one the user cannot write to, or that does not exist. The projects are merged with the
    /// file by the next `advance`.
    pub async fn enable_project_sync(
        &self,
        target: SyncTarget,
    ) -> Result<Changed, ProjectSyncError> {
        let mut spent = github::Usage::NONE;
        let found = match target {
            SyncTarget::Existing(repo) => {
                project_sync::resolve_existing(self.github.as_ref(), repo, &mut spent).await
            }
            SyncTarget::Create => match self.viewer().await {
                Ok(login) => {
                    project_sync::resolve_create(self.github.as_ref(), &login, &mut spent).await
                }
                Err(error) => Err(error.into()),
            },
        };
        self.shared.spend(spent);
        let repo = found?;
        project_sync::store::enable(&self.storage.state, repo)?;
        self.shared.refresh_project_sync();
        Ok(Changed {
            project_sync: vec![project_sync::PROJECT_SYNC_ID.to_string()],
            ..Changed::default()
        })
    }

    /// Turns off keeping the projects in a repository. The projects stay on this computer and
    /// the file stays on GitHub. `changed` is empty when the sync was off.
    pub fn disable_project_sync(&self) -> Result<Changed, DbError> {
        let was_on = project_sync::store::disable(&self.storage.state)?;
        Ok(Changed {
            project_sync: if was_on {
                vec![project_sync::PROJECT_SYNC_ID.to_string()]
            } else {
                Vec::new()
            },
            ..Changed::default()
        })
    }

    pub fn sources(&self) -> Result<Sources, DbError> {
        load_sources(&self.storage.state)
    }

    /// Saves what to sync. A repository kept from before keeps its schedule; a new one is read at
    /// the next `advance`.
    pub async fn set_sources(&self, sources: Sources) -> Result<(), DbError> {
        save_sources(&self.storage.state, &sources)?;
        replica::planning::forget_unchosen(
            &self.storage.cache,
            sources.repos.iter().map(RepoRef::full_name).collect(),
        )?;
        self.shared.set_scopes(sources.scopes());
        Ok(())
    }

    /// How the UI draws priority; the default until the user picks one.
    pub fn priority_icons(&self) -> Result<PriorityIcons, DbError> {
        self.storage.state.call(|c| {
            let value: Option<String> = c
                .query_row(
                    "SELECT value FROM preference WHERE key = ?1",
                    [PRIORITY_ICONS_KEY],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(value.map_or_else(PriorityIcons::default, |v| PriorityIcons::parse(&v)))
        })
    }

    pub fn set_priority_icons(&self, icons: PriorityIcons) -> Result<(), DbError> {
        self.storage.state.call(move |c| {
            c.execute(
                "INSERT INTO preference (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [PRIORITY_ICONS_KEY, icons.as_str()],
            )
            .map(|_| ())
        })
    }

    /// Active theme, optional UI/mono font overrides and user themes, from `state.db` (ADR-0009).
    pub fn appearance(&self) -> Result<Appearance, DbError> {
        local::appearance::load(&self.storage.state)
    }

    /// Saves the active theme, optional UI/mono font overrides and user themes in `state.db`.
    pub fn set_appearance(&self, appearance: Appearance) -> Result<(), DbError> {
        local::appearance::save(&self.storage.state, appearance)
    }

    /// Takes a change the user made (ADR-0008 decision 1): never touches the network, returns
    /// once the write queue entry is in `state.db`, with what now shows something else. The
    /// Sender sends it at the next `advance`; the app wakes it.
    pub fn execute(&self, action: Action) -> Result<Changed, ActionError> {
        match action {
            Action::EditIssue {
                issue_id,
                title,
                body,
            } => send::propose_edit(&self.storage, &issue_id, title, body),
            Action::EditPr { pr_id, title, body } => {
                send::prs::propose_edit(&self.storage, pr_id, title, body)
            }
            Action::SetIssueState { issue_id, state } => {
                send::propose_state(&self.storage, &issue_id, state)
            }
            Action::DeleteIssue { issue_id } => {
                send::issue_delete::propose(&self.storage, &issue_id)
            }
            Action::SetIssuePlanning { issue_ids, change } => {
                send::planning::propose(&self.storage, issue_ids, change)
            }
            Action::ChangeIssueLabels {
                issue_ids,
                add,
                remove,
            } => send::propose_labels(&self.storage, issue_ids, add, remove),
            Action::ChangeIssueAssignees {
                issue_ids,
                add,
                remove,
            } => send::propose_assignees(&self.storage, issue_ids, add, remove),
            Action::CreateIssue {
                temporary_id,
                repo,
                title,
                body,
                planning,
                labels,
                replaces,
            } => {
                let picks = send::planning::resolve_picks(&self.storage, &repo, &planning, labels)?;
                let changed = send::propose_create(
                    &self.storage,
                    temporary_id,
                    repo.clone(),
                    title,
                    body,
                    picks,
                    replaces,
                )?;
                self.set_preference(LAST_ISSUE_REPO_KEY, &repo.full_name())?;
                Ok(changed)
            }
            Action::DiscardCreate { issue_id } => send::discard_create(&self.storage, &issue_id),
            Action::PostComment {
                issue_id,
                local_id,
                body,
            } => send::comments::propose(
                &self.storage,
                send::comments::CommentAction::Post {
                    issue_id,
                    local_id,
                    body,
                },
                self.clock.now(),
            ),
            Action::EditComment { comment_id, body } => send::comments::propose(
                &self.storage,
                send::comments::CommentAction::Edit { comment_id, body },
                self.clock.now(),
            ),
            Action::DeleteComment { comment_id } => send::comments::propose(
                &self.storage,
                send::comments::CommentAction::Delete { comment_id },
                self.clock.now(),
            ),
            Action::MarkInboxRead {
                key,
                observed_revision,
            } => inbox::propose_mark_read(&self.storage, key, observed_revision),
            Action::MarkInboxDone {
                key,
                observed_revision,
            } => inbox::propose_mark_done(&self.storage, key, observed_revision),
            Action::SnoozeInbox {
                state_key,
                until_ms,
            } => inbox::propose_snooze(&self.storage, state_key, until_ms, self.clock.now()),
            Action::UnsnoozeInbox { state_key } => {
                inbox::propose_unsnooze(&self.storage, state_key)
            }
            Action::MuteInbox { state_key } => inbox::propose_mute(&self.storage, state_key),
            Action::UnmuteInbox { state_key } => inbox::propose_unmute(&self.storage, state_key),
            Action::CreateReleaseDraft {
                temporary_id,
                repo,
                tag_name,
                target_commitish,
                name,
                body,
                prerelease,
            } => send::releases::propose_create_draft(
                &self.storage,
                temporary_id,
                repo,
                tag_name,
                target_commitish,
                name,
                body,
                prerelease,
                self.clock.now(),
            ),
            Action::EditReleaseDraft {
                release_id,
                tag_name,
                target_commitish,
                name,
                body,
                prerelease,
            } => send::releases::propose_edit_draft(
                &self.storage,
                release_id,
                tag_name,
                target_commitish,
                name,
                body,
                prerelease,
                self.clock.now(),
            ),
            Action::PublishRelease {
                release_id,
                reviewed_revision,
                expected_target_oid,
            } => send::releases::propose_publish(
                &self.storage,
                release_id,
                reviewed_revision,
                expected_target_oid,
            ),
            Action::DiscardReleaseDraft { repo, release_id } => {
                send::releases::discard_draft(&self.storage, &repo, &release_id)
            }
            Action::PostPrComment {
                pr_id,
                local_id,
                body,
            } => {
                let viewer =
                    local::viewer_login(&self.storage.state)?.ok_or(ActionError::ViewerUnknown)?;
                let changed = send::prs::propose_comment(
                    &self.storage,
                    pr_id.clone(),
                    local_id,
                    body,
                    viewer,
                    self.clock.now(),
                )?;
                // The draft stays until GitHub confirms the comment (`send::prs`): a refused
                // comment must not lose the text typed.
                Ok(changed)
            }
            Action::SubmitPrReview {
                pr_id,
                local_id,
                head_oid,
                event,
                body,
            } => {
                let viewer =
                    local::viewer_login(&self.storage.state)?.ok_or(ActionError::ViewerUnknown)?;
                send::prs::propose_review(
                    &self.storage,
                    send::prs::ReviewInput {
                        pr_id,
                        local_id,
                        head_oid,
                        event,
                        body,
                    },
                    viewer,
                    self.clock.now(),
                )
            }
            Action::SetPrDraft { pr_id, is_draft } => {
                send::prs::propose_draft(&self.storage, pr_id, is_draft)
            }
            Action::RetryFailedCheck {
                pr_id,
                head_oid,
                target,
            } => send::prs::propose_retry_check(&self.storage, pr_id, head_oid, target),
            Action::MergePr {
                pr_id,
                expected_head_oid,
                method,
            } => send::prs::propose_merge(&self.storage, pr_id, expected_head_oid, method),
            Action::DeletePrBranch {
                pr_id,
                head_repo,
                head_ref_id,
                head_ref_name,
                expected_head_oid,
            } => send::prs::propose_delete_branch(
                &self.storage,
                pr_id,
                head_repo,
                head_ref_id,
                head_ref_name,
                expected_head_oid,
            ),
            Action::RequestPrReviewer {
                pr_id,
                reviewer_login,
            } => send::prs::propose_request_reviewer(&self.storage, pr_id, reviewer_login),
        }
    }

    /// Registers an on-demand release comparison preview without touching the network.
    /// Fulfilled by the next [`Engine::advance`].
    pub fn request_release_comparison(
        &self,
        req: releases::ComparisonRequest,
    ) -> releases::ReleaseComparison {
        self.release_demands
            .request_comparison(&self.storage, req, self.clock.now().to_iso())
    }

    /// Reads the latest known release comparison preview for `key` from memory or `cache.db`.
    pub fn release_comparison(
        &self,
        key: &releases::ComparisonKey,
    ) -> Option<releases::ReleaseComparison> {
        self.release_demands.get_comparison(&self.storage, key)
    }

    /// Registers an on-demand generate-notes request without touching the network.
    /// Fulfilled by the next [`Engine::advance`]; supersedes any earlier selection.
    pub fn request_release_notes(
        &self,
        req: releases::NotesRequest,
    ) -> releases::ReleaseNotesState {
        self.release_demands.request_notes(req)
    }

    /// Cancels or supersedes an active generate-notes request (discarding any late response).
    pub fn cancel_release_notes(&self, next_request_id: Option<String>) {
        self.release_demands.cancel_notes(next_request_id);
    }

    /// Reads the latest generate-notes state, if any.
    pub fn release_notes(&self) -> Option<releases::ReleaseNotesState> {
        self.release_demands.notes_state()
    }

    /// Loads an unsent local release draft from `state.db`.
    pub fn local_release_draft(
        &self,
        repo: &RepoRef,
        draft_id: &str,
    ) -> Result<Option<releases::LocalReleaseDraft>, DbError> {
        send::releases::load_local_draft(&self.storage.state, repo, draft_id)
    }

    /// Every local release draft of `repo`, the last one typed in first: new drafts not sent to
    /// GitHub, and text typed over a release that GitHub does not have yet.
    pub fn local_release_drafts(
        &self,
        repo: &RepoRef,
    ) -> Result<Vec<releases::LocalReleaseDraft>, DbError> {
        send::releases::load_local_drafts(&self.storage.state, repo)
    }

    /// Saves an unsent local release draft in `state.db` across restart or refusal.
    pub fn save_local_release_draft(
        &self,
        draft: releases::LocalReleaseDraft,
    ) -> Result<(), DbError> {
        send::releases::save_local_draft(&self.storage.state, draft, self.clock.now())
    }

    /// A new issue GitHub refused, as it was made, for the new-issue form; `None` unless GitHub
    /// refused its create (decision log 2026-12-11, a refused create).
    pub fn refused_create(&self, issue_id: &str) -> Result<Option<RefusedCreate>, DbError> {
        send::refused_create(&self.storage, issue_id)
    }

    /// The repository the last issue created in pard went to, if any.
    pub fn last_issue_repo(&self) -> Result<Option<RepoRef>, DbError> {
        Ok(self.preference(LAST_ISSUE_REPO_KEY)?.and_then(|full| {
            let (owner, name) = full.split_once('/')?;
            Some(RepoRef::new(owner, name))
        }))
    }

    fn preference(&self, key: &'static str) -> Result<Option<String>, DbError> {
        self.storage.state.call(move |c| {
            c.query_row("SELECT value FROM preference WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
        })
    }

    fn set_preference(&self, key: &'static str, value: &str) -> Result<(), DbError> {
        let value = value.to_string();
        self.storage.state.call(move |c| {
            c.execute(
                "INSERT INTO preference (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                (key, value),
            )
            .map(|_| ())
        })
    }

    /// The signed-in user's login: kept in `state.db` once learned, asked of GitHub (1 point,
    /// counted in the Budget) the first time. Writing comments needs it: a post shows it as the
    /// author, and only the viewer's own comments can be edited or deleted.
    pub async fn viewer(&self) -> Result<String, ViewerError> {
        if let Some(login) = local::viewer_login(&self.storage.state)? {
            return Ok(login);
        }
        let viewer = self.github.viewer().await?;
        self.shared.spend(viewer.usage);
        self.shared.set_viewer_login(viewer.value.login.clone());
        local::save_viewer_login(&self.storage.state, viewer.value.login.clone())?;
        Ok(viewer.value.login)
    }

    /// The text in the comment box of the issue `issue_id` (its `node_id`), kept across closing
    /// the detail and restarting; empty when there is none.
    pub fn comment_draft(&self, issue_id: &str) -> Result<String, DbError> {
        local::draft::load(&self.storage.state, local::draft::comment_key(issue_id))
    }

    /// Keeps the text of an issue's comment box; a blank one removes the draft.
    pub fn set_comment_draft(&self, issue_id: &str, body: String) -> Result<(), DbError> {
        local::draft::save(
            &self.storage.state,
            local::draft::comment_key(issue_id),
            body,
        )
    }

    /// Sets the known agent logins used for PR author classification and head-check targeting.
    pub async fn set_known_agents(&self, agents: Vec<String>) {
        *self
            .agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = agents.clone();
        self.shared.set_known_agents(agents);
    }

    /// Makes the free `304`-probed reads due at once, for the user's "Sync now" (Issue #33).
    /// Nothing is read here: the next `advance` reads them, still behind every rate-limit hold.
    pub async fn refresh_now(&self) {
        self.shared.refresh_now();
    }

    /// Sets the currently visible PR IDs so head checks refresh on the short interval.
    pub async fn set_visible_prs(&self, pr_ids: Vec<String>) {
        self.shared.set_visible_prs(pr_ids);
    }

    /// Queues one collection's page after `cursor` ("read more"); the read runs in
    /// [`Engine::serve_demands`], at once and not behind a cycle of `advance`.
    pub async fn request_pr_detail(
        &self,
        pr_id: String,
        collection: prs::PrDetailCollection,
        cursor: Option<String>,
    ) -> Result<(), DbError> {
        let head_oid = self.head_oid_of(&pr_id)?;
        self.shared
            .request_pr(sync::shared::PrWork::One(prs::PrDetailDemand {
                pr_id,
                collection,
                cursor,
                expected_head_oid: head_oid,
            }));
        Ok(())
    }

    /// Queues the whole detail of a PR (every collection's first page, one GraphQL query),
    /// unless it is already fresh: read at the PR's current `updated_at`. `force` asks anyway.
    pub async fn request_pr_detail_all(&self, pr_id: String, force: bool) -> Result<(), DbError> {
        if !force
            && replica::prs::read_pr_detail(&self.storage.cache_reader, &pr_id)?
                .is_some_and(|d| d.fresh)
        {
            return Ok(());
        }
        let head_oid = self.head_oid_of(&pr_id)?;
        self.shared
            .request_pr(sync::shared::PrWork::All { pr_id, head_oid });
        Ok(())
    }

    fn head_oid_of(&self, pr_id: &str) -> Result<String, DbError> {
        Ok(replica::prs::read_pull_requests_by_ids(
            &self.storage.cache_reader,
            std::slice::from_ref(&pr_id.to_string()),
        )?
        .into_iter()
        .next()
        .map(|p| p.head_oid)
        .unwrap_or_default())
    }

    /// Reads one PR's full detail from `cache.db` with pending write overlays and load states.
    /// Waits for no lock of the scheduler and makes no request.
    pub async fn pr_detail(&self, pr_id: &str) -> Result<Option<prs::PullRequestDetail>, DbError> {
        let Some(mut detail) = replica::prs::read_pr_detail(&self.storage.cache_reader, pr_id)?
        else {
            return Ok(None);
        };
        replica::prs::apply_detail_overlays(&self.storage.state, &mut detail)?;
        detail.load_states = self.shared.pr_load_states(pr_id);
        Ok(Some(detail))
    }

    /// Returns check contexts for a specific `(repo, head_oid)` from `cache.db`.
    pub fn pr_checks(
        &self,
        repo: &RepoRef,
        head_oid: &str,
    ) -> Result<Vec<prs::CheckContext>, DbError> {
        replica::prs::read_checks_for_head(&self.storage.cache_reader, repo, head_oid)
    }

    /// Returns typed M8 facts emitted by PR and check readers.
    pub fn pr_facts(&self) -> Result<Vec<prs::PrFact>, DbError> {
        replica::prs::read_pr_facts(&self.storage.cache_reader)
    }

    /// Draft text for a PR comment box, kept in `state.db`.
    pub fn pr_comment_draft(&self, pr_id: &str) -> Result<String, DbError> {
        local::draft::load(&self.storage.state, format!("pr_comment:{pr_id}"))
    }

    /// Saves draft text for a PR comment box; blank removes it.
    pub fn set_pr_comment_draft(&self, pr_id: &str, body: String) -> Result<(), DbError> {
        local::draft::save(&self.storage.state, format!("pr_comment:{pr_id}"), body)
    }

    /// Draft text for a PR review box, kept in `state.db`.
    pub fn pr_review_draft(&self, pr_id: &str) -> Result<String, DbError> {
        local::draft::load(&self.storage.state, format!("pr_review:{pr_id}"))
    }

    /// Saves draft text for a PR review box; blank removes it.
    pub fn set_pr_review_draft(&self, pr_id: &str, body: String) -> Result<(), DbError> {
        local::draft::save(&self.storage.state, format!("pr_review:{pr_id}"), body)
    }

    /// Sends the due writes, then runs every read that is due, and says when to call again
    /// (ADR-0008 decision 1). One runs at a time: a second call returns at once with no work.
    pub async fn advance(&self, attention: Attention) -> Advanced {
        let Ok(mut scheduler) = self.scheduler.try_lock() else {
            return Advanced {
                next_wake: Timestamp(self.clock.now().0 + BUSY_RETRY_MS),
                spent: Usage::NONE,
                changed: Changed::default(),
                failed: Vec::new(),
            };
        };
        scheduler.take_shared(&self.storage.cache);
        // Writes first: a change the user made goes out before a long read.
        let mut sent = scheduler.send(&self.storage).await;
        let mut advanced = scheduler.advance(&self.storage, attention).await;
        // The jobs of the latest runs are asked for apart: `serve_demands` reads them.
        if self.warm_up
            && let Ok(sources) = self.sources()
            && self.actions_demands.warm_runs(
                &self.storage,
                &sources.repos,
                sync::WARM_WINDOW,
                WARM_RUNS_PER_CYCLE,
            ) > 0
        {
            advanced.next_wake = advanced
                .next_wake
                .min(Timestamp(self.clock.now().0 + WARM_RUNS_GAP_MS));
        }
        // The pard projects, kept in the user's private repository when they asked for it.
        let synced = scheduler.project_sync(&self.storage, attention).await;
        advanced.spent = advanced.spent.plus(synced.spent);
        advanced.changed.extend(synced.changed);
        advanced.next_wake = synced
            .wake
            .map_or(advanced.next_wake, |wake| advanced.next_wake.min(wake));
        if !advanced.changed.tags.is_empty() {
            // A tag moved or changed: invalidate in-memory cached comparisons so stale previews
            // are never returned.
            self.release_demands.invalidate_comparisons();
        }
        if !advanced.changed.comments.is_empty() {
            // A lost post the read just brought is settled now, not at its lookup, so it
            // never shows twice; the writes held behind it may go at once.
            match send::comments::settle_read(&self.storage) {
                Ok(settled) if !settled.is_empty() => {
                    sent.changed.extend(settled);
                    sent.next_wake = Some(self.clock.now());
                }
                Ok(_) => {}
                Err(error) => sent.failed.push(sync::SyncError::Db(error)),
            }
        }
        advanced.spent = advanced.spent.plus(sent.spent);
        let mut changed = sent.changed;
        changed.extend(advanced.changed);
        // M10 → M8: release drafts seen by a read or confirmed by a write raise their Inbox alert;
        // a publication or deletion retires it.
        match inbox::store::apply_release_transitions(
            &self.storage.cache,
            &changed.release_transitions,
        ) {
            Ok(inbox_changed) => changed.extend(inbox_changed),
            Err(error) => sent.failed.push(sync::SyncError::Db(error)),
        }
        // M7 and M9 → M8: new PR facts, the changed PRs' check rollups and the changed run
        // transitions raise, refresh or retire their Inbox alerts.
        let audience = inbox::producers::Audience {
            viewer: local::viewer_login(&self.storage.state).ok().flatten(),
            agents: scheduler.known_agents().to_vec(),
        };
        match inbox::producers::apply(&self.storage, &changed, audience) {
            Ok(inbox_changed) => changed.extend(inbox_changed),
            Err(error) => sent.failed.push(sync::SyncError::Db(error)),
        }
        // Expire any snooze deadlines reached by the injected clock and clamp `next_wake` to the
        // earliest future snooze so hidden rows reappear on time.
        match inbox::store::expire_snoozes(&self.storage.state, self.clock.now()) {
            Ok((expired_keys, next_snooze)) => {
                if !expired_keys.is_empty()
                    && let Ok(row_keys) =
                        inbox::store::row_keys_for_state_keys(&self.storage, &expired_keys)
                {
                    changed.inbox.extend(row_keys);
                }
                if let Some(wake) = next_snooze {
                    advanced.next_wake = advanced.next_wake.min(wake);
                }
            }
            Err(error) => sent.failed.push(sync::SyncError::Db(error)),
        }
        changed.dedup();
        advanced.changed = changed;
        if let Some(wake) = sent.next_wake {
            advanced.next_wake = advanced.next_wake.min(wake);
        }
        let sending = sent.failed.into_iter().map(|error| Failure {
            what: "changes sent to GitHub".to_string(),
            cause: failure_cause(error),
        });
        let syncing = synced.failure.into_iter().map(|error| Failure {
            what: "projects kept in your private repository".to_string(),
            cause: failure_cause(error),
        });
        Advanced {
            next_wake: advanced.next_wake,
            spent: advanced.spent,
            changed: advanced.changed,
            failed: advanced
                .failed
                .into_iter()
                .map(|(scope, error)| Failure {
                    what: scope.describe(),
                    cause: failure_cause(error),
                })
                .chain(sending)
                .chain(syncing)
                .collect(),
        }
    }

    /// Hears how the initial read of each scope goes, during `advance` and only while some
    /// scope was never fully read: at the start, after each page and when a read ends. The
    /// counts come from the pages read anyway; no call is added.
    pub async fn on_initial_read(&self, listener: InitialReadListener) {
        self.shared.set_listener(listener);
    }

    /// Available labels and assignable users for each repository in `repos` (deduplicated,
    /// preserving order). Asked of GitHub once per repository per run (1 GraphQL point each,
    /// counted in the Budget) and cached in memory thereafter.
    pub async fn repo_options(
        &self,
        repos: &[RepoRef],
    ) -> Result<Vec<RepoIssueOptions>, GithubError> {
        let mut unique = Vec::with_capacity(repos.len());
        for repo in repos {
            if !unique.contains(repo) {
                unique.push(repo.clone());
            }
        }
        let mut options = Vec::with_capacity(unique.len());
        let mut spent = Usage::NONE;
        let mut result = Ok(());
        for repo in unique {
            match self.github.list_repo_options(repo).await {
                Ok(found) => {
                    spent = spent.plus(found.usage);
                    options.push(found.value);
                }
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
        }
        spent = spent.plus(self.github.take_unreported_usage());
        if spent != Usage::NONE {
            self.shared.spend(spent);
        }
        result.map(|()| options)
    }

    /// What the user can choose to sync, for the sources picker: repositories most recently
    /// pushed first (up to 1,000). Asked of GitHub each time; the spend counts against the
    /// Budget.
    pub async fn available(&self) -> Result<AvailablePage, GithubError> {
        let mut all = AvailablePage::default();
        let mut after = None;
        let mut spent = Usage::NONE;
        let mut result = Ok(());
        for _ in 0..AVAILABLE_MAX_PAGES {
            match self.github.list_available(after.take()).await {
                Ok(page) => {
                    spent = spent.plus(page.usage);
                    all.repos.extend(page.value.repos);
                    after = page.value.end_cursor;
                }
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
            if after.is_none() {
                break;
            }
        }
        self.shared.spend(spent);
        result.map(|()| all)
    }

    /// Everything the UI's store holds, read from `cache.db` for the chosen sources. Called once
    /// when the UI starts and again when the sources change; afterwards the UI applies `fetch`.
    pub fn snapshot(&self) -> Result<Snapshot, DbError> {
        self.read(None, None)
    }

    /// The entities a `changed { entity, ids }` named, as they are now. Issues for `Issues` and
    /// `Links`, comments for `Comments`. An id left out of the answer is no longer in the chosen sources: the UI drops
    /// it.
    pub fn fetch(&self, entity: Entity, ids: &[String]) -> Result<Snapshot, DbError> {
        match entity {
            // An issue's links come with the issue.
            Entity::Links => self.read(Some(ids), Some(Entity::Issues)),
            Entity::ReleaseComparisons | Entity::ReleaseNotes => Ok(Snapshot::default()),
            _ => self.read(Some(ids), Some(entity)),
        }
    }

    /// The part of the workspace `part` names, or all of it for `None`.
    fn read(&self, only: Option<&[String]>, part: Option<Entity>) -> Result<Snapshot, DbError> {
        let wants = |entity: Entity| part.is_none_or(|part| part == entity);
        let sources = self.sources()?;
        let repos: Vec<String> = sources.repos.iter().map(RepoRef::full_name).collect();
        // The queue before the cache: an entry confirmed in between is then in the cache, and
        // one proposed in between comes with its own `changed`.
        let pending = if wants(Entity::Issues)
            || wants(Entity::Comments)
            || wants(Entity::Releases)
            || wants(Entity::PullRequests)
        {
            replica::overlay::parse(&replica::write_queue::entries(&self.storage.state)?)
        } else {
            Vec::new()
        };
        let wanted = |id: &str| only.is_none_or(|only| only.iter().any(|o| o == id));
        // One transaction: issues, comments, releases, tags, milestones and planning are read
        // from the same moment of `cache.db`.
        let (mut snapshot, remote_releases) = self.storage.cache_reader.transaction(|c| {
            let remote_releases = if wants(Entity::Releases) {
                replica::releases::read_releases(c, &repos, only)?
            } else {
                Vec::new()
            };
            Ok((
                Snapshot {
                    issues: if wants(Entity::Issues) {
                        replica::read_issues(c, &repos, only)?
                    } else {
                        Vec::new()
                    },
                    comments: if wants(Entity::Comments) {
                        replica::read_comments(c, &repos, only)?
                    } else {
                        Vec::new()
                    },
                    comment_writes: BTreeMap::new(),
                    releases: Vec::new(),
                    tags: if wants(Entity::Tags) {
                        replica::releases::read_tags(c, &repos, only)?
                    } else {
                        Vec::new()
                    },
                    milestones: if wants(Entity::Milestones) {
                        replica::releases::read_milestones(c, &repos, only)?
                    } else {
                        Vec::new()
                    },
                    inbox: Vec::new(),
                    actions_workflows: Vec::new(),
                    actions_runs: Vec::new(),
                    actions_commands: Vec::new(),
                    actions_transitions: Vec::new(),
                    pull_requests: Vec::new(),
                    pard_projects: Vec::new(),
                    planning: if wants(Entity::Planning) {
                        replica::planning::read_all(c, &repos, only)?
                    } else {
                        Vec::new()
                    },
                    project_sync: ProjectSync::default(),
                    saved_views: Vec::new(),
                },
                remote_releases,
            ))
        })?;
        if wants(Entity::Releases) {
            snapshot.releases =
                replica::releases::apply_release_overlay(remote_releases, &repos, only, &pending);
        }
        if wants(Entity::Issues) {
            Self::overlay_issues(&mut snapshot.issues, &pending, &sources, &wanted);
        }
        if wants(Entity::Comments) {
            snapshot.comment_writes =
                replica::comment_overlay::apply(&mut snapshot.comments, &pending, only);
        }
        if wants(Entity::Inbox) {
            snapshot.inbox = inbox::store::read_inbox(&self.storage, self.clock.now(), only)?;
        }
        if wants(Entity::ActionsWorkflows) {
            snapshot.actions_workflows =
                actions::storage::read_workflows(&self.storage.cache_reader, &sources.repos)?
                    .into_iter()
                    .filter(|w| wanted(&format!("{}:{}", w.repo.full_name(), w.id)))
                    .collect();
        }
        if wants(Entity::ActionsRuns) {
            snapshot.actions_runs =
                actions::storage::read_runs(&self.storage.cache_reader, &sources.repos)?
                    .into_iter()
                    .filter(|r| wanted(&r.key()))
                    .collect();
        }
        if wants(Entity::ActionsCommands) {
            snapshot.actions_commands =
                actions::storage::read_command_statuses(&self.storage.state)?
                    .into_iter()
                    .filter(|c| wanted(&c.action_id.to_string()))
                    .collect();
        }
        if wants(Entity::ActionsTransitions) {
            snapshot.actions_transitions =
                actions::storage::read_run_transitions(&self.storage.cache_reader, &sources.repos)?
                    .into_iter()
                    .filter(|t| wanted(&t.key))
                    .collect();
        }
        if wants(Entity::PullRequests) {
            let mut prs = match only {
                Some(ids) => {
                    replica::prs::read_pull_requests_by_ids(&self.storage.cache_reader, ids)?
                }
                None => {
                    replica::prs::read_pull_requests(&self.storage.cache_reader, &sources.repos)?
                }
            };
            replica::prs::apply_pending_to_summaries(&pending, &mut prs);
            snapshot.pull_requests = prs;
        }
        if wants(Entity::PardProjects) {
            snapshot.pard_projects = pard_projects::list(&self.storage.state)?;
        }
        if wants(Entity::ProjectSync) {
            snapshot.project_sync = project_sync::view(&self.storage.state)?;
        }
        if wants(Entity::SavedViews) {
            snapshot.saved_views = saved_views::list(&self.storage.state)?;
        }
        Ok(snapshot)
    }

    // ---- Actions facade (milestone 9) ----

    /// Registers detail demand to load jobs for `(repo, run_id, attempt)` on the next `advance`.
    pub fn request_run_detail(&self, repo: RepoRef, run_id: u64, attempt: u32) -> u64 {
        self.actions_demands
            .request_run_detail(repo, run_id, attempt)
    }

    /// Registers demand to fetch a bounded plain-text log tail for a job on the next `advance`.
    pub fn request_log_tail(
        &self,
        repo: RepoRef,
        run_id: u64,
        attempt: u32,
        job_id: u64,
        byte_limit: u64,
    ) -> u64 {
        self.actions_demands
            .request_log_tail(repo, run_id, attempt, job_id, byte_limit)
    }

    /// Registers demand to resolve a workflow's `workflow_dispatch` input schema for `git_ref`
    /// on the next `advance`.
    pub fn request_dispatch_schema(&self, repo: RepoRef, workflow_id: u64, git_ref: String) -> u64 {
        self.actions_demands
            .request_dispatch_schema(repo, workflow_id, git_ref)
    }

    /// Reads the cached detail (run summary, attempt-scoped jobs, and optional in-memory log tail).
    pub fn run_detail(
        &self,
        repo: &RepoRef,
        run_id: u64,
        attempt: u32,
        log_job_id: Option<u64>,
    ) -> Result<actions::ActionsRunDetail, DbError> {
        self.actions_demands
            .read_run_detail(&self.storage, repo, run_id, attempt, log_job_id)
    }

    /// Reads the cached `workflow_dispatch` input schema and read phase for `(repo, workflow_id, git_ref)`.
    pub fn dispatch_schema(
        &self,
        repo: &RepoRef,
        workflow_id: u64,
        git_ref: &str,
    ) -> (actions::ReadPhase, Option<actions::WorkflowDispatchSchema>) {
        self.actions_demands
            .read_dispatch_schema(repo, workflow_id, git_ref)
    }

    /// Validates against the resolved schema for `req.git_ref` and queues a `workflow_dispatch`.
    /// Queues nothing on validation failure.
    pub fn dispatch_workflow(
        &self,
        req: actions::DispatchRequest,
    ) -> Result<(i64, Changed), ActionError> {
        let schema = self
            .actions_demands
            .cached_dispatch_schema(&req.repo, req.workflow_id, &req.git_ref)
            .ok_or_else(|| {
                ActionError::Invalid(format!(
                    "dispatch schema for workflow {} at '{}' has not been loaded yet",
                    req.workflow_id, req.git_ref
                ))
            })?;
        let (id, changed) = actions::send::propose_dispatch(
            &self.storage,
            self.clock.now(),
            req.repo,
            req.workflow_id,
            req.git_ref,
            req.inputs,
            &schema,
        )?;
        Ok((id.0, changed))
    }

    /// Validates and queues a re-run (`All` or `FailedJobs`) for a completed current attempt.
    pub fn rerun_workflow_run(
        &self,
        repo: RepoRef,
        run_id: u64,
        observed_attempt: u32,
        mode: actions::RerunMode,
    ) -> Result<(i64, Changed), ActionError> {
        let (id, changed) = actions::send::propose_rerun(
            &self.storage,
            self.clock.now(),
            repo,
            run_id,
            observed_attempt,
            mode,
        )?;
        Ok((id.0, changed))
    }

    /// Validates and queues a cancellation for an active current attempt.
    pub fn cancel_workflow_run(
        &self,
        repo: RepoRef,
        run_id: u64,
        observed_attempt: u32,
    ) -> Result<(i64, Changed), ActionError> {
        let (id, changed) = actions::send::propose_cancel(
            &self.storage,
            self.clock.now(),
            repo,
            run_id,
            observed_attempt,
        )?;
        Ok((id.0, changed))
    }

    /// Returns the isolated M7 integration adapter for job step lookup and failed-job retry.
    pub fn m7_actions_bridge(&self) -> actions::M7ActionsBridge<'_> {
        actions::M7ActionsBridge::new(&self.storage, self.clock.as_ref(), &self.actions_demands)
    }

    /// Adds to `issues` what the queue adds (ADR-0008 decision 2): issues created in pard and
    /// not confirmed, then applies the pending title, body and state changes, and leaves out
    /// the issues being deleted.
    fn overlay_issues(
        issues: &mut Vec<model::Issue>,
        pending: &[(replica::write_queue::Entry, send::Mutation)],
        sources: &Sources,
        wanted: &dyn Fn(&str) -> bool,
    ) {
        if pending.is_empty() {
            return;
        }
        issues.extend(
            replica::overlay::created_issues(pending)
                .into_iter()
                .filter(|issue| sources.repos.contains(&issue.repo) && wanted(&issue.node_id)),
        );
        replica::overlay::apply_issues(issues, pending);
        replica::overlay::hide_deleted(issues, pending);
    }

    /// Serves what clicks asked for: PR details (every collection in one query) and the Actions
    /// run, log and dispatch-schema reads. It never waits for `advance` and holds no engine
    /// lock across a request (architecture rule 10); at most [`DEMANDS_IN_FLIGHT`] PR reads
    /// run together, and every one is paced by the same Budget. The app calls it as soon as a
    /// demand arrives, and again at `next_wake` when a rate limit held some.
    pub async fn serve_demands(&self) -> Served {
        let acc = std::sync::Mutex::new(Served::default());
        let actions_worker = async {
            if !self.actions_demands.has_pending() {
                return;
            }
            let now = self.clock.now();
            let fulfilled = self
                .actions_demands
                .fulfill_pending(
                    self.github.as_ref(),
                    &self.storage,
                    now,
                    &self.shared.holds(now),
                )
                .await;
            self.shared.hold(&fulfilled.limited);
            // Counted even when nothing was spent: the rate-limit readings these reads brought
            // reach the Budget either way.
            self.shared.spend(fulfilled.usage);
            let mut acc = acc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            acc.spent = acc.spent.plus(fulfilled.usage);
            acc.changed.extend(fulfilled.changed);
            if let Some(wake) = fulfilled.wake {
                acc.next_wake = acc.next_wake.map_or(Some(wake), |w| Some(w.min(wake)));
            }
        };
        let releases_worker = async {
            if !self.release_demands.has_pending() {
                return;
            }
            let holds = self.shared.holds(self.clock.now());
            let fulfilled = self
                .release_demands
                .fulfill(
                    self.github.as_ref(),
                    &self.storage,
                    self.clock.as_ref(),
                    &holds,
                )
                .await;
            self.shared.hold(&fulfilled.limited);
            self.shared.spend(fulfilled.usage);
            let mut acc = acc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            acc.spent = acc.spent.plus(fulfilled.usage);
            acc.changed.extend(fulfilled.changed);
            if let Some(wake) = fulfilled.wake {
                acc.next_wake = acc.next_wake.map_or(Some(wake), |w| Some(w.min(wake)));
            }
        };
        // Two PR reads, the Actions reads and the release reads together: a click never queues
        // behind another.
        tokio::join!(
            self.serve_pr_demands(&acc),
            self.serve_pr_demands(&acc),
            actions_worker,
            releases_worker
        );
        let mut served = acc
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        served.changed.dedup();
        match inbox::store::apply_release_transitions(
            &self.storage.cache,
            &served.changed.release_transitions,
        ) {
            Ok(inbox_changed) => served.changed.extend(inbox_changed),
            Err(error) => served.failed.push(Failure {
                what: "alerts for the releases read".to_string(),
                cause: failure_cause(sync::SyncError::Db(error)),
            }),
        }
        // M7 and M9 → M8: what these reads changed raises, refreshes or retires Inbox alerts.
        let audience = inbox::producers::Audience {
            viewer: local::viewer_login(&self.storage.state).ok().flatten(),
            agents: self
                .agents
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        };
        match inbox::producers::apply(&self.storage, &served.changed, audience) {
            Ok(inbox_changed) => served.changed.extend(inbox_changed),
            Err(error) => served.failed.push(Failure {
                what: "alerts for what was read".to_string(),
                cause: failure_cause(sync::SyncError::Db(error)),
            }),
        }
        served.changed.dedup();
        served
    }

    /// Whether a demand waits for `serve_demands`: the app asks after each `advance`, so a
    /// demand queued by something other than a click is served too.
    pub fn has_pending_demands(&self) -> bool {
        self.shared.has_pending_prs()
            || self.actions_demands.has_pending()
            || self.release_demands.has_pending()
    }

    /// One of the workers that take PR detail reads off the queue until it is empty or a rate
    /// limit holds GraphQL.
    async fn serve_pr_demands(&self, acc: &std::sync::Mutex<Served>) {
        loop {
            let now = self.clock.now();
            if let Some(until) = self.shared.holds(now).of(&[github::RateResource::Graphql]) {
                if self.shared.has_pending_prs() {
                    let mut acc = acc
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    acc.next_wake = acc.next_wake.map_or(Some(until), |w| Some(w.min(until)));
                }
                break;
            }
            let Some(work) = self.shared.take_pr() else {
                break;
            };
            let served = sync::prs::serve_pr_work(
                self.github.as_ref(),
                &self.storage,
                &self.shared,
                now,
                &work,
            )
            .await;
            self.shared.spend(served.read.usage);
            let mut acc = acc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            acc.spent = acc.spent.plus(served.read.usage);
            acc.changed.extend(served.read.changed);
            if let Some((until, error)) = served.limited {
                let mut limited = sync::budget::Holds::default();
                limited.hold(github::RateResource::Graphql, until);
                self.shared.hold(&limited);
                self.shared.finish_pr(&work, true);
                acc.next_wake = acc.next_wake.map_or(Some(until), |w| Some(w.min(until)));
                acc.failed.push(Failure {
                    what: "pull request details".to_string(),
                    cause: failure_cause(sync::SyncError::Github(error)),
                });
                break;
            }
            self.shared.finish_pr(&work, false);
        }
    }

    /// `advance`, then `serve_demands`, as the app's two loops would in turn: for tests of reads
    /// that start from a demand and are read back in one `Advanced`.
    #[cfg(test)]
    pub(crate) async fn advance_and_serve(&self, attention: Attention) -> Advanced {
        let mut advanced = self.advance(attention).await;
        let served = self.serve_demands().await;
        advanced.spent = advanced.spent.plus(served.spent);
        advanced.changed.extend(served.changed);
        advanced.changed.dedup();
        advanced.failed.extend(served.failed);
        if let Some(wake) = served.next_wake {
            advanced.next_wake = advanced.next_wake.min(wake);
        }
        advanced
    }

    /// What was spent of each limit in the last hour, for Settings.
    pub async fn spent_last_hour(&self) -> Usage {
        self.shared.spent_last_hour()
    }
}

fn failure_cause(error: sync::SyncError) -> FailureCause {
    match error {
        sync::SyncError::Github(e) => FailureCause::Github(e),
        sync::SyncError::Db(e) => FailureCause::Storage(e.to_string()),
        sync::SyncError::Partial(partial) => failure_cause(partial.error),
    }
}

fn load_sources(state: &db::Writer) -> Result<Sources, DbError> {
    state.call(|c| {
        let mut statement = c.prepare("SELECT key FROM source ORDER BY kind, key")?;
        let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
        let mut sources = Sources::default();
        for row in rows {
            let key = row?;
            if let Some((owner, name)) = key.split_once('/') {
                sources.repos.push(RepoRef::new(owner, name));
            }
        }
        Ok(sources)
    })
}

/// Replaces the sources.
fn save_sources(state: &db::Writer, sources: &Sources) -> Result<(), DbError> {
    let repos: Vec<String> = sources.repos.iter().map(RepoRef::full_name).collect();
    state.call(move |c| {
        let tx = c.transaction()?;
        tx.execute("DELETE FROM source", [])?;
        for repo in &repos {
            tx.execute(
                "INSERT OR IGNORE INTO source (kind, key) VALUES ('repo', ?1)",
                [repo],
            )?;
        }
        tx.commit()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::github::FakeGithub;
    use crate::github::fake::scenario::{comment, issue, links};
    use replica::write_queue::{self, Response};

    const START: Timestamp = Timestamp(1_796_774_400_000); // 2026-12-09 00:00 UTC

    fn deps(github: &Arc<FakeGithub>) -> Deps {
        Deps {
            github: github.clone(),
            clock: Arc::new(FakeClock::at(START)),
        }
    }

    fn pard() -> RepoRef {
        RepoRef::new("kuxyy", "pard")
    }

    #[tokio::test]
    async fn advance_reads_the_chosen_sources_into_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        github.put_issue(issue(1, 0));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();

        let nothing = engine.advance(Attention::Focused).await;
        assert!(nothing.changed.is_empty(), "nothing chosen, nothing read");

        engine
            .set_sources(Sources {
                repos: vec![pard()],
            })
            .await
            .unwrap();
        let first = engine.advance(Attention::Focused).await;
        assert_eq!(first.failed, []);
        assert_eq!(first.changed.issues.len(), 1);
        assert_eq!(first.next_wake, Timestamp(START.0 + 25_000));
    }

    type Reports = Arc<std::sync::Mutex<Vec<Vec<InitialRead>>>>;

    /// Keeps every report the engine makes of the initial read.
    async fn listen(engine: &Engine) -> Reports {
        let reports: Reports = Arc::default();
        let kept = reports.clone();
        engine
            .on_initial_read(Arc::new(move |all: &[InitialRead]| {
                kept.lock().unwrap().push(all.to_vec());
            }))
            .await;
        reports
    }

    fn count(engine: &Engine, sql: &'static str) -> i64 {
        engine
            .storage
            .cache
            .call(move |c| c.query_row(sql, [], |r| r.get(0)))
            .unwrap()
    }

    #[tokio::test]
    async fn the_initial_read_reports_its_progress_page_by_page_until_done() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        for n in 1..=250 {
            github.put_issue(issue(n, 0));
        }
        github.put_links(&pard(), links(1, &[2, 3], &[4]));
        for id in 1..=120 {
            github.put_comment(comment(id, id % 7 + 1, 0));
        }
        let cfg = Config {
            data_dir: dir.path().to_path_buf(),
        };
        let clock = Arc::new(FakeClock::at(START));
        let shared = Deps {
            github: github.clone(),
            clock: clock.clone(),
        };
        let engine = Engine::open(cfg.clone(), shared.clone()).unwrap();
        engine
            .set_sources(Sources {
                repos: vec![pard()],
            })
            .await
            .unwrap();
        let reports = listen(&engine).await;

        let advanced = engine.advance(Attention::Focused).await;
        assert_eq!(advanced.failed, []);
        let reports = std::mem::take(&mut *reports.lock().unwrap());

        let what = |r: &[InitialRead]| r.iter().map(|i| i.what.clone()).collect::<Vec<_>>();
        assert_eq!(
            what(&reports[0]),
            [
                "issues of kuxyy/pard",
                "comments of kuxyy/pard",
                "links of kuxyy/pard",
                "pull requests of kuxyy/pard",
                "notifications"
            ]
        );
        assert!(
            reports[0].iter().all(|i| i.phase == InitialPhase::Waiting),
            "nothing was read before"
        );
        let rank = |phase: InitialPhase| match phase {
            InitialPhase::Waiting => 0,
            InitialPhase::Reading => 1,
            InitialPhase::Done => 2,
        };
        for pair in reports.windows(2) {
            for (before, after) in pair[0].iter().zip(&pair[1]) {
                assert!(
                    rank(before.phase) <= rank(after.phase),
                    "{before:?} -> {after:?}"
                );
                assert!(before.pages <= after.pages, "{before:?} -> {after:?}");
                assert!(before.items <= after.items, "{before:?} -> {after:?}");
            }
        }
        assert!(
            reports.iter().any(|r| r[0]
                == InitialRead {
                    what: "issues of kuxyy/pard".into(),
                    phase: InitialPhase::Reading,
                    pages: 1,
                    pages_total: Some(3),
                    items: 100,
                }),
            "the issues' total is known from the first page"
        );
        let last = reports.last().unwrap();
        let ended: Vec<_> = last
            .iter()
            .map(|i| (i.phase, i.pages, i.pages_total, i.items))
            .collect();
        assert_eq!(
            ended,
            [
                (InitialPhase::Done, 3, Some(3), 250),
                (InitialPhase::Done, 2, Some(2), 120),
                (InitialPhase::Done, 3, Some(3), 250),
                (InitialPhase::Done, 1, Some(1), 0),
                (InitialPhase::Done, 1, Some(1), 0),
            ]
        );
        assert_eq!(
            advanced.spent,
            // 5 pages (issues 3, comments 2), 1
            // notifications page, the first page of releases, tags and milestones (milestone
            // 10), the Actions reads (workflows, runs, in-progress runs, queued runs), which the
            // progress leaves out, and the PR probe and one PR list page (milestone 7). The
            // links read sizes its last page by the 50 open issues the cache still expects: 1
            // point (Issue #31), and the planning definitions of every chosen repository, 1
            // point in all (ADR-0012).
            Usage::rest(9 + 4 + 1).plus(Usage::graphql(2 * github::LINKS_PAGE_POINTS + 1 + 1 + 1)),
            "progress costs no call"
        );

        // The database matches the scenario.
        assert_eq!(count(&engine, "SELECT count(*) FROM issue"), 250);
        assert_eq!(
            count(
                &engine,
                "SELECT count(DISTINCT number) FROM issue WHERE repo = 'kuxyy/pard'"
            ),
            250
        );
        assert_eq!(count(&engine, "SELECT count(*) FROM issue_link"), 3);
        assert_eq!(count(&engine, "SELECT count(*) FROM comment"), 120);

        // Done is kept: no more reports, in this run or the next.
        let reports = listen(&engine).await;
        github.put_issue(issue(7, 30));
        clock.advance(60_000);
        let again = engine.advance(Attention::Focused).await;
        assert_eq!(again.changed.issues, ["I_7"]);
        assert!(reports.lock().unwrap().is_empty(), "done in this run");
        drop(engine);
        let reopened = Engine::open(cfg, shared).unwrap();
        let later = listen(&reopened).await;
        reopened.advance(Attention::Focused).await;
        assert!(later.lock().unwrap().is_empty(), "read in full before");
    }

    #[tokio::test]
    async fn a_failed_initial_read_goes_back_to_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        github.set_notifications_error(Some(GithubError::Network("offline".into())));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        engine
            .set_sources(Sources {
                repos: vec![pard()],
            })
            .await
            .unwrap();
        let reports = listen(&engine).await;
        engine.advance(Attention::Focused).await;
        let last = reports.lock().unwrap().last().cloned().unwrap();
        assert!(
            last.iter()
                .all(|i| i.phase == InitialPhase::Waiting && i.pages == 0),
            "{last:?}"
        );
    }

    #[tokio::test]
    async fn changing_sources_keeps_the_schedule_of_what_stays() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        github.put_issue(issue(1, 0));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        let only_pard = Sources {
            repos: vec![pard()],
        };
        engine.set_sources(only_pard.clone()).await.unwrap();
        engine.advance(Attention::Focused).await;
        let calls = github.calls().len();

        engine
            .set_sources(Sources {
                repos: vec![pard(), RepoRef::new("octo", "new")],
            })
            .await
            .unwrap();
        engine.advance(Attention::Focused).await;
        assert_eq!(
            github.count_calls_since(calls, |c| c == "list_issues"),
            1,
            "only the new repository is read; the one that stays is not due yet"
        );
    }

    #[tokio::test]
    async fn available_pages_through_the_repositories_and_counts_the_spend() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        for n in 0..5 {
            github.put_repo(RepoRef::new("octo", &format!("r{n}")));
        }
        github.set_available_page(2);
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();

        let available = engine.available().await.unwrap();
        assert_eq!(available.repos.len(), 5);
        assert_eq!(available.end_cursor, None);
        assert_eq!(engine.spent_last_hour().await, Usage::graphql(3));
    }

    #[tokio::test]
    async fn sources_are_kept_across_runs() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let cfg = Config {
            data_dir: dir.path().to_path_buf(),
        };
        let chosen = Sources {
            repos: vec![pard()],
        };
        {
            let engine = Engine::open(cfg.clone(), deps(&github)).unwrap();
            engine.set_sources(chosen.clone()).await.unwrap();
        }
        let engine = Engine::open(cfg, deps(&github)).unwrap();
        assert_eq!(engine.sources().unwrap(), chosen);
    }

    #[test]
    fn priority_icons_start_as_lines_and_are_kept_across_runs() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let cfg = Config {
            data_dir: dir.path().to_path_buf(),
        };
        {
            let engine = Engine::open(cfg.clone(), deps(&github)).unwrap();
            assert_eq!(engine.priority_icons().unwrap(), PriorityIcons::Lines);
            engine.set_priority_icons(PriorityIcons::Bars).unwrap();
        }
        let engine = Engine::open(cfg, deps(&github)).unwrap();
        assert_eq!(engine.priority_icons().unwrap(), PriorityIcons::Bars);
        engine.set_priority_icons(PriorityIcons::Lines).unwrap();
        assert_eq!(engine.priority_icons().unwrap(), PriorityIcons::Lines);
    }

    #[test]
    fn an_unknown_priority_icons_value_falls_back_to_lines() {
        assert_eq!(PriorityIcons::parse("bars"), PriorityIcons::Bars);
        assert_eq!(PriorityIcons::parse("dots"), PriorityIcons::Lines);
    }

    #[test]
    fn appearance_starts_with_defaults_and_survives_reopen_and_cache_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let cfg = Config {
            data_dir: dir.path().to_path_buf(),
        };
        let mut custom_colors = BTreeMap::new();
        custom_colors.insert("bg/app".into(), "#10141C".into());
        custom_colors.insert("text/primary".into(), "#BFBDB6".into());
        let saved = Appearance {
            theme: "Custom Night".into(),
            ui_font: Some("Inter".into()),
            mono_font: Some("JetBrains Mono".into()),
            themes: vec![UserTheme {
                name: "Custom Night".into(),
                kind: "dark".into(),
                colors: custom_colors,
                generator: None,
            }],
        };
        {
            let engine = Engine::open(cfg.clone(), deps(&github)).unwrap();
            assert_eq!(engine.appearance().unwrap(), Appearance::default());
            engine.set_appearance(saved.clone()).unwrap();
        }
        // Architecture rule 8: deleting `cache.db` must never lose `state.db` appearance settings.
        std::fs::remove_file(dir.path().join("cache.db")).unwrap();
        let engine = Engine::open(cfg, deps(&github)).unwrap();
        assert_eq!(engine.appearance().unwrap(), saved);
    }

    #[tokio::test]
    async fn a_failed_read_says_what_and_why() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        engine
            .set_sources(Sources {
                repos: vec![pard()],
            })
            .await
            .unwrap();
        let advanced = engine.advance(Attention::Focused).await;
        assert_eq!(
            advanced.failed.len(),
            4,
            "issues, comments, links and pull requests of an unknown repository"
        );
        assert_eq!(advanced.failed[0].what, "issues of kuxyy/pard");
        assert_eq!(
            advanced.failed[0].cause,
            FailureCause::Github(GithubError::NotFound("kuxyy/pard".into()))
        );
    }

    #[tokio::test]
    async fn a_second_advance_while_one_runs_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        github.put_issue(issue(1, 0));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        engine
            .set_sources(Sources {
                repos: vec![pard()],
            })
            .await
            .unwrap();
        let held = engine.scheduler.lock().await;
        let busy = engine.advance(Attention::Focused).await;
        drop(held);
        assert!(busy.changed.is_empty());
        assert_eq!(busy.next_wake, Timestamp(START.0 + BUSY_RETRY_MS));
        assert_eq!(github.calls().len(), 0, "nothing was read");
    }

    /// `kuxyy/pard` with issues 1 to 3 (1 has sub-issue 2 and is blocked by 3, 2 is closed and
    /// labeled).
    fn workspace(github: &FakeGithub) {
        github.put_issue(issue(1, 0));
        let mut two = issue(2, 1);
        two.state = model::IssueState::Closed;
        two.labels = vec![label("bug", "d73a4a"), label("ui", "")];
        two.assignees = vec![model::Assignee {
            login: "kuxyy".into(),
            avatar_url: "https://avatars.githubusercontent.com/u/1".into(),
        }];
        two.body = "Steps to reproduce".into();
        github.put_issue(two);
        github.put_issue(issue(3, 2));
        github.put_links(&pard(), links(1, &[2], &[3]));
    }

    fn label(name: &str, color: &str) -> model::Label {
        model::Label {
            name: name.into(),
            color: color.into(),
        }
    }

    fn chosen() -> Sources {
        Sources {
            repos: vec![pard()],
        }
    }

    fn ids(issues: &[Issue]) -> Vec<&str> {
        issues.iter().map(|i| i.node_id.as_str()).collect()
    }

    #[tokio::test]
    async fn the_snapshot_holds_the_chosen_sources_as_read() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        workspace(&github);
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        assert_eq!(
            engine.snapshot().unwrap(),
            Snapshot::default(),
            "nothing read"
        );

        engine.set_sources(chosen()).await.unwrap();
        assert_eq!(engine.advance(Attention::Focused).await.failed, []);
        let snapshot = engine.snapshot().unwrap();

        assert_eq!(ids(&snapshot.issues), ["I_1", "I_2", "I_3"]);
        assert_eq!(
            snapshot.issues[1],
            Issue {
                node_id: "I_2".into(),
                repo: pard(),
                number: 2,
                title: "Issue 2".into(),
                body: "Steps to reproduce".into(),
                state: model::IssueState::Closed,
                labels: vec![label("bug", "d73a4a"), label("ui", "")],
                assignees: vec![model::Assignee {
                    login: "kuxyy".into(),
                    avatar_url: "https://avatars.githubusercontent.com/u/1".into(),
                }],
                updated_at: "2026-12-09T00:01:00Z".into(),
                planning: Default::default(),
                sub_issues: vec![],
                blocked_by: vec![],
                write: None,
            }
        );
        assert_eq!(snapshot.issues[0].sub_issues, ["I_2"]);
        assert_eq!(snapshot.issues[0].blocked_by, ["I_3"]);

        // A source no longer chosen leaves the snapshot and every fetch, though its rows stay.
        engine
            .set_sources(Sources {
                repos: vec![RepoRef::new("octo", "other")],
            })
            .await
            .unwrap();
        assert_eq!(engine.snapshot().unwrap().issues, []);
        assert_eq!(
            engine.fetch(Entity::Issues, &["I_3".into()]).unwrap(),
            Snapshot::default()
        );
        engine.set_sources(Sources::default()).await.unwrap();
        assert_eq!(
            engine.fetch(Entity::Issues, &["I_1".into()]).unwrap(),
            Snapshot::default()
        );
    }

    #[tokio::test]
    async fn changed_names_exactly_what_moved_and_fetch_returns_it_as_it_is_now() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        workspace(&github);
        let clock = Arc::new(FakeClock::at(START));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            Deps {
                github: github.clone(),
                clock: clock.clone(),
            },
        )
        .unwrap();
        engine.set_sources(chosen()).await.unwrap();
        engine.advance(Attention::Focused).await;

        // Someone renames issue 2 on GitHub.
        let mut renamed = issue(2, 30);
        renamed.title = "Renamed".into();
        github.put_issue(renamed);
        clock.advance(60_000);
        let advanced = engine.advance(Attention::Focused).await;
        let named: Vec<(Entity, Vec<String>)> = advanced
            .changed
            .by_entity()
            .map(|(e, ids)| (e, ids.to_vec()))
            .collect();
        assert_eq!(named, [(Entity::Issues, vec!["I_2".to_string()])]);
        let fetched = engine.fetch(Entity::Issues, &named[0].1).unwrap();
        assert_eq!(ids(&fetched.issues), ["I_2"]);
        assert_eq!(fetched.issues[0].title, "Renamed");

        // Then links issue 3 under issue 1, past the links' interval.
        github.put_links(&pard(), links(1, &[2, 3], &[]));
        clock.advance(11 * 60_000);
        let advanced = engine.advance(Attention::Focused).await;
        let named: Vec<(Entity, Vec<String>)> = advanced
            .changed
            .by_entity()
            .map(|(e, ids)| (e, ids.to_vec()))
            .collect();
        assert_eq!(named, [(Entity::Links, vec!["I_1".to_string()])]);
        let linked = engine.fetch(Entity::Links, &named[0].1).unwrap();
        assert_eq!(ids(&linked.issues), ["I_1"]);
        assert_eq!(linked.issues[0].sub_issues, ["I_2", "I_3"]);
        assert_eq!(linked.issues[0].blocked_by, Vec::<String>::new());

        // An id the cache does not have is left out.
        assert_eq!(
            engine.fetch(Entity::Issues, &["I_404".into()]).unwrap(),
            Snapshot::default()
        );
    }

    #[tokio::test]
    async fn comments_reach_the_snapshot_and_an_edit_comes_back_as_its_own_entity() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        workspace(&github);
        // Written out of order: the snapshot gives them by issue, then oldest first.
        github.put_comment(comment(3, 1, 20));
        github.put_comment(comment(1, 2, 5));
        github.put_comment(comment(2, 1, 10));
        let clock = Arc::new(FakeClock::at(START));
        let engine = open_at(dir.path(), &github, &clock);
        engine.set_sources(chosen()).await.unwrap();

        let first = engine.advance(Attention::Focused).await;
        assert_eq!(first.failed, []);
        assert_eq!(first.changed.comments.len(), 3);
        let snapshot = engine.snapshot().unwrap();
        let order: Vec<(u64, &str)> = snapshot
            .comments
            .iter()
            .map(|c| (c.issue_number, c.node_id.as_str()))
            .collect();
        assert_eq!(order, [(1, "IC_2"), (1, "IC_3"), (2, "IC_1")]);
        assert_eq!(snapshot.comments[0], comment(2, 1, 10));

        // Someone edits a comment on GitHub: one event, for that comment only.
        let mut edited = comment(2, 1, 10);
        edited.body = "Edited".into();
        edited.updated_at = crate::github::fake::scenario::at(40);
        github.put_comment(edited);
        clock.advance(60_000);
        let advanced = engine.advance(Attention::Focused).await;
        let named: Vec<(Entity, Vec<String>)> = advanced
            .changed
            .by_entity()
            .map(|(e, ids)| (e, ids.to_vec()))
            .collect();
        assert_eq!(named, [(Entity::Comments, vec!["IC_2".to_string()])]);
        let fetched = engine.fetch(Entity::Comments, &named[0].1).unwrap();
        assert_eq!(fetched.issues, [], "only what was asked");
        assert_eq!(fetched.comments.len(), 1);
        assert_eq!(fetched.comments[0].body, "Edited");
        assert_eq!(
            engine.snapshot().unwrap().comments.len(),
            3,
            "replaced, not added"
        );
        assert_eq!(
            engine.fetch(Entity::Comments, &["IC_404".into()]).unwrap(),
            Snapshot::default()
        );

        // A repository no longer chosen takes its comments out of the snapshot and every fetch.
        engine.set_sources(Sources { repos: vec![] }).await.unwrap();
        assert_eq!(engine.snapshot().unwrap().comments, []);
        assert_eq!(
            engine.fetch(Entity::Comments, &["IC_2".into()]).unwrap(),
            Snapshot::default()
        );
    }

    fn open_at(dir: &std::path::Path, github: &Arc<FakeGithub>, clock: &Arc<FakeClock>) -> Engine {
        Engine::open(
            Config {
                data_dir: dir.to_path_buf(),
            },
            Deps {
                github: github.clone(),
                clock: clock.clone(),
            },
        )
        .unwrap()
    }

    /// ADR-0006: the initial load must fit in 1 s with 2,000 issues (and 6,000 comments). Prints
    /// the time; run with
    /// `cargo test -p engine --release snapshot_of_2000 -- --nocapture` for the real number.
    #[tokio::test]
    async fn the_snapshot_of_2000_issues_reads_well_under_a_second() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        github.set_notifications_error(Some(GithubError::Network("offline".into())));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        engine.set_sources(chosen()).await.unwrap();
        let body =
            "A paragraph of an issue body, about eighty characters long, repeated. ".repeat(14);
        let issues = (1..=2_000)
            .map(|n| {
                let mut i = issue(n, 0);
                i.body.clone_from(&body);
                i.labels = vec![label("bug", "d73a4a"), label("agent", "0e8a16")];
                i
            })
            .collect();
        replica::apply_issues(&engine.storage.cache, issues).unwrap();
        let links = (1..=500)
            .map(|n| links(n, &[n + 500], &[n + 1_000]))
            .collect();
        replica::apply_links(&engine.storage.cache, links).unwrap();
        let comments = (1..=6_000)
            .map(|id| {
                let mut c = comment(id, id % 2_000 + 1, 0);
                c.body =
                    "A comment of about two hundred characters, as agents write them. ".repeat(3);
                c
            })
            .collect();
        replica::apply_comments(&engine.storage.cache, comments).unwrap();

        #[expect(
            clippy::disallowed_methods,
            reason = "measures real elapsed time; the engine's Clock is simulated"
        )]
        let started = std::time::Instant::now();
        let snapshot = engine.snapshot().unwrap();
        let elapsed = started.elapsed();
        assert_eq!(snapshot.issues.len(), 2_000);
        assert_eq!(snapshot.issues[0].sub_issues, ["I_501"]);
        assert_eq!(snapshot.comments.len(), 6_000);
        println!("snapshot of 2,000 issues and 6,000 comments: {elapsed:?}");
        assert!(elapsed.as_millis() < 1_000, "{elapsed:?}");
    }

    #[test]
    fn open_finishes_a_confirmation_left_halfway() {
        let dir = tempfile::tempdir().unwrap();
        {
            let storage = db::Storage::open(dir.path()).unwrap();
            let id = write_queue::enqueue(&storage.state, "set title".into()).unwrap();
            write_queue::take_next(&storage.state, START).unwrap();
            let response = Response::Issue(crate::github::fake::scenario::issue(1, 0));
            write_queue::mark_confirmed(&storage.state, id, response).unwrap();
        }

        let github = Arc::new(FakeGithub::signed_in("octo"));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();

        let left: i64 = engine
            .storage
            .state
            .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(left, 0);
    }

    fn remote_pr(number: u64, author: &str) -> crate::prs::RemotePullRequest {
        use crate::prs::{
            CheckRollupState, MergeEligibility, MergeMethod, PrAuthor, PrState, ReviewDecision,
        };
        crate::prs::RemotePullRequest {
            node_id: format!("PR_{number}"),
            repo: pard(),
            repo_id: "R_pard".into(),
            number,
            title: format!("PR #{number}"),
            body: String::new(),
            author: PrAuthor {
                login: author.into(),
                avatar_url: String::new(),
                is_bot: false,
            },
            labels: Vec::new(),
            state: PrState::Open,
            is_draft: false,
            head_oid: format!("sha_{number}"),
            head_ref_name: format!("feat/{number}"),
            head_ref_id: Some(format!("REF_{number}")),
            head_repo: Some(pard()),
            head_repo_id: Some("R_pard".into()),
            base_ref_name: "main".into(),
            is_head_default_branch: false,
            head_branch_deleted: false,
            default_merge_method: MergeMethod::Squash,
            review_decision: ReviewDecision::None,
            requested_reviewers: Vec::new(),
            check_rollup: CheckRollupState::Success,
            merge_eligibility: MergeEligibility::Mergeable,
            closing_issue_ids: Vec::new(),
            url: format!("https://github.com/kuxyy/pard/pull/{number}"),
            created_at: "2026-12-09T00:00:00Z".into(),
            updated_at: "2026-12-09T00:00:00Z".into(),
            merged_at: None,
            closed_at: None,
        }
    }

    /// An engine that has read `prs` from `kuxyy/pard`, signed in as `kuxyy`.
    async fn engine_with_prs(
        dir: &std::path::Path,
        github: &Arc<FakeGithub>,
        prs: Vec<crate::prs::RemotePullRequest>,
    ) -> Engine {
        github.put_repo(pard());
        for pr in prs {
            github.put_pr(pr);
        }
        let engine = Engine::open(
            Config {
                data_dir: dir.to_path_buf(),
            },
            deps(github),
        )
        .unwrap();
        engine.viewer().await.unwrap();
        engine
            .set_sources(Sources {
                repos: vec![pard()],
            })
            .await
            .unwrap();
        engine.advance(Attention::Focused).await;
        engine
    }

    /// The rule of `Engine::read`: the queue before the cache, read once. A second read, after
    /// the cache, could show a write confirmed in between as still pending, or its old value.
    #[tokio::test]
    async fn a_read_reads_the_write_queue_once_for_all_its_overlays_and_still_overlays_the_prs() {
        use replica::write_queue::QUEUE_READS;
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("kuxyy"));
        let engine = engine_with_prs(dir.path(), &github, vec![remote_pr(9, "alice")]).await;
        engine
            .execute(Action::SetPrDraft {
                pr_id: "PR_9".into(),
                is_draft: true,
            })
            .unwrap();

        let reads = || QUEUE_READS.with(std::cell::Cell::get);
        let before = reads();
        let snapshot = engine.snapshot().unwrap();
        // `Engine::read` once, and the Inbox's own read of its thread writes: the pull request
        // overlay adds none.
        assert_eq!(
            reads() - before,
            2,
            "a snapshot reads the queue once for its overlays"
        );
        assert!(
            snapshot.pull_requests[0].is_draft,
            "the pending toggle shows"
        );
        assert_eq!(
            snapshot.pull_requests[0].write,
            Some(crate::model::ItemWrite::Pending)
        );

        let before = reads();
        let fetched = engine
            .fetch(Entity::PullRequests, &["PR_9".to_string()])
            .unwrap();
        assert_eq!(
            reads() - before,
            1,
            "a fetch of pull requests reads it once"
        );
        assert!(fetched.pull_requests[0].is_draft);
    }

    #[tokio::test]
    async fn a_refused_pr_comment_keeps_its_draft() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("kuxyy"));
        let engine = engine_with_prs(dir.path(), &github, vec![remote_pr(9, "alice")]).await;
        engine
            .set_pr_comment_draft("PR_9", "Please rebase".into())
            .unwrap();

        github.fail_next_writes(vec![GithubError::Unexpected("refused".into())]);
        engine
            .execute(Action::PostPrComment {
                pr_id: "PR_9".into(),
                local_id: "pending:pr-comment-9".into(),
                body: "Please rebase".into(),
            })
            .unwrap();
        assert_eq!(
            engine.pr_comment_draft("PR_9").unwrap(),
            "Please rebase",
            "queued is not confirmed: the draft stays"
        );
        engine.advance(Attention::Focused).await;
        assert_eq!(
            engine.pr_comment_draft("PR_9").unwrap(),
            "Please rebase",
            "a refused comment keeps the text typed"
        );
    }

    #[tokio::test]
    async fn a_review_or_a_merge_left_sending_by_a_crash_is_never_sent_again() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("kuxyy"));
        {
            let engine = engine_with_prs(
                dir.path(),
                &github,
                vec![remote_pr(11, "alice"), remote_pr(12, "kuxyy")],
            )
            .await;
            engine
                .execute(Action::SubmitPrReview {
                    pr_id: "PR_11".into(),
                    local_id: "pending:review-11".into(),
                    head_oid: "sha_11".into(),
                    event: crate::prs::ReviewEvent::Approve,
                    body: "Looks good".into(),
                })
                .unwrap();
            engine
                .execute(Action::MergePr {
                    pr_id: "PR_12".into(),
                    expected_head_oid: "sha_12".into(),
                    method: None,
                })
                .unwrap();
            // The app stops while both are `sending`: GitHub may have them.
            engine
                .storage
                .state
                .call(|c| {
                    c.execute(
                        "UPDATE write_queue SET state = 'sending' WHERE state = 'pending'",
                        [],
                    )
                })
                .unwrap();
        }

        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        let before = github.calls_len();
        let report = engine.advance(Attention::Focused).await;
        for _ in 0..2 {
            engine.advance(Attention::Focused).await;
        }
        assert_eq!(
            github.count_calls_since(before, |c| c == "submit_pr_review" || c == "merge_pr"),
            0,
            "never sent again"
        );
        for pr in ["PR_11", "PR_12"] {
            assert!(
                report.changed.pull_requests.contains(&pr.to_string()),
                "{pr} shows its unknown outcome"
            );
        }
        let entries = write_queue::entries(&engine.storage.state).unwrap();
        assert_eq!(entries.len(), 2);
        for entry in entries {
            assert_eq!(entry.state, write_queue::EntryState::Rejected);
            assert_eq!(entry.error.as_deref(), Some(send::LOST_PR_WRITE_REASON));
        }
    }
}
