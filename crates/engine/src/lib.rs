//! The pard engine: domain model, SQLite, sync and the write queue, behind a small facade.
//!
//! The design is in `docs/adr/0008-engine-facade-and-replica.md`. Only the facade is public;
//! every other module is internal to the crate.

pub mod actions;
mod auto_add;
pub mod clock;
mod db;
mod fonts;
pub mod github;
pub mod ids;
pub mod inbox;
mod local;
mod mapping;
pub mod model;
pub mod pard_projects;
pub mod planning;
pub mod planning_copy;
pub mod project_sync;
pub mod prs;
pub mod releases;
mod replica;
mod send;
mod sync;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

pub use db::DbError;
pub use fonts::{system_fonts, system_fonts_in_dirs};
pub use local::appearance::{Appearance, DEFAULT_THEME_NAME, ThemeGenerator, UserTheme};
pub use planning::{NewIssuePlanning, PlanningChange};
pub use project_sync::{ProjectSync, ProjectSyncError, ProjectSyncStatus, SyncTarget};
pub use replica::{Changed, Created, Entity};
pub use send::projects::{MissingField, ProjectCreated};
pub use send::{Action, ActionError, FieldRole, NewIssueProject, RefusedCreate};
pub use sync::{Attention, InitialPhase, InitialRead, InitialReadListener};

use clock::{Clock, Timestamp};
use github::{AvailablePage, Github, GithubError, Usage};
use model::{
    Comment, CommentWrite, Issue, ProjectInfo, ProjectItem, ProjectMapping, RepoIssueOptions,
    RepoRef,
};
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
    /// Projects by `node_id`.
    pub projects: Vec<String>,
}

impl Sources {
    /// A repository's issues, comments and links, and a Project's items. Issues and items come
    /// first, so the list fills before the detail's comments.
    fn scopes(&self) -> Vec<Scope> {
        let repos = self.repos.iter();
        let has_any = !self.repos.is_empty() || !self.projects.is_empty();
        repos
            .clone()
            .map(|r| Scope::Issues(r.clone()))
            // A Project created in pard is read once GitHub gives it its id.
            .chain(
                self.projects
                    .iter()
                    .filter(|p| !send::projects::is_temporary(p))
                    .map(|p| Scope::ProjectItems(p.clone())),
            )
            .chain(repos.clone().map(|r| Scope::Comments(r.clone())))
            // One batched read for what every chosen repository offers to plan with
            // (ADR-0012): 1 GraphQL point whatever the number of repositories.
            .chain((!self.repos.is_empty()).then(|| {
                let mut all = self.repos.clone();
                all.sort();
                all.dedup();
                Scope::Planning(all)
            }))
            // One batched read for the workflows of every chosen Project (Issue #35): a
            // workflow edit moves no `ETag`, and `nodes(ids:)` costs 1 point for them all.
            .chain(self.workflow_projects())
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
            .chain(has_any.then_some(Scope::Notifications))
            .collect()
    }

    /// The scope of the chosen Projects' workflows, sorted; none without a Project GitHub gave
    /// its id.
    fn workflow_projects(&self) -> Option<Scope> {
        let mut projects: Vec<String> = self
            .projects
            .iter()
            .filter(|p| !send::projects::is_temporary(p))
            .cloned()
            .collect();
        projects.sort();
        projects.dedup();
        (!projects.is_empty()).then_some(Scope::ProjectWorkflows(projects))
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

/// The workspace entities of the chosen sources, for the UI's in-memory store (ADR-0006), or
/// the part of them a [`Engine::fetch`] asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The chosen repositories' issues, with their links, in repository and number order.
    pub issues: Vec<Issue>,
    /// The chosen Projects' items, in Project and item order.
    pub project_items: Vec<ProjectItem>,
    /// The chosen Projects, in source order, with their fields and mapping.
    pub projects: Vec<ProjectInfo>,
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
}

/// At most this many pages of repositories (100 each) are listed for the picker.
const AVAILABLE_MAX_PAGES: usize = 10;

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
    scheduler: tokio::sync::Mutex<Scheduler>,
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
        send::projects::forget_orphans(&storage)?;
        // An add whose item a read brought before a crash is settled before anything shows it.
        send::settle_read_adds(&storage)?;
        let sources = load_sources(&storage.state)?;
        let mut scheduler =
            Scheduler::new(deps.github.clone(), deps.clock.clone(), sources.scopes());
        scheduler.set_titles(load_titles(&storage.state)?.into_iter().collect());
        if let Ok(viewer) = local::viewer_login(&storage.state) {
            scheduler.set_viewer_login(viewer);
        }
        let project_changed_at = Arc::new(AtomicI64::new(0));
        scheduler.set_project_sync_signal(project_changed_at.clone());
        Ok(Engine {
            storage,
            github: deps.github,
            clock: deps.clock,
            ids: Arc::new(ids::SystemIds),
            scheduler: tokio::sync::Mutex::new(scheduler),
            release_demands: sync::releases::ReleaseDemands::default(),
            actions_demands: actions::sync::ActionsDemandHub::default(),
            project_changed_at,
            copy_reads: planning_copy::CopyReads::default(),
        })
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
        let mut scheduler = self.scheduler.lock().await;
        scheduler.record(&self.storage.cache, spent);
        let repo = found?;
        project_sync::store::enable(&self.storage.state, repo)?;
        scheduler.refresh_project_sync();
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

    /// Saves what to sync. A repository or Project kept from before keeps its schedule and its
    /// title; a new one is read at the next `advance`.
    pub async fn set_sources(&self, sources: Sources) -> Result<(), DbError> {
        self.set_sources_with_titles(sources, BTreeMap::new()).await
    }

    /// Like [`Engine::set_sources`], with the chosen Projects' titles (Project id → title) as
    /// the picker shows them. A Project missing from `titles`, or with an empty one, keeps the
    /// title it had.
    pub async fn set_sources_with_titles(
        &self,
        sources: Sources,
        titles: BTreeMap<String, String>,
    ) -> Result<(), DbError> {
        save_sources(&self.storage.state, &sources, titles)?;
        replica::planning::forget_unchosen(
            &self.storage.cache,
            sources.repos.iter().map(RepoRef::full_name).collect(),
        )?;
        let titles = load_titles(&self.storage.state)?;
        let mut scheduler = self.scheduler.lock().await;
        scheduler.set_scopes(sources.scopes());
        scheduler.set_titles(titles.into_iter().collect());
        Ok(())
    }

    /// The chosen Projects' titles, Project id → title; empty while unknown.
    pub fn project_titles(&self) -> Result<BTreeMap<String, String>, DbError> {
        load_titles(&self.storage.state)
    }

    /// Corrects which fields of a Project play status, priority and cycle (ADR-0011 decision
    /// 3). Kept in `state.db`; later reads never overwrite it.
    pub fn set_project_mapping(
        &self,
        project_id: &str,
        mapping: ProjectMapping,
    ) -> Result<(), DbError> {
        mapping::save(&self.storage.state, project_id, mapping)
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
            Action::SetField {
                issue_id,
                project_id,
                role,
                option_id,
            } => {
                let project = self.chosen_project(&project_id)?;
                send::propose(&self.storage, &project, issue_id, role, option_id)
            }
            Action::EditIssue {
                issue_id,
                title,
                body,
            } => send::propose_edit(&self.storage, &issue_id, title, body),
            Action::SetIssueState { issue_id, state } => {
                send::propose_state(&self.storage, &issue_id, state)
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
                project,
                replaces,
            } => {
                let picks = send::planning::resolve_picks(&self.storage, &repo, &planning, labels)?;
                let chosen = project
                    .map(|p| Ok::<_, ActionError>((self.chosen_project(&p.project_id)?, p)))
                    .transpose()?;
                let changed = send::propose_create(
                    &self.storage,
                    temporary_id,
                    repo.clone(),
                    title,
                    body,
                    picks,
                    chosen
                        .as_ref()
                        .map(|(info, p)| (info, p.status.clone(), p.priority.clone())),
                    replaces,
                )?;
                self.set_preference(LAST_ISSUE_REPO_KEY, &repo.full_name())?;
                Ok(changed)
            }
            Action::DiscardCreate { issue_id } => send::discard_create(&self.storage, &issue_id),
            comment @ (Action::PostComment { .. }
            | Action::EditComment { .. }
            | Action::DeleteComment { .. }) => {
                send::comments::propose(&self.storage, comment, self.clock.now())
            }
            Action::CreateProject {
                temporary_id,
                title,
                repos,
            } => send::projects::propose_create(
                &self.storage,
                send::projects::NewProjectRequest {
                    temporary_id,
                    title,
                    repos,
                },
                self.clock.now(),
            ),
            Action::SetProjectReadme { project_id, readme } => {
                let project = self.chosen_project(&project_id)?;
                send::projects::propose_readme(&self.storage, &project, readme)
            }
            Action::LinkRepository { project_id, repo } => {
                let project = self.chosen_project(&project_id)?;
                send::projects::propose_link(&self.storage, &project, repo)
            }
            Action::AddProjectField { project_id, field } => {
                let project = self.chosen_project(&project_id)?;
                send::projects::propose_add_field(&self.storage, &project, field, self.clock.now())
            }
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

    /// Saves an unsent local release draft in `state.db` across restart or refusal.
    pub fn save_local_release_draft(
        &self,
        draft: &releases::LocalReleaseDraft,
    ) -> Result<(), DbError> {
        send::releases::save_local_draft(&self.storage.state, draft)
    }

    /// Deletes an unsent local release draft from `state.db`.
    pub fn delete_local_release_draft(
        &self,
        repo: &RepoRef,
        draft_id: &str,
    ) -> Result<(), DbError> {
        send::releases::delete_local_draft(&self.storage.state, repo, draft_id)
    }

    /// Ingests typed producer inputs from M7 (PRs & checks), M9 (Actions runs) and M10 (draft
    /// releases) into the Inbox projection without waiting for the `/notifications` poll.
    pub fn ingest_inbox_inputs(&self, inputs: Vec<inbox::InboxInput>) -> Result<Changed, DbError> {
        inbox::store::ingest_inputs(&self.storage, inputs)
    }

    /// A new issue GitHub refused, as it was made, for the new-issue form; `None` unless GitHub
    /// refused its create (decision log 2026-12-11, a refused create). Its status and priority
    /// come back as the chosen Project maps them now.
    pub fn refused_create(&self, issue_id: &str) -> Result<Option<RefusedCreate>, DbError> {
        let sources = self.sources()?;
        let projects = self.read_projects(&sources.projects, None)?;
        send::refused_create(&self.storage, issue_id, |project_id, field_id| {
            let mapping = &projects.iter().find(|p| p.id == project_id)?.mapping;
            if mapping.status_field_id.as_deref() == Some(field_id) {
                Some(FieldRole::Status)
            } else if mapping.priority_field_id.as_deref() == Some(field_id) {
                Some(FieldRole::Priority)
            } else {
                None
            }
        })
    }

    /// Chooses the status option new issues of a chosen Project get (`None`: the Project's
    /// first option) while its "Item added to project" is off: the new-issue form starts on it,
    /// and auto-add sets it on every issue it adds. While that workflow is on, GitHub decides and
    /// the choice is kept for when it is off (owner, 2026-12-11: one source for the initial
    /// status). Returns the Project as changed.
    pub fn set_initial_status(
        &self,
        project_id: &str,
        option_id: Option<String>,
    ) -> Result<Changed, ActionError> {
        let project = self.chosen_project(project_id)?;
        if send::projects::is_temporary(project_id) {
            // Its option ids are temporary too, and would not survive GitHub's answer.
            return Err(ActionError::ProjectNotCreatedYet(project_id.to_string()));
        }
        if let Some(option) = &option_id
            && !project.status_options.iter().any(|o| &o.id == option)
        {
            return Err(ActionError::UnknownOption {
                option_id: option.clone(),
                field: project.status_field_name.unwrap_or_else(|| "Status".into()),
            });
        }
        let id = project_id.to_string();
        self.storage
            .state
            .call(move |c| auto_add::set_initial_status(c, &id, option_id.as_deref()))?;
        Ok(Changed {
            projects: vec![project_id.to_string()],
            ..Changed::default()
        })
    }

    /// The repository the last issue created in pard went to, if any (ADR-0011 decision 5).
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

    /// A chosen Project with its fields and mapping, or why not.
    fn chosen_project(&self, project_id: &str) -> Result<ProjectInfo, ActionError> {
        let sources = self.sources()?;
        self.read_projects(&sources.projects, Some(&[project_id.to_string()]))?
            .pop()
            .ok_or_else(|| ActionError::ProjectNotChosen(project_id.to_string()))
    }

    /// The signed-in user's login: kept in `state.db` once learned, asked of GitHub (1 point,
    /// counted in the Budget) the first time. Writing comments needs it: a post shows it as the
    /// author, and only the viewer's own comments can be edited or deleted.
    pub async fn viewer(&self) -> Result<String, ViewerError> {
        if let Some(login) = local::viewer_login(&self.storage.state)? {
            return Ok(login);
        }
        let viewer = self.github.viewer().await?;
        let mut scheduler = self.scheduler.lock().await;
        scheduler.record(&self.storage.cache, viewer.usage);
        scheduler.set_viewer_login(Some(viewer.value.login.clone()));
        drop(scheduler);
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
        self.scheduler.lock().await.set_known_agents(agents);
    }

    /// Reads the chosen Projects' workflows at the next `advance` (Issue #35): all of them with
    /// `None`, or when one of `project_ids` is chosen (back from its Workflows page on
    /// github.com, or its refresh button in Sources). One batched read covers every chosen
    /// Project for 1 GraphQL point; it still waits while the Budget holds GraphQL. Wake the
    /// loop after this, so the read runs now.
    pub async fn refresh_project_workflows(&self, project_ids: Option<Vec<String>>) {
        self.scheduler
            .lock()
            .await
            .refresh_project_workflows(project_ids);
    }

    /// Makes the free `304`-probed reads due at once, for the user's "Sync now" (Issue #33).
    /// Nothing is read here: the next `advance` reads them, still behind every rate-limit hold.
    pub async fn refresh_now(&self) {
        self.scheduler.lock().await.refresh_now();
    }

    /// Sets the currently visible PR IDs so head checks refresh on the short interval.
    pub async fn set_visible_prs(&self, pr_ids: Vec<String>) {
        self.scheduler.lock().await.set_visible_prs(pr_ids);
    }

    /// Registers an on-demand PR detail collection fetch; network work runs in `advance`.
    pub async fn request_pr_detail(
        &self,
        pr_id: String,
        collection: prs::PrDetailCollection,
        cursor: Option<String>,
    ) -> Result<(), DbError> {
        let head_oid = replica::prs::read_pull_requests_by_ids(
            &self.storage.cache_reader,
            std::slice::from_ref(&pr_id),
        )?
        .into_iter()
        .next()
        .map(|p| p.head_oid)
        .unwrap_or_default();
        self.scheduler
            .lock()
            .await
            .request_pr_detail(prs::PrDetailDemand {
                pr_id,
                collection,
                cursor,
                expected_head_oid: head_oid,
            });
        Ok(())
    }

    /// Reads one PR's full detail from `cache.db` with pending write overlays and load states.
    pub async fn pr_detail(&self, pr_id: &str) -> Result<Option<prs::PullRequestDetail>, DbError> {
        let Some(mut detail) = replica::prs::read_pr_detail(&self.storage.cache_reader, pr_id)?
        else {
            return Ok(None);
        };
        replica::prs::apply_detail_overlays(&self.storage.state, &mut detail)?;
        detail.load_states = self.scheduler.lock().await.pr_detail_load_states(pr_id);
        Ok(Some(detail))
    }

    /// Returns PRs linked to an issue (`closing_issue_ids`), joined to their current summaries.
    pub fn linked_prs(&self, issue_id: &str) -> Result<Vec<prs::PullRequestSummary>, DbError> {
        let mut prs =
            replica::prs::read_linked_prs_for_issue(&self.storage.cache_reader, issue_id)?;
        replica::prs::apply_summary_overlays(&self.storage.state, &mut prs)?;
        Ok(prs)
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
        // Writes first: a change the user made goes out before a long read.
        let sent = scheduler.send(&self.storage).await;
        let mut sent = sent;
        if !sent.changed.created_projects.is_empty() {
            // A Project created in pard has GitHub's id now: its items are read from now on.
            match load_sources(&self.storage.state)
                .and_then(|s| Ok((s, load_titles(&self.storage.state)?)))
            {
                Ok((sources, titles)) => {
                    scheduler.set_scopes(sources.scopes());
                    scheduler.set_titles(titles.into_iter().collect());
                }
                Err(error) => sent.failed.push(sync::SyncError::Db(error)),
            }
        }
        let mut advanced = scheduler.advance(&self.storage, attention).await;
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
        // Fulfill on-demand release comparisons and generate-notes requests inside `advance`
        // (shared contract: only `advance` performs network work).
        if self.release_demands.has_pending() {
            let (demand_usage, demand_changed) = self
                .release_demands
                .fulfill(self.github.as_ref(), &self.storage, self.clock.as_ref())
                .await;
            if demand_usage != Usage::NONE {
                scheduler.record(&self.storage.cache, demand_usage);
                advanced.spent = advanced.spent.plus(demand_usage);
            }
            advanced.changed.extend(demand_changed);
        }
        if !advanced.changed.project_items.is_empty() {
            // An item the read brought for an issue whose add waits settles that add now, so the
            // issue never shows twice and the changes queued on it follow GitHub's item.
            match send::settle_read_adds(&self.storage) {
                Ok(settled) if !settled.is_empty() => {
                    sent.changed.extend(settled);
                    sent.next_wake = Some(self.clock.now());
                }
                Ok(_) => {}
                Err(error) => sent.failed.push(sync::SyncError::Db(error)),
            }
        }
        // pard's own auto-add (ADR-0011 decision 6): the open issues the chosen Projects
        // lack, from what this advance and the ones before read. A Project created with its
        // repositories' open issues gets those of a repository read after it here too.
        let added = load_sources(&self.storage.state)
            .and_then(|sources| auto_add::queue(&self.storage, &sources));
        match added {
            Ok(added) if !added.is_empty() => {
                sent.changed.extend(added);
                sent.next_wake = Some(self.clock.now());
            }
            Ok(_) => {}
            Err(error) => sent.failed.push(sync::SyncError::Db(error)),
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
        if self.actions_demands.has_pending() {
            let now = self.clock.now();
            let (demand_usage, demand_changed) = self
                .actions_demands
                .fulfill_pending(
                    self.github.as_ref(),
                    &self.storage,
                    now,
                    rest_held_until(self.github.as_ref(), now),
                )
                .await;
            // Recorded even when nothing was spent (a 304, an error): the rate-limit readings
            // these reads brought reach the Budget either way.
            scheduler.record(&self.storage.cache, demand_usage);
            advanced.spent = advanced.spent.plus(demand_usage);
            changed.extend(demand_changed);
        }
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
        if !advanced.changed.projects.is_empty() {
            // A title learned from GitHub names a Project the picker left unnamed. Only the
            // names of scopes depend on it, so a failure here costs nothing else.
            if let Ok(titles) = self.learn_titles(&advanced.changed.projects) {
                scheduler.set_titles(titles.into_iter().collect());
            }
        }
        Advanced {
            next_wake: advanced.next_wake,
            spent: advanced.spent,
            changed: advanced.changed,
            failed: advanced
                .failed
                .into_iter()
                .map(|(scope, error)| Failure {
                    what: scheduler.describe(&scope),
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
        self.scheduler.lock().await.set_listener(listener);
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
            self.scheduler
                .lock()
                .await
                .record(&self.storage.cache, spent);
        }
        result.map(|()| options)
    }

    /// What the user can choose to sync, for the sources picker: repositories most recently
    /// pushed first (up to 1,000) and Projects. Asked of GitHub each time; the spend counts
    /// against the Budget.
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
                    all.projects.extend(page.value.projects);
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
        self.scheduler
            .lock()
            .await
            .record(&self.storage.cache, spent);
        result.map(|()| all)
    }

    /// Everything the UI's store holds, read from `cache.db` for the chosen sources. Called once
    /// when the UI starts and again when the sources change; afterwards the UI applies `fetch`.
    pub fn snapshot(&self) -> Result<Snapshot, DbError> {
        self.read(None, Part::All)
    }

    /// The entities a `changed { entity, ids }` named, as they are now. Issues for `Issues` and
    /// `Links`, Project items for `ProjectItems`, Projects for `Projects`, comments for
    /// `Comments`. An id left out of the answer is no longer in the chosen sources: the UI drops
    /// it.
    pub fn fetch(&self, entity: Entity, ids: &[String]) -> Result<Snapshot, DbError> {
        let part = match entity {
            Entity::Issues | Entity::Links => Part::Issues,
            Entity::ProjectItems => Part::ProjectItems,
            Entity::Projects => Part::Projects,
            Entity::Comments => Part::Comments,
            Entity::Inbox => Part::Inbox,
            Entity::Releases => Part::Releases,
            Entity::Tags => Part::Tags,
            Entity::Milestones => Part::Milestones,
            Entity::ReleaseComparisons | Entity::ReleaseNotes => return Ok(Snapshot::default()),
            Entity::ActionsWorkflows => Part::ActionsWorkflows,
            Entity::ActionsRuns => Part::ActionsRuns,
            Entity::ActionsCommands => Part::ActionsCommands,
            Entity::ActionsTransitions => Part::ActionsTransitions,
            Entity::PullRequests => Part::PullRequests,
            Entity::PardProjects => Part::PardProjects,
            Entity::Planning => Part::Planning,
            Entity::ProjectSync => Part::ProjectSync,
        };
        self.read(Some(ids), part)
    }

    fn read(&self, only: Option<&[String]>, part: Part) -> Result<Snapshot, DbError> {
        let sources = self.sources()?;
        let repos: Vec<String> = sources.repos.iter().map(RepoRef::full_name).collect();
        // The queue before the cache: an entry confirmed in between is then in the cache, and
        // one proposed in between comes with its own `changed`.
        let pending = if matches!(
            part,
            Part::All | Part::ProjectItems | Part::Issues | Part::Comments | Part::Releases
        ) {
            replica::overlay::parse(&replica::write_queue::entries(&self.storage.state)?)
        } else {
            Vec::new()
        };
        let wanted = |id: &str| only.is_none_or(|only| only.iter().any(|o| o == id));
        let (mut snapshot, remote_releases) = self.storage.cache_reader.call(|c| {
            let remote_releases = if matches!(part, Part::All | Part::Releases) {
                replica::releases::read_releases(c, &repos, only)?
            } else {
                Vec::new()
            };
            Ok((
                Snapshot {
                    issues: if matches!(part, Part::All | Part::Issues) {
                        replica::read_issues(c, &repos, &sources.projects, only)?
                    } else {
                        Vec::new()
                    },
                    project_items: if matches!(part, Part::All | Part::ProjectItems) {
                        replica::read_project_items(c, &sources.projects, only)?
                    } else {
                        Vec::new()
                    },
                    projects: Vec::new(),
                    comments: if matches!(part, Part::All | Part::Comments) {
                        replica::read_comments(c, &repos, only)?
                    } else {
                        Vec::new()
                    },
                    comment_writes: BTreeMap::new(),
                    releases: Vec::new(),
                    tags: if matches!(part, Part::All | Part::Tags) {
                        replica::releases::read_tags(c, &repos, only)?
                    } else {
                        Vec::new()
                    },
                    milestones: if matches!(part, Part::All | Part::Milestones) {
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
                    planning: if matches!(part, Part::All | Part::Planning) {
                        replica::planning::read_all(c, &repos, only)?
                    } else {
                        Vec::new()
                    },
                    project_sync: ProjectSync::default(),
                },
                remote_releases,
            ))
        })?;
        if matches!(part, Part::All | Part::Releases) {
            snapshot.releases =
                replica::releases::apply_release_overlay(remote_releases, &repos, only, &pending);
        }
        if matches!(part, Part::All | Part::ProjectItems) {
            // An item an add is putting into a chosen Project. A read that brings GitHub's item
            // for the same issue settles the add (`send::settle_read_adds`), so it shows once.
            snapshot.project_items.extend(
                replica::overlay::added_items(&pending)
                    .into_iter()
                    .filter(|i| sources.projects.contains(&i.project_id) && wanted(&i.node_id)),
            );
        }
        replica::overlay::apply(&mut snapshot.project_items, &pending);
        if matches!(part, Part::All | Part::Issues) {
            self.overlay_issues(&mut snapshot.issues, &pending, &sources, &wanted)?;
        }
        if matches!(part, Part::All | Part::Comments) {
            snapshot.comment_writes =
                replica::comment_overlay::apply(&mut snapshot.comments, &pending, only);
        }
        if matches!(part, Part::All | Part::Projects) {
            snapshot.projects = self.read_projects(&sources.projects, only)?;
        }
        if matches!(part, Part::All | Part::Inbox) {
            snapshot.inbox = inbox::store::read_inbox(&self.storage, self.clock.now(), only)?;
        }
        if matches!(part, Part::All | Part::ActionsWorkflows) {
            snapshot.actions_workflows =
                actions::storage::read_workflows(&self.storage.cache_reader, &sources.repos)?
                    .into_iter()
                    .filter(|w| wanted(&format!("{}:{}", w.repo.full_name(), w.id)))
                    .collect();
        }
        if matches!(part, Part::All | Part::ActionsRuns) {
            snapshot.actions_runs =
                actions::storage::read_runs(&self.storage.cache_reader, &sources.repos)?
                    .into_iter()
                    .filter(|r| wanted(&r.key()))
                    .collect();
        }
        if matches!(part, Part::All | Part::ActionsCommands) {
            snapshot.actions_commands =
                actions::storage::read_command_statuses(&self.storage.state)?
                    .into_iter()
                    .filter(|c| wanted(&c.action_id.to_string()))
                    .collect();
        }
        if matches!(part, Part::All | Part::ActionsTransitions) {
            snapshot.actions_transitions =
                actions::storage::read_run_transitions(&self.storage.cache_reader, &sources.repos)?
                    .into_iter()
                    .filter(|t| wanted(&t.key))
                    .collect();
        }
        if matches!(part, Part::All | Part::PullRequests) {
            let mut prs = match only {
                Some(ids) => {
                    replica::prs::read_pull_requests_by_ids(&self.storage.cache_reader, ids)?
                }
                None => {
                    replica::prs::read_pull_requests(&self.storage.cache_reader, &sources.repos)?
                }
            };
            replica::prs::apply_summary_overlays(&self.storage.state, &mut prs)?;
            snapshot.pull_requests = prs;
        }
        if matches!(part, Part::All | Part::PardProjects) {
            snapshot.pard_projects = pard_projects::list(&self.storage.state)?;
        }
        if matches!(part, Part::All | Part::ProjectSync) {
            snapshot.project_sync = project_sync::view(&self.storage.state)?;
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

    /// Returns typed run failure and stuck transitions for M8 Inbox.
    pub fn actions_transitions(&self) -> Result<Vec<actions::RunTransition>, DbError> {
        let sources = self.sources()?;
        actions::storage::read_run_transitions(&self.storage.cache_reader, &sources.repos)
    }

    /// Returns the isolated M7 integration adapter for job step lookup and failed-job retry.
    pub fn m7_actions_bridge(&self) -> actions::M7ActionsBridge<'_> {
        actions::M7ActionsBridge::new(&self.storage, self.clock.as_ref(), &self.actions_demands)
    }

    /// Adds to `issues` what the queue adds (ADR-0008 decision 2): issues created in pard and
    /// not confirmed, and issues a pending add brings into a chosen Project, then applies the
    /// pending title, body and state changes.
    fn overlay_issues(
        &self,
        issues: &mut Vec<model::Issue>,
        pending: &[(replica::write_queue::Entry, send::Mutation)],
        sources: &Sources,
        wanted: &dyn Fn(&str) -> bool,
    ) -> Result<(), DbError> {
        if pending.is_empty() {
            return Ok(());
        }
        let shown: std::collections::HashSet<String> =
            issues.iter().map(|i| i.node_id.clone()).collect();
        let chosen = |project: &String| sources.projects.contains(project);
        let added: Vec<String> = replica::overlay::added_items(pending)
            .into_iter()
            .filter(|i| chosen(&i.project_id))
            .filter_map(|i| i.content_id)
            .filter(|id| !id.starts_with(model::NEW_ISSUE_PREFIX) && !shown.contains(id))
            .filter(|id| wanted(id))
            .collect();
        for id in added {
            let remote = self
                .storage
                .cache_reader
                .call(|c| replica::read_issue(c, &id))?;
            if let Some(remote) = remote {
                issues.push(model::Issue {
                    node_id: remote.node_id,
                    repo: remote.repo,
                    number: remote.number,
                    title: remote.title,
                    body: remote.body,
                    state: remote.state,
                    labels: remote.labels,
                    assignees: remote.assignees,
                    updated_at: remote.updated_at,
                    planning: remote.planning,
                    sub_issues: vec![],
                    blocked_by: vec![],
                    write: None,
                });
            }
        }
        issues.extend(
            replica::overlay::created_issues(pending)
                .into_iter()
                .filter(|(issue, projects)| {
                    (sources.repos.contains(&issue.repo) || projects.iter().any(chosen))
                        && wanted(&issue.node_id)
                })
                .map(|(issue, _)| issue),
        );
        replica::overlay::apply_issues(issues, pending);
        Ok(())
    }

    /// The chosen Projects (`ids`, in that order), narrowed to `only`: fields from `cache.db`,
    /// title and mapping from `state.db`.
    fn read_projects(
        &self,
        ids: &[String],
        only: Option<&[String]>,
    ) -> Result<Vec<ProjectInfo>, DbError> {
        let wanted: Vec<String> = ids
            .iter()
            .filter(|id| only.is_none_or(|only| only.contains(id)))
            .cloned()
            .collect();
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let remote = {
            let wanted = &wanted;
            self.storage.cache_reader.call(move |c| {
                wanted
                    .iter()
                    .map(|id| replica::read_project(c, id))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })?
        };
        let pending = replica::overlay::parse(&replica::write_queue::entries(&self.storage.state)?);
        let titles = load_titles(&self.storage.state)?;
        let mappings = {
            let wanted = wanted.clone();
            self.storage.state.call(move |c| {
                wanted
                    .iter()
                    .map(|id| {
                        Ok((
                            mapping::load(c, id)?,
                            (
                                auto_add::initial_status(c, id)?,
                                auto_add::github_status(c, id)?,
                            ),
                        ))
                    })
                    .collect::<rusqlite::Result<Vec<_>>>()
            })?
        };
        Ok(wanted
            .iter()
            .zip(remote)
            .zip(mappings)
            .map(
                |((id, remote), (stored, (initial_status, github_status)))| {
                    let title = titles.get(id).map_or("", String::as_str);
                    let (remote, write) = send::projects::overlay(id, remote, &pending);
                    let status_set_by_github = remote
                        .as_ref()
                        .is_some_and(|r| r.enabled_workflow(model::ITEM_ADDED_WORKFLOW).is_some());
                    let mut info =
                        mapping::project_info(id, title, remote, stored.unwrap_or_default());
                    info.write = write;
                    info.initial_status = initial_status;
                    info.status_set_by_github = status_set_by_github;
                    info.github_status = github_status;
                    info
                },
            )
            .collect())
    }

    /// Gives the chosen Projects among `ids` that have no title yet the one read from GitHub.
    /// Returns every Project title after the change.
    fn learn_titles(&self, ids: &[String]) -> Result<BTreeMap<String, String>, DbError> {
        let learned = {
            let ids = ids.to_vec();
            self.storage.cache_reader.call(move |c| {
                let mut learned = Vec::new();
                for id in ids {
                    if let Some(project) = replica::read_project(c, &id)?
                        && !project.title.is_empty()
                    {
                        learned.push((id, project.title));
                    }
                }
                Ok(learned)
            })?
        };
        self.storage.state.call(move |c| {
            for (id, title) in &learned {
                c.execute(
                    "UPDATE source SET title = ?2 WHERE kind = 'project' AND key = ?1
                       AND title = ''",
                    (id, title),
                )?;
            }
            Ok(())
        })?;
        load_titles(&self.storage.state)
    }

    /// What was spent of each limit in the last hour, for Settings.
    pub async fn spent_last_hour(&self) -> Usage {
        self.scheduler.lock().await.spent_last_hour()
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
        let mut statement = c.prepare("SELECT kind, key FROM source ORDER BY kind, key")?;
        let rows =
            statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut sources = Sources::default();
        for row in rows {
            let (kind, key) = row?;
            if kind == "project" {
                sources.projects.push(key);
            } else if let Some((owner, name)) = key.split_once('/') {
                sources.repos.push(RepoRef::new(owner, name));
            }
        }
        Ok(sources)
    })
}

/// What part of the workspace a read covers.
#[derive(Debug, Clone, Copy)]
enum Part {
    All,
    Issues,
    ProjectItems,
    Projects,
    Comments,
    Inbox,
    Releases,
    Tags,
    Milestones,
    ActionsWorkflows,
    ActionsRuns,
    ActionsCommands,
    ActionsTransitions,
    PullRequests,
    PardProjects,
    Planning,
    ProjectSync,
}

/// Project id → title, for every chosen Project; empty while unknown.
fn load_titles(state: &db::Writer) -> Result<BTreeMap<String, String>, DbError> {
    state.call(|c| {
        let mut statement = c.prepare("SELECT key, title FROM source WHERE kind = 'project'")?;
        let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })
}

/// Replaces the sources. A Project keeps its stored title unless `titles` gives a new one.
fn save_sources(
    state: &db::Writer,
    sources: &Sources,
    titles: BTreeMap<String, String>,
) -> Result<(), DbError> {
    let rows: Vec<(&'static str, String)> = sources
        .repos
        .iter()
        .map(|r| ("repo", r.full_name()))
        .chain(sources.projects.iter().map(|p| ("project", p.clone())))
        .collect();
    state.call(move |c| {
        let tx = c.transaction()?;
        // A Project created in pard that GitHub confirmed since the UI last heard: its id now.
        let mut rows = rows;
        for (kind, key) in &mut rows {
            if *kind == "project"
                && let Some(created) = send::projects::created_as(&tx, key)?
            {
                *key = created;
            }
        }
        let kept: BTreeMap<String, String> = {
            let mut statement =
                tx.prepare("SELECT key, title FROM source WHERE kind = 'project'")?;
            let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        // A Project left out takes its queued auto-adds with it.
        let left: Vec<String> = kept
            .keys()
            .filter(|old| {
                !rows
                    .iter()
                    .any(|(kind, key)| *kind == "project" && key == *old)
            })
            .cloned()
            .collect();
        auto_add::drop_queued(&tx, &left)?;
        tx.execute("DELETE FROM source", [])?;
        for (kind, key) in &rows {
            let title = titles
                .get(key)
                .filter(|t| !t.is_empty())
                .or_else(|| kept.get(key))
                .filter(|_| *kind == "project")
                .map_or("", String::as_str);
            tx.execute(
                "INSERT OR IGNORE INTO source (kind, key, title) VALUES (?1, ?2, ?3)",
                (kind, key, title),
            )?;
        }
        tx.commit()
    })
}

/// Until when the REST rate limit holds on-demand reads: the last reading says nothing is left
/// before its reset. The scheduled Readers wait on the same reading in the Budget.
fn rest_held_until(github: &dyn Github, now: Timestamp) -> Option<Timestamp> {
    github
        .rate_limits()
        .into_iter()
        .filter(|r| r.resource == github::RateResource::Rest)
        .filter(|r| r.remaining == 0 && r.reset_at > now)
        .map(|r| r.reset_at)
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::github::FakeGithub;
    use crate::github::fake::scenario::{comment, issue, links, project_item};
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
        github.put_project_item(project_item("P", 1, "Todo", 0));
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
                projects: vec!["P".into()],
            })
            .await
            .unwrap();
        let first = engine.advance(Attention::Focused).await;
        assert_eq!(first.failed, []);
        assert_eq!(first.changed.issues.len(), 1);
        assert_eq!(first.changed.project_items, ["PVTI_P_1"]);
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
        for n in 1..=150 {
            github.put_project_item(project_item("P", n, "Todo", 0));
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
                projects: vec!["P".into()],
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
                "items of Project P",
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
                (InitialPhase::Done, 2, Some(2), 150),
                (InitialPhase::Done, 2, Some(2), 120),
                (InitialPhase::Done, 3, Some(3), 250),
                (InitialPhase::Done, 1, Some(1), 0),
                (InitialPhase::Done, 1, Some(1), 0),
            ]
        );
        assert_eq!(
            advanced.spent,
            // 7 pages, the Project and `/fields` probes its first read starts with, 1
            // notifications page, the first page of releases, tags and milestones (milestone
            // 10), the Actions reads (workflows, runs, in-progress runs, queued runs), which the
            // progress leaves out, and the PR probe and one PR list page (milestone 7). The
            // links read sizes its last page by the 50 open issues the cache still expects: 1
            // point (Issue #31), and the planning definitions of every chosen repository, 1
            // point in all (ADR-0012).
            Usage::rest(13 + 4 + 1).plus(Usage::graphql(2 * github::LINKS_PAGE_POINTS + 1 + 1 + 1)),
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
        assert_eq!(
            count(
                &engine,
                "SELECT count(*) FROM project_item WHERE project_id = 'P'"
            ),
            150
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
                projects: vec![],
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
        github.put_project_item(project_item("P", 1, "Todo", 0));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        let only_pard = Sources {
            repos: vec![pard()],
            projects: vec![],
        };
        engine.set_sources(only_pard.clone()).await.unwrap();
        engine.advance(Attention::Focused).await;
        let calls = github.calls().len();

        engine
            .set_sources(Sources {
                repos: vec![pard()],
                projects: vec!["P".into()],
            })
            .await
            .unwrap();
        engine.advance(Attention::Focused).await;
        assert_eq!(
            github.calls()[calls..],
            [
                "probe_project_fields",
                "probe_project",
                "list_project_items"
            ],
            "only the new Project is read (its first read takes the `/fields` ETag and starts with the probe, sync::project_items); the repository is not due yet"
        );
    }

    #[tokio::test]
    async fn available_pages_through_the_repositories_and_counts_the_spend() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        for n in 0..5 {
            github.put_repo(RepoRef::new("octo", &format!("r{n}")));
        }
        github.put_project_item(project_item("P", 1, "Todo", 0));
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
        assert_eq!(available.projects.len(), 1, "Projects come once");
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
            projects: vec!["P".into()],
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
                projects: vec![],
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
                projects: vec![],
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
    /// labeled), and Project P with items for issues 1 and 2.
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
        github.put_project_item(project_item("P", 1, "Todo", 0));
        github.put_project_item(project_item("P", 2, "Done", 0));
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
            projects: vec!["P".into()],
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
        assert_eq!(
            snapshot.project_items,
            [
                project_item("P", 1, "Todo", 0),
                project_item("P", 2, "Done", 0)
            ]
            .map(|r| ProjectItem {
                node_id: r.node_id,
                project_id: r.project_id,
                content_id: r.content_id,
                fields: r.fields,
                updated_at: r.updated_at,
                write: None,
            })
        );

        // A source no longer chosen leaves the snapshot and every fetch, though its rows stay.
        // The issues of the chosen Project's items stay, whatever their repository.
        engine
            .set_sources(Sources {
                repos: vec![],
                projects: vec!["P".into()],
            })
            .await
            .unwrap();
        let narrowed = engine.snapshot().unwrap();
        assert_eq!(ids(&narrowed.issues), ["I_1", "I_2"]);
        assert_eq!(narrowed.issues[0].sub_issues, ["I_2"], "links come along");
        assert_eq!(narrowed.project_items.len(), 2);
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
        assert_eq!(fetched.project_items, [], "only what was asked");

        // Then moves its item and links issue 3 under issue 1, past the links' interval.
        github.put_project_item(project_item("P", 2, "In progress", 40));
        github.put_links(&pard(), links(1, &[2, 3], &[]));
        clock.advance(11 * 60_000);
        let advanced = engine.advance(Attention::Focused).await;
        let named: Vec<(Entity, Vec<String>)> = advanced
            .changed
            .by_entity()
            .map(|(e, ids)| (e, ids.to_vec()))
            .collect();
        assert_eq!(
            named,
            [
                (Entity::ProjectItems, vec!["PVTI_P_2".to_string()]),
                (Entity::Links, vec!["I_1".to_string()])
            ]
        );
        let item = engine.fetch(Entity::ProjectItems, &named[0].1).unwrap();
        assert_eq!(item.issues, []);
        assert_eq!(item.project_items.len(), 1);
        assert_eq!(item.project_items[0].fields["Status"], "In progress");
        let linked = engine.fetch(Entity::Links, &named[1].1).unwrap();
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
        engine
            .set_sources(Sources {
                repos: vec![],
                projects: vec!["P".into()],
            })
            .await
            .unwrap();
        assert_eq!(engine.snapshot().unwrap().comments, []);
        assert_eq!(
            engine.fetch(Entity::Comments, &["IC_2".into()]).unwrap(),
            Snapshot::default()
        );
    }

    /// Project P as "teste marco 0" has it: Status, a priority called `Prioridade`, a cycle.
    fn teste_marco_0() -> model::RemoteProject {
        use crate::github::fake::scenario::{iteration, plain, project, single_select};
        project(
            "P",
            "teste marco 0",
            vec![
                single_select("Status", &["Backlog", "Todo", "In Progress", "Done"]),
                single_select("Prioridade", &["Urgente", "Alta", "Média", "Baixa"]),
                iteration("Ciclo", 2),
                plain("Notes", model::ProjectFieldType::Text),
            ],
        )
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

    #[tokio::test]
    async fn a_projects_fields_reach_the_snapshot_with_the_detected_mapping() {
        use model::{PriorityLevel, StatusMeaning};
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        workspace(&github);
        github.put_project(teste_marco_0());
        let clock = Arc::new(FakeClock::at(START));
        let engine = open_at(dir.path(), &github, &clock);
        engine.set_sources(chosen()).await.unwrap();

        let unread = engine.snapshot().unwrap();
        assert_eq!(
            unread.projects.len(),
            1,
            "a chosen Project is there before its read"
        );
        assert!(!unread.projects[0].fields_loaded);
        assert_eq!(unread.projects[0].title, "", "no title until one is known");

        let advanced = engine.advance(Attention::Focused).await;
        assert_eq!(advanced.failed, []);
        assert_eq!(advanced.changed.projects, ["P"]);
        let calls = github.calls();
        assert_eq!(
            calls.iter().filter(|c| **c == "list_project_items").count(),
            1,
            "the fields cost no call of their own: {calls:?}"
        );

        let info = &engine.snapshot().unwrap().projects[0];
        assert!(info.fields_loaded);
        assert_eq!(info.title, "teste marco 0");
        assert_eq!(info.fields, teste_marco_0().fields);
        assert_eq!(
            info.mapping,
            ProjectMapping {
                status_field_id: Some("F_Status".into()),
                priority_field_id: Some("F_Prioridade".into()),
                cycle_field_id: Some("F_Ciclo".into()),
                estimate_field_id: None,
            }
        );
        assert_eq!(info.priority_field_name.as_deref(), Some("Prioridade"));
        let status: Vec<(&str, StatusMeaning)> = info
            .status_options
            .iter()
            .map(|o| (o.name.as_str(), o.meaning))
            .collect();
        assert_eq!(
            status,
            [
                ("Backlog", StatusMeaning::Backlog),
                ("Todo", StatusMeaning::Todo),
                ("In Progress", StatusMeaning::InProgress),
                ("Done", StatusMeaning::Done)
            ],
            "the Project's own order"
        );
        let levels: Vec<PriorityLevel> = info.priority_options.iter().map(|o| o.level).collect();
        assert_eq!(
            levels,
            [
                PriorityLevel::Urgent,
                PriorityLevel::High,
                PriorityLevel::Medium,
                PriorityLevel::Low
            ]
        );
        assert_eq!(info.iterations.len(), 2);
        assert_eq!(
            engine
                .fetch(Entity::Projects, &["P".into()])
                .unwrap()
                .projects,
            std::slice::from_ref(info)
        );
        assert_eq!(
            engine.fetch(Entity::Projects, &["Q".into()]).unwrap(),
            Snapshot::default(),
            "a Project not chosen is left out"
        );

        // Nothing changed on GitHub: no event, even with the fields known again.
        clock.advance(60_000);
        let idle = engine.advance(Attention::Focused).await;
        assert!(idle.changed.projects.is_empty());

        // Someone reorders the status options; the items do not move, so the read is a `304`.
        // The `/fields` probe sees it on the focused interval (25 s), and the layout is found again.
        let mut reordered = teste_marco_0();
        reordered.fields[0].options.reverse();
        github.put_project(reordered);
        let before_reorder = github.calls_len();
        clock.advance(10_000);
        let unseen = engine.advance(Attention::Focused).await;
        assert!(
            unseen.changed.projects.is_empty(),
            "the adapter keeps the layout it found until the fields' probe is due"
        );
        clock.advance(sync::FOCUSED_MS);
        let moved = engine.advance(Attention::Focused).await;
        assert_eq!(moved.changed.projects, ["P"]);
        assert_eq!(
            github.spent_since(before_reorder, |c| matches!(
                c,
                "probe_project_fields" | "probe_project" | "list_project_items"
            )),
            Usage::rest(1).plus(Usage::graphql(1)),
            "the fields' `200`, then the layout found again; the items stay a free `304`"
        );
        let names: Vec<String> = engine.snapshot().unwrap().projects[0]
            .status_options
            .iter()
            .map(|o| o.name.clone())
            .collect();
        assert_eq!(names, ["Done", "In Progress", "Todo", "Backlog"]);
    }

    #[tokio::test]
    async fn a_corrected_mapping_survives_new_reads_and_a_deleted_cache() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        workspace(&github);
        github.put_project(teste_marco_0());
        let clock = Arc::new(FakeClock::at(START));
        let corrected = ProjectMapping {
            status_field_id: Some("F_Status".into()),
            priority_field_id: None,
            cycle_field_id: Some("F_Ciclo".into()),
            estimate_field_id: None,
        };
        {
            let engine = open_at(dir.path(), &github, &clock);
            engine.set_sources(chosen()).await.unwrap();
            engine.advance(Attention::Focused).await;
            engine.set_project_mapping("P", corrected.clone()).unwrap();
            let mut renamed = teste_marco_0();
            renamed.title = "renamed".into();
            github.put_project(renamed);
            // A title moves the Project probe's ETag, whose `200` brings it (Issue #31).
            clock.advance(sync::FOCUSED_MS);
            assert_eq!(
                engine.advance(Attention::Focused).await.changed.projects,
                ["P"]
            );
            let info = &engine.snapshot().unwrap().projects[0];
            assert_eq!(info.mapping, corrected, "a later read keeps the correction");
            assert_eq!(info.priority_field_name, None);
            assert!(info.priority_options.is_empty());
        }
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(dir.path().join(format!("cache.db{suffix}")));
        }
        let engine = open_at(dir.path(), &github, &clock);
        assert!(!engine.snapshot().unwrap().projects[0].fields_loaded);
        clock.advance(60_000);
        engine.advance(Attention::Focused).await;
        let info = &engine.snapshot().unwrap().projects[0];
        assert!(info.fields_loaded, "read again");
        assert_eq!(info.mapping, corrected, "state.db kept the user's mapping");
    }

    /// `project` with GitHub's "Item added to project" on or off.
    fn with_item_added(mut project: model::RemoteProject, on: bool) -> model::RemoteProject {
        project.workflows = vec![model::ProjectWorkflow {
            id: format!("PWF_{}", project.id),
            name: model::ITEM_ADDED_WORKFLOW.into(),
            enabled: on,
            created_at: "2026-12-08T00:00:00Z".into(),
            updated_at: "2026-12-08T00:00:00Z".into(),
        }];
        project
    }

    /// Two chosen Projects, `P` and `Q`, both with "Item added to project" on, read once.
    async fn two_projects_read(
        dir: &std::path::Path,
        github: &Arc<FakeGithub>,
        clock: &Arc<FakeClock>,
    ) -> Engine {
        use crate::github::fake::scenario::{project, single_select};
        workspace(github);
        github.put_project(with_item_added(teste_marco_0(), true));
        github.put_project(with_item_added(
            project(
                "Q",
                "Second",
                vec![single_select("Status", &["Todo", "Done"])],
            ),
            true,
        ));
        github.put_project_item(project_item("Q", 1, "Todo", 0));
        let engine = open_at(dir, github, clock);
        engine
            .set_sources(Sources {
                repos: vec![pard()],
                projects: vec!["Q".into(), "P".into()],
            })
            .await
            .unwrap();
        let first = engine.advance(Attention::Focused).await;
        assert_eq!(first.failed, []);
        engine
    }

    /// Whether GitHub sets the initial status of `project_id`, as the snapshot says.
    fn set_by_github(engine: &Engine, project_id: &str) -> bool {
        engine
            .snapshot()
            .unwrap()
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .unwrap()
            .status_set_by_github
    }

    /// Issue #35: "Item added to project" turned off on github.com moves no `ETag`
    /// (api-proof.md, Issue #31 Proof B). The batched workflows read sees it within 10 focused
    /// minutes for 1 GraphQL point across both Projects, tells the UI the Project changed, and
    /// later `304` items reads never bring the old workflows back.
    #[tokio::test]
    async fn a_workflow_turned_off_is_seen_within_ten_focused_minutes_for_one_point() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let clock = Arc::new(FakeClock::at(START));
        let engine = two_projects_read(dir.path(), &github, &clock).await;
        assert!(set_by_github(&engine, "P"));
        assert!(set_by_github(&engine, "Q"));

        clock.advance(1_000);
        github.put_project(with_item_added(teste_marco_0(), false));
        let toggled = clock.now();
        let from = github.calls_len();
        let mut seen = None;
        while clock.now().0 <= toggled.0 + sync::PROJECT_WORKFLOWS_FOCUSED_MS {
            let advanced = engine.advance(Attention::Focused).await;
            assert_eq!(advanced.failed, []);
            if !advanced.changed.projects.is_empty() {
                assert_eq!(
                    advanced.changed.projects,
                    ["P"],
                    "only the Project that changed"
                );
                seen = Some(clock.now());
                break;
            }
            clock.advance((advanced.next_wake.0 - clock.now().0).max(1_000));
        }
        assert!(seen.is_some(), "seen within 10 focused minutes");
        assert!(
            !set_by_github(&engine, "P"),
            "cache.db has the new workflows"
        );
        assert!(set_by_github(&engine, "Q"));
        assert_eq!(
            github.count_calls_since(from, |c| c == "read_project_workflows"),
            1
        );
        assert_eq!(
            github.spent_since(from, |c| matches!(
                c,
                "read_project_workflows"
                    | "probe_project"
                    | "probe_project_fields"
                    | "list_project_items"
            )),
            Usage::graphql(1),
            "one batched point for both Projects; the items and fields probes stay free 304s"
        );

        // The next items reads answer `304` and hand back the adapter's layout: it has the
        // workflows just read, not the ones it found first.
        for _ in 0..4 {
            clock.advance(sync::FOCUSED_MS);
            let advanced = engine.advance(Attention::Focused).await;
            assert_eq!(advanced.failed, []);
            assert!(
                advanced.changed.projects.is_empty(),
                "a 304 does not bring the old workflows back"
            );
        }
        assert!(!set_by_github(&engine, "P"));
    }

    /// Issue #35: back from a Project's Workflows page, or from Sources, the app asks for the
    /// workflows at once; the next `advance` reads them, whatever their interval.
    #[tokio::test]
    async fn a_refresh_reads_the_workflows_at_the_next_advance() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let clock = Arc::new(FakeClock::at(START));
        let engine = two_projects_read(dir.path(), &github, &clock).await;

        // Not chosen: nothing to read.
        clock.advance(1_000);
        github.put_project(with_item_added(teste_marco_0(), false));
        engine
            .refresh_project_workflows(Some(vec!["elsewhere".into()]))
            .await;
        let from = github.calls_len();
        let ignored = engine.advance(Attention::Focused).await;
        assert!(ignored.changed.projects.is_empty());
        assert_eq!(
            github.count_calls_since(from, |c| c == "read_project_workflows"),
            0
        );

        clock.advance(1_000);
        engine
            .refresh_project_workflows(Some(vec!["P".into()]))
            .await;
        let from = github.calls_len();
        let one = engine.advance(Attention::Focused).await;
        assert_eq!(one.changed.projects, ["P"]);
        assert!(!set_by_github(&engine, "P"));
        assert_eq!(
            github.spent_since(from, |c| c == "read_project_workflows"),
            Usage::graphql(1)
        );

        clock.advance(1_000);
        github.put_project(with_item_added(teste_marco_0(), true));
        engine.refresh_project_workflows(None).await;
        let all = engine.advance(Attention::Focused).await;
        assert_eq!(all.changed.projects, ["P"]);
        assert!(set_by_github(&engine, "P"));
    }

    #[tokio::test]
    async fn an_issue_of_an_unchosen_repository_comes_with_its_project_item() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        workspace(&github);
        let mut elsewhere = issue(99, 5);
        elsewhere.repo = RepoRef::new("acme", "other");
        elsewhere.title = "In another repository".into();
        github.put_issue(elsewhere.clone());
        github.put_project_item(project_item("P", 99, "Todo", 5));
        let clock = Arc::new(FakeClock::at(START));
        let engine = open_at(dir.path(), &github, &clock);
        engine.set_sources(chosen()).await.unwrap();

        let advanced = engine.advance(Attention::Focused).await;
        assert_eq!(advanced.failed, []);
        assert!(advanced.changed.issues.contains(&"I_99".to_string()));
        assert_eq!(
            github
                .calls()
                .iter()
                .filter(|c| **c == "list_issues")
                .count(),
            1,
            "only kuxyy/pard is read as a repository"
        );
        let snapshot = engine.snapshot().unwrap();
        assert_eq!(ids(&snapshot.issues), ["I_99", "I_1", "I_2", "I_3"]);
        assert_eq!(snapshot.issues[0].repo, RepoRef::new("acme", "other"));
        let fetched = engine.fetch(Entity::Issues, &["I_99".into()]).unwrap();
        assert_eq!(fetched.issues[0].title, "In another repository");

        // Edited on GitHub along with its item: the Project read brings the new copy.
        elsewhere.title = "Renamed elsewhere".into();
        elsewhere.updated_at = crate::github::fake::scenario::at(10);
        github.put_issue(elsewhere);
        github.put_project_item(project_item("P", 99, "Done", 10));
        clock.advance(60_000);
        let again = engine.advance(Attention::Focused).await;
        assert_eq!(again.changed.issues, ["I_99"]);
        assert_eq!(
            engine
                .fetch(Entity::Issues, &["I_99".into()])
                .unwrap()
                .issues[0]
                .title,
            "Renamed elsewhere"
        );
    }

    #[tokio::test]
    async fn project_titles_name_the_scopes_and_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        workspace(&github);
        let clock = Arc::new(FakeClock::at(START));
        let engine = open_at(dir.path(), &github, &clock);
        let sources = Sources {
            repos: vec![pard()],
            // In the order they are kept: by id.
            projects: vec!["GONE".into(), "P".into()],
        };
        engine
            .set_sources_with_titles(
                sources.clone(),
                [
                    ("P".to_string(), "Roadmap".to_string()),
                    ("GONE".to_string(), "Old board".to_string()),
                ]
                .into(),
            )
            .await
            .unwrap();
        let reports = listen(&engine).await;
        let advanced = engine.advance(Attention::Focused).await;
        let first = reports.lock().unwrap()[0].clone();
        let what: Vec<&str> = first.iter().map(|r| r.what.as_str()).collect();
        assert_eq!(
            what,
            [
                "issues of kuxyy/pard",
                "items of Project Old board",
                "items of Project Roadmap",
                "comments of kuxyy/pard",
                "links of kuxyy/pard",
                "pull requests of kuxyy/pard",
                "notifications"
            ]
        );
        assert_eq!(advanced.failed.len(), 1);
        assert_eq!(advanced.failed[0].what, "items of Project Old board");
        let titles: Vec<(String, String)> = engine
            .snapshot()
            .unwrap()
            .projects
            .into_iter()
            .map(|p| (p.id, p.title))
            .collect();
        assert_eq!(
            titles,
            [
                ("GONE".to_string(), "Old board".to_string()),
                ("P".to_string(), "Roadmap".to_string())
            ]
        );

        // Saving the same sources without titles keeps them, and so does a new run.
        engine.set_sources(sources.clone()).await.unwrap();
        drop(engine);
        let engine = open_at(dir.path(), &github, &clock);
        assert_eq!(engine.sources().unwrap(), sources);
        assert_eq!(
            engine.project_titles().unwrap(),
            BTreeMap::from([
                ("GONE".to_string(), "Old board".to_string()),
                ("P".to_string(), "Roadmap".to_string())
            ])
        );
        clock.advance(60_000);
        let later = engine.advance(Attention::Focused).await;
        assert_eq!(later.failed[0].what, "items of Project Old board");

        // A Project chosen without a title learns it from GitHub, and keeps a chosen one.
        let mut named = teste_marco_0();
        named.id = "Q".into();
        github.put_project(named);
        github.put_project(teste_marco_0());
        engine
            .set_sources(Sources {
                repos: vec![],
                projects: vec!["P".into(), "Q".into()],
            })
            .await
            .unwrap();
        clock.advance(60_000);
        engine.advance(Attention::Focused).await;
        let titles = engine.project_titles().unwrap();
        assert_eq!(titles["Q"], "teste marco 0", "learned");
        assert_eq!(titles["P"], "Roadmap", "the chosen title stays");
        github.remove_project("Q");
        clock.advance(60_000);
        let failed = engine.advance(Attention::Focused).await;
        assert_eq!(failed.failed[0].what, "items of Project teste marco 0");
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
        let items = (1..=2_000)
            .map(|n| {
                let mut item = project_item("P", n, "In progress", 0);
                item.fields.insert("Priority".into(), "P1".into());
                item
            })
            .collect();
        replica::apply_project_items(&engine.storage.cache, items).unwrap();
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
        assert_eq!(snapshot.project_items.len(), 2_000);
        assert_eq!(snapshot.issues[0].sub_issues, ["I_501"]);
        assert_eq!(snapshot.comments.len(), 6_000);
        println!("snapshot of 2,000 issues, 2,000 items and 6,000 comments: {elapsed:?}");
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
                projects: vec![],
            })
            .await
            .unwrap();
        engine.advance(Attention::Focused).await;
        engine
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
