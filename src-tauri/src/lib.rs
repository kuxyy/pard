//! The app: exposes the engine as typed IPC commands and events (architecture rule 4), keeps the
//! token in the OS keychain and drives the engine's time with the `advance` loop.
//! No business rules and no SQL here; those live in the engine.

mod actions;
mod coded_error;
mod comments;
#[cfg(target_os = "linux")]
mod display;
mod inbox;
mod keychain;
mod links;
mod pard_projects;
mod planning;
mod planning_copy;
mod project_sync;
mod prs;
mod releases;
mod saved_views;
mod sync_loop;
mod update;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use engine::clock::{Clock, SystemClock};
use engine::github::real::RealGithub;
use engine::github::real::auth::{DeviceCode, Grant, SignIn, Token};
use engine::model::RepoRef;
use engine::{Advanced, Attention, Engine, InitialPhase, InitialRead, Sources};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_opener::OpenerExt;
use tauri_specta::Event;
use tokio::sync::{Mutex, Notify};

use sync_loop::{AfterRefresh, Next, Refreshed};

/// What the window shows before any data exists.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AppInfo {
    pub name: String,
    pub header: String,
    pub version: String,
}

/// Example command: proves the typed IPC end to end.
#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        name: "pard".to_string(),
        header: "less noise. more progress.".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// What the user sees while signing in: the code is already in the clipboard and the page is
/// open in the browser (PRD › Sign-in).
#[derive(Debug, Clone, Serialize, Type)]
pub struct DeviceCodeView {
    pub user_code: String,
    pub verification_uri: String,
    /// False when the clipboard refused; the code is shown anyway.
    pub copied: bool,
}

/// Repositories as `owner/name`.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SourcesView {
    pub repos: Vec<String>,
}

/// A repository the user can sync, as `owner/name`.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AvailableRepoView {
    pub full_name: String,
    pub private: bool,
    pub archived: bool,
}

/// Everything the sources picker offers. Nothing is chosen by default.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AvailableView {
    pub repos: Vec<AvailableRepoView>,
}

/// Sent when the user signs in or out, or when signing in fails.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct AuthChanged {
    pub signed_in: bool,
    /// Why signing in stopped, for the user.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum Entity {
    Issues,
    /// Issues whose sub-issues or dependencies changed: fetched as issues.
    Links,
    /// Issue comments written or edited: fetched as comments.
    Comments,
    /// Inbox rows whose thread, alert, read state or visibility changed.
    Inbox,
    /// Releases (drafts and published): fetched as releases (M10).
    Releases,
    /// Git tags: fetched as tags (M10).
    Tags,
    /// Repository milestones: fetched as milestones (M10).
    Milestones,
    /// Release comparison previews updated by `advance` (M10).
    ReleaseComparisons,
    /// Release generated notes updated by `advance` (M10).
    ReleaseNotes,
    ActionsWorkflows,
    ActionsRuns,
    ActionsCommands,
    ActionsTransitions,
    /// Pull requests read or updated, or whose checks, reviews or comments changed.
    PullRequests,
    /// Pard projects saved, deleted or reordered: fetched as the whole list, in order.
    PardProjects,
    /// What repositories offer to plan with, by `owner/name`.
    Planning,
    /// Where the pard projects are kept and how that stands: fetched as the whole view.
    ProjectSync,
    /// Saved views created, edited, pinned or deleted: fetched as the whole list, in order.
    SavedViews,
}

impl Entity {
    fn from_engine(entity: engine::Entity) -> Self {
        match entity {
            engine::Entity::Issues => Entity::Issues,
            engine::Entity::Links => Entity::Links,
            engine::Entity::Comments => Entity::Comments,
            engine::Entity::Inbox => Entity::Inbox,
            engine::Entity::Releases => Entity::Releases,
            engine::Entity::Tags => Entity::Tags,
            engine::Entity::Milestones => Entity::Milestones,
            engine::Entity::ReleaseComparisons => Entity::ReleaseComparisons,
            engine::Entity::ReleaseNotes => Entity::ReleaseNotes,
            engine::Entity::ActionsWorkflows => Entity::ActionsWorkflows,
            engine::Entity::ActionsRuns => Entity::ActionsRuns,
            engine::Entity::ActionsCommands => Entity::ActionsCommands,
            engine::Entity::ActionsTransitions => Entity::ActionsTransitions,
            engine::Entity::PullRequests => Entity::PullRequests,
            engine::Entity::PardProjects => Entity::PardProjects,
            engine::Entity::Planning => Entity::Planning,
            engine::Entity::ProjectSync => Entity::ProjectSync,
            engine::Entity::SavedViews => Entity::SavedViews,
        }
    }

    fn to_engine(self) -> engine::Entity {
        match self {
            Entity::Issues => engine::Entity::Issues,
            Entity::Links => engine::Entity::Links,
            Entity::Comments => engine::Entity::Comments,
            Entity::Inbox => engine::Entity::Inbox,
            Entity::Releases => engine::Entity::Releases,
            Entity::Tags => engine::Entity::Tags,
            Entity::Milestones => engine::Entity::Milestones,
            Entity::ReleaseComparisons => engine::Entity::ReleaseComparisons,
            Entity::ReleaseNotes => engine::Entity::ReleaseNotes,
            Entity::ActionsWorkflows => engine::Entity::ActionsWorkflows,
            Entity::ActionsRuns => engine::Entity::ActionsRuns,
            Entity::ActionsCommands => engine::Entity::ActionsCommands,
            Entity::ActionsTransitions => engine::Entity::ActionsTransitions,
            Entity::PullRequests => engine::Entity::PullRequests,
            Entity::PardProjects => engine::Entity::PardProjects,
            Entity::Planning => engine::Entity::Planning,
            Entity::ProjectSync => engine::Entity::ProjectSync,
            Entity::SavedViews => engine::Entity::SavedViews,
        }
    }
}

/// A theme created, duplicated or imported by the user, kept in `state.db` (ADR-0009).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct UserThemeView {
    pub name: String,
    pub kind: String,
    pub colors: std::collections::BTreeMap<String, String>,
    /// The inputs the theme generator made `colors` from; absent once a color is edited by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<ThemeGeneratorView>,
}

/// What the theme generator was given (`themes/generate.ts`); the engine only keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ThemeGeneratorView {
    pub base: String,
    pub accent: String,
    pub contrast: u8,
}

impl ThemeGeneratorView {
    fn from_engine(generator: engine::ThemeGenerator) -> Self {
        Self {
            base: generator.base,
            accent: generator.accent,
            contrast: generator.contrast,
        }
    }

    fn into_engine(self) -> engine::ThemeGenerator {
        engine::ThemeGenerator {
            base: self.base,
            accent: self.accent,
            contrast: self.contrast,
        }
    }
}

impl UserThemeView {
    fn from_engine(theme: engine::UserTheme) -> Self {
        Self {
            name: theme.name,
            kind: theme.kind,
            colors: theme.colors,
            generator: theme.generator.map(ThemeGeneratorView::from_engine),
        }
    }

    fn into_engine(self) -> engine::UserTheme {
        engine::UserTheme {
            name: self.name,
            kind: self.kind,
            colors: self.colors,
            generator: self.generator.map(ThemeGeneratorView::into_engine),
        }
    }
}

/// Appearance preferences: active theme, optional font overrides (`null` for each bundled
/// default) and user themes, kept in `state.db` (ADR-0009).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct AppearanceView {
    pub theme: String,
    pub ui_font: Option<String>,
    pub mono_font: Option<String>,
    pub themes: Vec<UserThemeView>,
}

impl AppearanceView {
    fn from_engine(appearance: engine::Appearance) -> Self {
        Self {
            theme: appearance.theme,
            ui_font: appearance.ui_font,
            mono_font: appearance.mono_font,
            themes: appearance
                .themes
                .into_iter()
                .map(UserThemeView::from_engine)
                .collect(),
        }
    }

    fn into_engine(self) -> engine::Appearance {
        engine::Appearance {
            theme: self.theme,
            ui_font: self.ui_font,
            mono_font: self.mono_font,
            themes: self
                .themes
                .into_iter()
                .map(UserThemeView::into_engine)
                .collect(),
        }
    }
}

/// How the UI draws priority (a preference kept by the engine).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum PriorityIconsView {
    Lines,
    Bars,
}

impl PriorityIconsView {
    fn from_engine(icons: engine::PriorityIcons) -> Self {
        match icons {
            engine::PriorityIcons::Lines => PriorityIconsView::Lines,
            engine::PriorityIcons::Bars => PriorityIconsView::Bars,
        }
    }

    fn to_engine(self) -> engine::PriorityIcons {
        match self {
            PriorityIconsView::Lines => engine::PriorityIcons::Lines,
            PriorityIconsView::Bars => engine::PriorityIcons::Bars,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum IssueStateView {
    Open,
    Closed,
}

impl IssueStateView {
    fn to_engine(self) -> engine::model::IssueState {
        match self {
            IssueStateView::Open => engine::model::IssueState::Open,
            IssueStateView::Closed => engine::model::IssueState::Closed,
        }
    }
}

/// An issue in the UI's store, keyed by `node_id`; people know it as `repo#number`. An issue
/// created in pard and not confirmed yet has the temporary `node_id` the UI gave it (`new-…`)
/// and number 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct IssueView {
    pub node_id: String,
    /// `owner/name`.
    pub repo: String,
    /// 0 until GitHub confirms an issue created in pard.
    pub number: u32,
    pub title: String,
    /// Markdown.
    pub body: String,
    pub state: IssueStateView,
    pub labels: Vec<LabelView>,
    pub assignees: Vec<AssigneeView>,
    /// GitHub's ISO 8601 UTC text.
    pub updated_at: String,
    /// `node_id`s.
    pub sub_issues: Vec<String>,
    /// `node_id`s.
    pub blocked_by: Vec<String>,
    /// Its status, priority, effort and milestone (ADR-0012).
    pub planning: planning::IssuePlanningView,
    /// The latest change made in pard to its title, body or state, or its creation, while it is
    /// not settled, or the last one GitHub refused.
    pub write: Option<ItemWriteView>,
}

/// An issue's label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct LabelView {
    pub name: String,
    /// Six hex digits without `#` (`d73a4a`); empty when GitHub sent none.
    pub color: String,
}

/// A user assigned to an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AssigneeView {
    pub login: String,
    /// Empty when GitHub sent none.
    pub avatar_url: String,
}

/// Available labels and assignable users of a repository (`owner/name`), for the label (`L`)
/// and assignee (`A`) pickers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct RepoIssueOptionsView {
    /// `owner/name`.
    pub repo: String,
    pub labels: Vec<LabelView>,
    pub assignees: Vec<AssigneeView>,
}

impl From<engine::model::RepoIssueOptions> for RepoIssueOptionsView {
    fn from(o: engine::model::RepoIssueOptions) -> Self {
        Self {
            repo: o.repo.full_name(),
            labels: o
                .labels
                .into_iter()
                .map(|l| LabelView {
                    name: l.name,
                    color: l.color,
                })
                .collect(),
            assignees: o
                .assignees
                .into_iter()
                .map(|a| AssigneeView {
                    login: a.login,
                    avatar_url: a.avatar_url,
                })
                .collect(),
        }
    }
}

/// Where the latest change made in pard to an issue stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "state")]
pub enum ItemWriteView {
    /// Not answered by GitHub yet.
    Pending,
    /// GitHub could not be reached; it is sent again later.
    Retrying { error: String },
    /// GitHub refused it, or changed the field first: the field shows GitHub's value again.
    Rejected { reason: String },
}

impl ItemWriteView {
    pub(crate) fn from_engine(write: engine::model::ItemWrite) -> Self {
        match write {
            engine::model::ItemWrite::Pending => ItemWriteView::Pending,
            engine::model::ItemWrite::Retrying { error } => ItemWriteView::Retrying { error },
            engine::model::ItemWrite::Rejected { reason } => ItemWriteView::Rejected { reason },
        }
    }
}

/// A comment on an issue. Its issue is `repo` and `issue_number`, so the UI finds it by key
/// (`owner/name#12`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CommentView {
    pub node_id: String,
    /// `owner/name`.
    pub repo: String,
    pub issue_number: u32,
    /// `ghost` when the account was deleted.
    pub author_login: String,
    /// Empty when GitHub sent none.
    pub author_avatar_url: String,
    /// Markdown.
    pub body: String,
    /// GitHub's ISO 8601 UTC text.
    pub created_at: String,
    pub updated_at: String,
    /// Where a post, edit or delete made in pard stands while it is not settled, or the last one
    /// GitHub refused.
    pub write: Option<comments::CommentWriteView>,
}

/// The store's entities: all of them from `snapshot`, the ids asked for from `fetch`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Type)]
pub struct SnapshotView {
    pub issues: Vec<IssueView>,
    /// The chosen repositories' issue comments, by issue and then oldest first.
    pub comments: Vec<CommentView>,
    /// Projected Inbox rows (GitHub threads and derived alerts), newest first.
    pub inbox: Vec<inbox::InboxItemView>,
    /// The chosen repositories' releases (drafts and published, M10).
    pub releases: Vec<releases::ReleaseView>,
    /// The chosen repositories' git tags resolved to commit OIDs (M10).
    pub tags: Vec<releases::TagView>,
    /// The chosen repositories' milestones (M10).
    pub milestones: Vec<releases::RepoMilestoneView>,
    /// Actions workflows for the chosen repositories.
    // Optional in the bindings so snapshots without Actions (older fixtures, other screens) stay
    // valid; the store reads a missing list as empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions_workflows: Vec<actions::ActionsWorkflowView>,
    /// Actions runs for the chosen repositories (never includes log text).
    // Optional in the bindings so snapshots without Actions (older fixtures, other screens) stay
    // valid; the store reads a missing list as empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions_runs: Vec<actions::ActionsRunView>,
    /// Actions command acceptance statuses (separate from run state).
    // Optional in the bindings so snapshots without Actions (older fixtures, other screens) stay
    // valid; the store reads a missing list as empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions_commands: Vec<actions::ActionsCommandStatusView>,
    /// Typed Actions run failure/stuck transitions for M8 Inbox.
    // Optional in the bindings so snapshots without Actions (older fixtures, other screens) stay
    // valid; the store reads a missing list as empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions_transitions: Vec<actions::ActionsRunTransitionView>,
    /// The chosen repositories' pull request summaries, closed and merged ones included.
    pub pull_requests: Vec<prs::PullRequestSummaryView>,
    /// The pard projects (ADR-0013), in the user's order.
    pub pard_projects: Vec<pard_projects::PardProjectView>,
    /// What each chosen repository offers to plan with, by `owner/name`.
    pub planning: Vec<planning::RepoPlanningView>,
    /// Where the pard projects are kept in a private repository, and how that stands (ADR-0013).
    pub project_sync: project_sync::ProjectSyncView,
    /// Saved views in `state.db`, in the user's order.
    #[serde(default)]
    pub saved_views: Vec<saved_views::SavedViewView>,
}

impl SnapshotView {
    fn from_engine(snapshot: engine::Snapshot) -> Self {
        SnapshotView {
            issues: snapshot
                .issues
                .into_iter()
                .map(|i| IssueView {
                    node_id: i.node_id,
                    repo: i.repo.full_name(),
                    number: u32::try_from(i.number).unwrap_or(u32::MAX),
                    title: i.title,
                    body: i.body,
                    state: match i.state {
                        engine::model::IssueState::Open => IssueStateView::Open,
                        engine::model::IssueState::Closed => IssueStateView::Closed,
                    },
                    labels: i
                        .labels
                        .into_iter()
                        .map(|l| LabelView {
                            name: l.name,
                            color: l.color,
                        })
                        .collect(),
                    assignees: i
                        .assignees
                        .into_iter()
                        .map(|a| AssigneeView {
                            login: a.login,
                            avatar_url: a.avatar_url,
                        })
                        .collect(),
                    updated_at: i.updated_at,
                    sub_issues: i.sub_issues,
                    blocked_by: i.blocked_by,
                    planning: i.planning.into(),
                    write: i.write.map(ItemWriteView::from_engine),
                })
                .collect(),
            comments: snapshot
                .comments
                .into_iter()
                .map(|c| CommentView {
                    write: snapshot
                        .comment_writes
                        .get(&c.node_id)
                        .cloned()
                        .map(comments::CommentWriteView::from_engine),
                    node_id: c.node_id,
                    repo: c.repo.full_name(),
                    issue_number: u32::try_from(c.issue_number).unwrap_or(u32::MAX),
                    author_login: c.author_login,
                    author_avatar_url: c.author_avatar_url,
                    body: c.body,
                    created_at: c.created_at,
                    updated_at: c.updated_at,
                })
                .collect(),
            inbox: snapshot
                .inbox
                .into_iter()
                .map(inbox::InboxItemView::from_engine)
                .collect(),
            releases: snapshot.releases.into_iter().map(Into::into).collect(),
            tags: snapshot.tags.into_iter().map(Into::into).collect(),
            milestones: snapshot.milestones.into_iter().map(Into::into).collect(),
            actions_workflows: snapshot
                .actions_workflows
                .into_iter()
                .map(actions::ActionsWorkflowView::from_engine)
                .collect(),
            actions_runs: snapshot
                .actions_runs
                .into_iter()
                .map(actions::ActionsRunView::from_engine)
                .collect(),
            actions_commands: snapshot
                .actions_commands
                .into_iter()
                .map(actions::ActionsCommandStatusView::from_engine)
                .collect(),
            actions_transitions: snapshot
                .actions_transitions
                .into_iter()
                .map(actions::ActionsRunTransitionView::from_engine)
                .collect(),
            planning: snapshot.planning.into_iter().map(Into::into).collect(),
            pull_requests: snapshot
                .pull_requests
                .into_iter()
                .map(prs::PullRequestSummaryView::from_engine)
                .collect(),
            pard_projects: snapshot
                .pard_projects
                .into_iter()
                .map(pard_projects::PardProjectView::from_engine)
                .collect(),
            project_sync: project_sync::ProjectSyncView::from_engine(snapshot.project_sync),
            saved_views: snapshot
                .saved_views
                .into_iter()
                .map(saved_views::SavedViewView::from_engine)
                .collect(),
        }
    }
}

/// `changed { entity, ids }` (architecture rule 5): the UI fetches the ids that changed.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct Changed {
    pub entity: Entity,
    pub ids: Vec<String>,
}

/// An issue created in pard took GitHub's `node_id`: the UI moves what pointed at the temporary
/// one (the open detail, the focus). Sent before the `changed` that removes the temporary one.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct IssueCreated {
    pub temporary_id: String,
    pub node_id: String,
}

/// After each `advance` that read something or failed: for the sync status in Settings.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct SyncStatus {
    pub rest_requests: u32,
    pub graphql_points: u32,
    /// For people: `issues of kuxyy/pard: …`.
    pub failures: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum InitialPhaseView {
    /// Never fully read and not being read now (not due yet, or its last try failed).
    Waiting,
    Reading,
    Done,
}

/// The first full read of one scope: `issues of kuxyy/pard`, `links of …`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct InitialReadView {
    pub what: String,
    pub phase: InitialPhaseView,
    /// Read so far in this run.
    pub pages: u32,
    /// `null` until GitHub says (issues: from the first page) or the last page arrives.
    pub pages_total: Option<u32>,
    pub items: u32,
}

/// While some source was never fully read: every scope's initial read, in the order of the
/// sources. Sent at the start of an `advance`, after each page and when a read ends; once every
/// scope is done, no more are sent.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct InitialReadProgress {
    pub reads: Vec<InitialReadView>,
}

impl InitialReadProgress {
    fn from_engine(reads: &[InitialRead]) -> Self {
        InitialReadProgress {
            reads: reads
                .iter()
                .map(|r| InitialReadView {
                    what: r.what.clone(),
                    phase: match r.phase {
                        InitialPhase::Waiting => InitialPhaseView::Waiting,
                        InitialPhase::Reading => InitialPhaseView::Reading,
                        InitialPhase::Done => InitialPhaseView::Done,
                    },
                    pages: r.pages,
                    pages_total: r.pages_total,
                    items: r.items,
                })
                .collect(),
        }
    }
}

/// Everything the commands and the loop share.
pub struct App {
    engine: Engine,
    github: Arc<RealGithub>,
    sign_in: SignIn,
    clock: SystemClock,
    token: Mutex<Option<Token>>,
    focused: AtomicBool,
    /// Wakes the loop early: a focus change, a sign-in, new sources.
    wake: Notify,
    /// Wakes the demand loop: a click asked for a read (`Engine::serve_demands`).
    demand_wake: Notify,
    /// Set to stop the wait for the permission to read Projects (`planning_copy`).
    project_access: Mutex<Option<Arc<AtomicBool>>>,
}

impl App {
    fn attention(&self) -> Attention {
        if self.focused.load(Ordering::Relaxed) {
            Attention::Focused
        } else {
            Attention::Background
        }
    }

    async fn signed_in(&self) -> bool {
        self.token.lock().await.is_some()
    }

    /// Keeps a new token: keychain first, so a crash cannot lose it.
    async fn accept(&self, token: Token) -> Result<(), String> {
        keychain::save(&token).map_err(|e| e.to_string())?;
        self.keep(token).await;
        Ok(())
    }

    /// Uses a new token from now on.
    async fn keep(&self, token: Token) {
        self.github.set_token(token.access_token.clone());
        *self.token.lock().await = Some(token);
        self.wake.notify_one();
    }

    async fn forget(&self) -> Result<(), String> {
        *self.token.lock().await = None;
        self.github.set_token(String::new());
        keychain::delete().map_err(|e| e.to_string())
    }

    /// Trades the refresh token for a new pair.
    async fn refresh(&self) -> Refreshed {
        let refresh_token = match self.token.lock().await.as_ref() {
            Some(Token {
                refresh_token: Some(r),
                ..
            }) => r.clone(),
            _ => return Refreshed::Refused,
        };
        let answer = self.sign_in.refresh(&refresh_token, self.clock.now()).await;
        let refreshed = sync_loop::refreshed(&answer);
        if let Ok(Grant::Granted(token)) = answer
            && let Err(e) = self.accept(token.clone()).await
        {
            // The old pair is already dead at GitHub: the new one is kept in memory only.
            eprintln!("pard: the renewed token was not stored: {e}");
            self.keep(token).await;
        }
        refreshed
    }

    /// Refreshes a token about to expire; `None` when it was not due.
    async fn refresh_if_due(&self) -> Option<Refreshed> {
        let due = self
            .token
            .lock()
            .await
            .as_ref()
            .is_some_and(|t| t.should_refresh(self.clock.now()));
        if due {
            Some(self.refresh().await)
        } else {
            None
        }
    }
}

/// Forgets a token GitHub refused and says why on the sign-in screen. Local data stays.
async fn sign_out_refused(app: &AppHandle) {
    let state = app.state::<App>();
    // The user signed out while GitHub was being asked: there is nothing to report.
    if !state.signed_in().await {
        return;
    }
    let problem = state.forget().await.err();
    let _sent = AuthChanged {
        signed_in: false,
        problem: Some(
            problem.unwrap_or_else(|| "GitHub refused the sign-in. Sign in again.".to_string()),
        ),
    }
    .emit(app);
}

#[tauri::command]
async fn auth_state(state: State<'_, App>) -> Result<bool, String> {
    Ok(state.signed_in().await)
}

/// Starts the device flow: copies the code, opens the browser and waits for the approval in
/// the background. `AuthChanged` says how it ended.
#[tauri::command]
async fn sign_in(app: AppHandle, state: State<'_, App>) -> Result<DeviceCodeView, String> {
    let code = state
        .sign_in
        .start(state.clock.now())
        .await
        .map_err(|e| e.to_string())?;
    let copied = app.clipboard().write_text(code.user_code.clone()).is_ok();
    // If the browser does not open, the page is shown for the user to open.
    let _opened = app
        .opener()
        .open_url(code.verification_uri.clone(), None::<&str>);
    let view = DeviceCodeView {
        user_code: code.user_code.clone(),
        verification_uri: code.verification_uri.clone(),
        copied,
    };
    tauri::async_runtime::spawn(wait_for_approval(app.clone(), code));
    Ok(view)
}

async fn wait_for_approval(app: AppHandle, code: DeviceCode) {
    let state = app.state::<App>();
    let mut interval = code.interval_ms;
    let problem = loop {
        tokio::time::sleep(Duration::from_millis(interval.unsigned_abs())).await;
        if state.clock.now() >= code.expires_at {
            break Some("The code expired. Start again.".to_string());
        }
        match state
            .sign_in
            .poll(&code.device_code, state.clock.now())
            .await
        {
            Ok(Grant::Pending) => {}
            Ok(Grant::SlowDown { interval_ms }) => interval = interval_ms,
            Ok(Grant::Granted(token)) => break state.accept(token).await.err(),
            Ok(Grant::Expired) => break Some("The code expired. Start again.".to_string()),
            Ok(Grant::Denied) => break Some("Access was denied on GitHub.".to_string()),
            Err(e) => break Some(e.to_string()),
        }
    };
    let signed_in = state.signed_in().await;
    let _sent = AuthChanged { signed_in, problem }.emit(&app);
}

#[tauri::command]
async fn sign_out(app: AppHandle, state: State<'_, App>) -> Result<(), String> {
    state.forget().await?;
    let _sent = AuthChanged {
        signed_in: false,
        problem: None,
    }
    .emit(&app);
    Ok(())
}

#[tauri::command]
async fn sources(state: State<'_, App>) -> Result<SourcesView, String> {
    let sources = state.engine.sources().map_err(|e| e.to_string())?;
    Ok(SourcesView {
        repos: sources.repos.iter().map(RepoRef::full_name).collect(),
    })
}

/// Asks GitHub what the user can sync: repositories most recently pushed first.
#[tauri::command]
async fn available_sources(state: State<'_, App>) -> Result<AvailableView, String> {
    let available = state.engine.available().await.map_err(|e| e.to_string())?;
    Ok(AvailableView {
        repos: available
            .repos
            .into_iter()
            .map(|r| AvailableRepoView {
                full_name: r.repo.full_name(),
                private: r.private,
                archived: r.archived,
            })
            .collect(),
    })
}

/// Everything the UI's store holds, from the cache, for the chosen sources (ADR-0006). Asked on
/// start and after the sources change; no network.
#[tauri::command]
async fn snapshot(state: State<'_, App>) -> Result<SnapshotView, String> {
    let snapshot = state.engine.snapshot().map_err(|e| e.to_string())?;
    Ok(SnapshotView::from_engine(snapshot))
}

/// The entities a `changed` event named, as they are now. An id missing from the answer left
/// the chosen sources: the store drops it.
#[tauri::command]
async fn fetch(
    state: State<'_, App>,
    entity: Entity,
    ids: Vec<String>,
) -> Result<SnapshotView, String> {
    let fetched = state
        .engine
        .fetch(entity.to_engine(), &ids)
        .map_err(|e| e.to_string())?;
    Ok(SnapshotView::from_engine(fetched))
}

#[tauri::command]
async fn priority_icons(state: State<'_, App>) -> Result<PriorityIconsView, String> {
    let icons = state.engine.priority_icons().map_err(|e| e.to_string())?;
    Ok(PriorityIconsView::from_engine(icons))
}

#[tauri::command]
async fn set_priority_icons(state: State<'_, App>, icons: PriorityIconsView) -> Result<(), String> {
    state
        .engine
        .set_priority_icons(icons.to_engine())
        .map_err(|e| e.to_string())
}

/// Active theme, optional UI/mono font overrides and user themes, from `state.db` (ADR-0009).
#[tauri::command]
async fn appearance(state: State<'_, App>) -> Result<AppearanceView, String> {
    let appearance = state.engine.appearance().map_err(|e| e.to_string())?;
    Ok(AppearanceView::from_engine(appearance))
}

/// Saves the active theme, optional UI/mono font overrides and user themes in `state.db`.
#[tauri::command]
async fn set_appearance(state: State<'_, App>, appearance: AppearanceView) -> Result<(), String> {
    state
        .engine
        .set_appearance(appearance.into_engine())
        .map_err(|e| e.to_string())
}

/// Installed font family names on this machine, sorted and deduplicated. Runs on a blocking
/// worker thread so the UI never stalls while font files are scanned.
#[tauri::command]
async fn system_fonts() -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(engine::system_fonts)
        .await
        .map_err(|e| e.to_string())
}

/// "Sync now" (Issue #33): makes the free `304`-probed reads due and wakes the `advance` loop,
/// so what an agent just opened shows in about a second. Rate-limit holds still apply, and a
/// refresh that finds nothing new spends nothing, so no `SyncStatus` follows it.
#[tauri::command]
async fn refresh_now(state: State<'_, App>) -> Result<(), String> {
    state.engine.refresh_now().await;
    state.wake.notify_one();
    Ok(())
}

#[tauri::command]
async fn set_sources(state: State<'_, App>, sources: SourcesView) -> Result<(), String> {
    let mut repos = Vec::new();
    for full_name in &sources.repos {
        let (owner, name) = full_name
            .split_once('/')
            .ok_or_else(|| format!("{full_name} is not owner/name"))?;
        repos.push(RepoRef::new(owner.trim(), name.trim()));
    }
    state
        .engine
        .set_sources(Sources { repos })
        .await
        .map_err(|e| e.to_string())?;
    state.wake.notify_one();
    Ok(())
}

/// Changes an issue's title, body or both (`null` leaves one as it is). Like `set_issue_field`:
/// never waits on GitHub, answers whether a change was queued, and fails with nothing queued
/// for an empty title or an issue GitHub does not have yet.
#[tauri::command]
async fn edit_issue(
    app: AppHandle,
    state: State<'_, App>,
    issue_id: String,
    title: Option<String>,
    body: Option<String>,
) -> Result<bool, String> {
    queued(
        &app,
        &state,
        engine::Action::EditIssue {
            issue_id,
            title,
            body,
        },
    )
}

/// Closes or reopens an issue. Like `edit_issue`.
#[tauri::command]
async fn set_issue_state(
    app: AppHandle,
    state: State<'_, App>,
    issue_id: String,
    issue_state: IssueStateView,
) -> Result<bool, String> {
    queued(
        &app,
        &state,
        engine::Action::SetIssueState {
            issue_id,
            state: issue_state.to_engine(),
        },
    )
}

/// Deletes an issue for good on GitHub. Like `edit_issue`: it leaves every list at once, and
/// a refusal (only a repository admin may delete an issue) brings it back with GitHub's reason.
#[tauri::command]
async fn delete_issue(
    app: AppHandle,
    state: State<'_, App>,
    issue_id: String,
) -> Result<bool, String> {
    queued(&app, &state, engine::Action::DeleteIssue { issue_id })
}

/// Adds and/or removes labels on one or many issues without touching their other labels.
/// Never waits on GitHub: the UI hears `changed` for the affected issues at once, and the
/// changes are sent in the background (ADR-0005), batched up to 20 per GraphQL request.
/// Answers whether any change was queued: `false` when every issue already shows the result.
/// Fails, with nothing queued, if any issue is unknown or not created on GitHub yet, or if a
/// label appears in both `add` and `remove`.
#[tauri::command]
async fn change_issue_labels(
    app: AppHandle,
    state: State<'_, App>,
    issue_ids: Vec<String>,
    add: Vec<String>,
    remove: Vec<String>,
) -> Result<bool, String> {
    queued(
        &app,
        &state,
        engine::Action::ChangeIssueLabels {
            issue_ids,
            add,
            remove,
        },
    )
}

/// Adds and/or removes assignees (by login) on one or many issues without touching their other
/// assignees. Never waits on GitHub: the UI hears `changed` for the affected issues at once,
/// and the changes are sent in the background (ADR-0005), batched up to 20 per GraphQL request.
/// Answers whether any change was queued: `false` when every issue already shows the result.
/// Fails, with nothing queued, if any issue is unknown or not created on GitHub yet, or if a
/// login appears in both `add` and `remove`.
#[tauri::command]
async fn change_issue_assignees(
    app: AppHandle,
    state: State<'_, App>,
    issue_ids: Vec<String>,
    add: Vec<String>,
    remove: Vec<String>,
) -> Result<bool, String> {
    queued(
        &app,
        &state,
        engine::Action::ChangeIssueAssignees {
            issue_ids,
            add,
            remove,
        },
    )
}

/// Available labels and assignable users for each repository in `repos` (`owner/name`).
/// Asked of GitHub once per repository per run (1 GraphQL point each, counted in the Budget)
/// and cached in memory thereafter.
#[tauri::command]
async fn repo_issue_options(
    state: State<'_, App>,
    repos: Vec<String>,
) -> Result<Vec<RepoIssueOptionsView>, String> {
    let mut parsed = Vec::with_capacity(repos.len());
    for full_name in &repos {
        let (owner, name) = full_name
            .split_once('/')
            .ok_or_else(|| format!("{full_name} is not owner/name"))?;
        parsed.push(RepoRef::new(owner.trim(), name.trim()));
    }
    state
        .engine
        .repo_options(&parsed)
        .await
        .map(|list| list.into_iter().map(RepoIssueOptionsView::from).collect())
        .map_err(|e| e.to_string())
}

/// Creates an issue in `repo` (`owner/name`). The UI
/// names it with `temporary_id` (`new-` and letters, digits, `-` or `_`): the issue shows at once
/// under that id with number 0, and `issueCreated` tells when it has GitHub's. `replaces` names
/// a refused new issue it is made again from: that one leaves in the same step. Fails, with
/// nothing queued, for an empty title, a used or malformed id, or a
/// `replaces` that is not a refused new issue.
#[tauri::command]
#[expect(clippy::too_many_arguments, reason = "one argument per IPC parameter")]
async fn create_issue(
    app: AppHandle,
    state: State<'_, App>,
    temporary_id: String,
    repo: String,
    title: String,
    body: String,
    planning: planning::NewIssuePlanningView,
    labels: Vec<String>,
    replaces: Option<String>,
) -> Result<(), String> {
    let (owner, name) = repo
        .split_once('/')
        .ok_or_else(|| format!("{repo} is not owner/name"))?;
    queued(
        &app,
        &state,
        engine::Action::CreateIssue {
            temporary_id,
            repo: RepoRef::new(owner, name),
            title,
            body,
            planning: planning.into(),
            labels,
            replaces,
        },
    )
    .map(|_| ())
}

/// A new issue GitHub refused, as it was made: for the new-issue form, which opens again with
/// it so it can be corrected and created again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct RefusedCreateView {
    /// `owner/name`.
    pub repo: String,
    pub title: String,
    pub body: String,
    /// What was picked for its own planning, and its labels.
    pub planning: planning::NewIssuePlanningView,
    pub labels: Vec<String>,
    /// GitHub's reason.
    pub reason: String,
}

impl From<engine::RefusedCreate> for RefusedCreateView {
    fn from(r: engine::RefusedCreate) -> Self {
        Self {
            repo: r.repo.full_name(),
            title: r.title,
            body: r.body,
            planning: r.planning.into(),
            labels: r.labels,
            reason: r.reason,
        }
    }
}

/// The new issue `issue_id` as it was made, if GitHub refused its create; `null` otherwise.
#[tauri::command]
async fn refused_create(
    state: State<'_, App>,
    issue_id: String,
) -> Result<Option<RefusedCreateView>, String> {
    state
        .engine
        .refused_create(&issue_id)
        .map(|r| r.map(RefusedCreateView::from))
        .map_err(|e| e.to_string())
}

/// Discards a new issue GitHub refused, with its text. The UI hears `changed` for it. Fails,
/// with nothing changed, for an issue that is not a refused new one.
#[tauri::command]
async fn discard_issue(
    app: AppHandle,
    state: State<'_, App>,
    issue_id: String,
) -> Result<(), String> {
    queued(&app, &state, engine::Action::DiscardCreate { issue_id }).map(|_| ())
}

/// The repository the last issue created in pard went to (`owner/name`), if any.
#[tauri::command]
async fn last_issue_repo(state: State<'_, App>) -> Result<Option<String>, String> {
    state
        .engine
        .last_issue_repo()
        .map(|r| r.map(|r| r.full_name()))
        .map_err(|e| e.to_string())
}

/// Runs an action: on a change, the UI hears `changed` at once and the Sender wakes.
pub(crate) fn queued(app: &AppHandle, state: &App, action: engine::Action) -> Result<bool, String> {
    let changed = state.engine.execute(action).map_err(|e| e.to_string())?;
    if changed.is_empty() {
        return Ok(false);
    }
    emit_changed(app, &changed);
    // The Sender runs in `advance`.
    state.wake.notify_one();
    Ok(true)
}

pub(crate) fn emit_changed(app: &AppHandle, changed: &engine::Changed) {
    releases::emit_events(app, changed);
    for created in &changed.created {
        let _sent = IssueCreated {
            temporary_id: created.temporary_id.clone(),
            node_id: created.node_id.clone(),
        }
        .emit(app);
    }
    for (entity, ids) in changed.by_entity() {
        let _sent = Changed {
            entity: Entity::from_engine(entity),
            ids: ids.to_vec(),
        }
        .emit(app);
    }
}

fn report(app: &AppHandle, advanced: &Advanced) {
    emit_changed(app, &advanced.changed);
    let did_something =
        advanced.spent != engine::github::Usage::NONE || !advanced.failed.is_empty();
    if did_something {
        let _sent = SyncStatus {
            rest_requests: advanced.spent.rest_requests,
            graphql_points: advanced.spent.graphql_points,
            failures: advanced
                .failed
                .iter()
                .map(|f| {
                    let why = match &f.cause {
                        engine::FailureCause::Github(e) => e.to_string(),
                        engine::FailureCause::Storage(e) => e.clone(),
                    };
                    format!("{}: {why}", f.what)
                })
                .collect(),
        }
        .emit(app);
    }
}

/// The `advance` loop. Sleeps while signed out; otherwise advances, reports and sleeps until
/// `next_wake` or until something wakes it.
async fn run_loop(app: AppHandle) {
    let state = app.state::<App>();
    let progress_app = app.clone();
    state
        .engine
        .on_initial_read(Arc::new(move |reads: &[InitialRead]| {
            let _sent = InitialReadProgress::from_engine(reads).emit(&progress_app);
        }))
        .await;
    let mut just_refreshed = false;
    // Refreshes in a row that could not reach GitHub, for the backoff.
    let mut unreachable = 0_u32;
    loop {
        if !state.signed_in().await {
            unreachable = 0;
            state.wake.notified().await;
            continue;
        }
        match state.refresh_if_due().await {
            Some(Refreshed::Refused) => {
                sign_out_refused(&app).await;
                continue;
            }
            Some(Refreshed::Renewed) => unreachable = 0,
            // The access token still has minutes left.
            Some(Refreshed::Unreachable) | None => {}
        }
        let advanced = state.engine.advance(state.attention()).await;
        report(&app, &advanced);
        if state.engine.has_pending_demands() {
            state.demand_wake.notify_one();
        }
        match sync_loop::after_advance(&advanced, state.clock.now(), just_refreshed) {
            Next::Sleep { ms } => {
                just_refreshed = false;
                sleep_or_wake(&state, ms).await;
            }
            Next::Refresh => {
                let refreshed = state.refresh().await;
                unreachable = match refreshed {
                    Refreshed::Unreachable => unreachable.saturating_add(1),
                    Refreshed::Renewed | Refreshed::Refused => 0,
                };
                match sync_loop::after_refresh(refreshed, unreachable) {
                    AfterRefresh::Advance => just_refreshed = true,
                    AfterRefresh::SignOut => sign_out_refused(&app).await,
                    AfterRefresh::Wait { ms } => sleep_or_wake(&state, ms).await,
                }
            }
            Next::SignOut => {
                just_refreshed = false;
                sign_out_refused(&app).await;
            }
        }
    }
}

/// Sleeps this long, unless a focus change or an action wakes the loop first.
async fn sleep_or_wake(state: &App, ms: i64) {
    tokio::select! {
        () = tokio::time::sleep(Duration::from_millis(ms.unsigned_abs())) => {}
        () = state.wake.notified() => {}
    }
}

/// The demand loop: serves the reads that clicks asked for as soon as they arrive, apart from
/// the `advance` loop, so a click never waits for a cycle of reads (architecture rule 10).
async fn demand_loop(app: AppHandle) {
    let state = app.state::<App>();
    loop {
        if !state.signed_in().await {
            state.demand_wake.notified().await;
            continue;
        }
        let served = state.engine.serve_demands().await;
        report(
            &app,
            &Advanced {
                next_wake: served.next_wake.unwrap_or(state.clock.now()),
                spent: served.spent,
                changed: served.changed,
                failed: served.failed,
            },
        );
        match served.next_wake {
            Some(wake) => {
                let ms = (wake.0 - state.clock.now().0).clamp(0, 300_000);
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_millis(ms.unsigned_abs())) => {}
                    () = state.demand_wake.notified() => {}
                }
            }
            None => state.demand_wake.notified().await,
        }
    }
}

/// Every command and event the UI may use. The TypeScript bindings are generated from this.
pub fn ipc() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .commands(tauri_specta::collect_commands![
            app_info,
            auth_state,
            sign_in,
            sign_out,
            sources,
            set_sources,
            available_sources,
            snapshot,
            fetch,
            priority_icons,
            set_priority_icons,
            appearance,
            set_appearance,
            system_fonts,
            edit_issue,
            set_issue_state,
            update::check_update,
            update::apply_update,
            delete_issue,
            planning::set_issue_planning,
            planning_copy::copyable_projects,
            planning_copy::preview_planning_copy,
            planning_copy::copy_planning,
            planning_copy::allow_project_access,
            planning_copy::cancel_project_access,
            change_issue_labels,
            change_issue_assignees,
            repo_issue_options,
            create_issue,
            refused_create,
            discard_issue,
            last_issue_repo,
            refresh_now,
            comments::viewer,
            comments::comment_draft,
            comments::set_comment_draft,
            comments::post_comment,
            comments::edit_comment,
            comments::delete_comment,
            links::open_on_github,
            links::copy_text,
            inbox::mark_inbox_read,
            inbox::mark_inbox_done,
            inbox::snooze_inbox,
            inbox::unsnooze_inbox,
            inbox::mute_inbox,
            inbox::unmute_inbox,
            releases::request_release_comparison,
            releases::get_release_comparison,
            releases::request_release_notes,
            releases::cancel_release_notes,
            releases::get_release_notes,
            releases::local_release_drafts,
            releases::save_local_release_draft,
            releases::create_release_draft,
            releases::edit_release_draft,
            releases::publish_release,
            releases::discard_release_draft,
            actions::actions_request_run_detail,
            actions::actions_request_log_tail,
            actions::actions_request_dispatch_schema,
            actions::actions_run_detail,
            actions::actions_dispatch_schema,
            actions::actions_dispatch_workflow,
            actions::actions_rerun_workflow_run,
            actions::actions_cancel_workflow_run,
            pard_projects::save_pard_project,
            pard_projects::delete_pard_project,
            pard_projects::reorder_pard_projects,
            saved_views::save_saved_view,
            saved_views::set_saved_view_pinned,
            saved_views::delete_saved_view,
            saved_views::sidebar_preferences,
            saved_views::set_sidebar_preferences,
            project_sync::enable_project_sync,
            project_sync::disable_project_sync,
            prs::pr_detail,
            prs::request_pr_detail,
            prs::request_pr_detail_all,
            prs::set_visible_prs,
            prs::set_known_agents,
            prs::pr_checks,
            prs::pr_comment_draft,
            prs::set_pr_comment_draft,
            prs::pr_review_draft,
            prs::set_pr_review_draft,
            prs::post_pr_comment,
            prs::submit_pr_review,
            prs::set_pr_draft,
            prs::edit_pr,
            prs::retry_failed_check,
            prs::merge_pr,
            prs::delete_pr_branch,
            prs::request_pr_reviewer
        ])
        .events(tauri_specta::collect_events![
            AuthChanged,
            Changed,
            SyncStatus,
            InitialReadProgress,
            IssueCreated,
            releases::ReleaseCreatedEvent
        ])
}

/// Where the generated bindings live, relative to this crate.
pub const BINDINGS_PATH: &str = "../ui/src/ipc/bindings.ts";

/// Writes the TypeScript bindings. CI runs this and fails if the committed file differs.
pub fn export_bindings(path: &std::path::Path) -> Result<(), String> {
    ipc()
        .export(specta_typescript::Typescript::default(), path)
        .map_err(|e| e.to_string())
}

pub fn run() -> Result<(), tauri::Error> {
    let ipc = ipc();
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Updates::default())
        .invoke_handler(ipc.invoke_handler())
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(focused) = event {
                let state = window.state::<App>();
                state.focused.store(*focused, Ordering::Relaxed);
                // Focusing makes stale sources due at once (ADR-0004 point 2).
                if *focused {
                    state.wake.notify_one();
                }
            }
        })
        .setup(move |app| {
            ipc.mount_events(app)?;
            #[cfg(target_os = "linux")]
            if let Some(window) = app.get_webview_window("main") {
                display::configure_or_log(
                    || display::configure(&window),
                    |message| eprintln!("pard: {message}"),
                );
            }
            let token = keychain::load()?;
            let github = Arc::new(RealGithub::new(
                token
                    .as_ref()
                    .map(|t| t.access_token.clone())
                    .unwrap_or_default(),
            ));
            let data_dir = app.path().app_data_dir()?.join("default");
            let deps = engine::Deps {
                github: github.clone(),
                clock: Arc::new(SystemClock),
            };
            let engine = Engine::open(engine::Config { data_dir }, deps)?;
            app.manage(App {
                engine,
                github,
                sign_in: SignIn::new(),
                clock: SystemClock,
                token: Mutex::new(token),
                focused: AtomicBool::new(true),
                wake: Notify::new(),
                demand_wake: Notify::new(),
                project_access: Mutex::new(None),
            });
            tauri::async_runtime::spawn(run_loop(app.handle().clone()));
            tauri::async_runtime::spawn(demand_loop(app.handle().clone()));
            Ok(())
        })
        .run(tauri::generate_context!())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regenerates the bindings. CI then runs `git diff --exit-code ui/src/ipc`.
    #[test]
    fn export_typescript_bindings() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(BINDINGS_PATH);
        export_bindings(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("appInfo"),
            "the example command is in the bindings"
        );
        for name in [
            "signIn",
            "setSources",
            "availableSources",
            "snapshot",
            "fetch",
            "authChanged",
            "changed",
            "syncStatus",
            "initialReadProgress",
            "editIssue",
            "setIssueState",
            "createIssue",
            "lastIssueRepo",
            "issueCreated",
            "refusedCreate",
            "discardIssue",
            "refreshNow",
        ] {
            assert!(text.contains(name), "{name} is in the bindings");
        }
    }

    #[test]
    fn the_initial_read_reaches_the_ui_as_is() {
        let progress = InitialReadProgress::from_engine(&[
            InitialRead {
                what: "issues of kuxyy/pard".into(),
                phase: InitialPhase::Reading,
                pages: 2,
                pages_total: Some(5),
                items: 200,
            },
            InitialRead {
                what: "links of kuxyy/pard".into(),
                phase: InitialPhase::Waiting,
                pages: 0,
                pages_total: None,
                items: 0,
            },
        ]);
        assert_eq!(
            progress.reads,
            [
                InitialReadView {
                    what: "issues of kuxyy/pard".into(),
                    phase: InitialPhaseView::Reading,
                    pages: 2,
                    pages_total: Some(5),
                    items: 200,
                },
                InitialReadView {
                    what: "links of kuxyy/pard".into(),
                    phase: InitialPhaseView::Waiting,
                    pages: 0,
                    pages_total: None,
                    items: 0,
                },
            ]
        );
    }

    fn issue(n: u64) -> engine::model::Issue {
        engine::model::Issue {
            node_id: format!("I_{n}"),
            repo: RepoRef::new("kuxyy", "pard"),
            number: n,
            title: format!("Issue {n}"),
            body: "A paragraph of an issue body, about eighty characters long, repeated. "
                .repeat(14),
            state: engine::model::IssueState::Closed,
            labels: vec![engine::model::Label {
                name: "bug".into(),
                color: "d73a4a".into(),
            }],
            assignees: vec![engine::model::Assignee {
                login: "kuxyy".into(),
                avatar_url: "https://avatars.githubusercontent.com/u/1".into(),
            }],
            updated_at: "2026-12-09T00:00:00Z".into(),
            sub_issues: vec![format!("I_{}", n + 1)],
            blocked_by: vec![],
            planning: engine::planning::IssuePlanning {
                priority: Some("High".into()),
                ..Default::default()
            },
            write: None,
        }
    }

    #[test]
    fn the_snapshot_reaches_the_ui_as_the_engine_read_it() {
        let view = SnapshotView::from_engine(engine::Snapshot {
            issues: vec![issue(7)],
            inbox: vec![engine::inbox::InboxItem {
                key: "alert:check_failed:PR_1:abc:1".into(),
                state_key: "local:check_failed:PR_1".into(),
                thread_id: None,
                source: engine::inbox::InboxSource::PullRequestCheck,
                repo: engine::model::RepoRef::new("kuxyy", "pard"),
                repo_id: Some("R_1".into()),
                reason: engine::inbox::InboxReason::CheckFailed,
                title: "Fix the list".into(),
                detail: Some("test / unit".into()),
                event_time: "2026-12-09T12:00:00Z".into(),
                revision: "2026-12-09T12:00:00Z".into(),
                unread: true,
                target: Some(engine::inbox::InboxTarget::PullRequestChecks {
                    repo: engine::model::RepoRef::new("kuxyy", "pard"),
                    repo_id: Some("R_1".into()),
                    pr_id: Some("PR_1".into()),
                    number: 12,
                    head_oid: "abc".into(),
                    check_id: None,
                    job_id: Some(99),
                }),
                visibility: engine::inbox::InboxVisibility::Snoozed {
                    until_ms: 1_765_281_600_000,
                },
                write: None,
            }],
            comments: vec![engine::model::Comment {
                node_id: "IC_1".into(),
                database_id: 1,
                repo: engine::model::RepoRef::new("kuxyy", "pard"),
                issue_number: 7,
                author_login: "octo".into(),
                author_avatar_url: "https://avatars.githubusercontent.com/u/2".into(),
                body: "Looks good".into(),
                created_at: "2026-12-09T10:00:00Z".into(),
                updated_at: "2026-12-09T11:00:00Z".into(),
            }],
            comment_writes: Default::default(),
            planning: vec![engine::planning::RepoPlanning {
                repo: RepoRef::new("kuxyy", "pard"),
                in_organization: false,
                statuses: vec![engine::planning::StatusOption {
                    id: "IS_kgAC".into(),
                    name: "Backlog".into(),
                    category: engine::planning::StatusCategory::Backlog,
                }],
                priority: None,
                effort: None,
            }],
            ..engine::Snapshot::default()
        });
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "issues": [{
                    "node_id": "I_7",
                    "repo": "kuxyy/pard",
                    "number": 7,
                    "title": "Issue 7",
                    "body": issue(7).body,
                    "state": "Closed",
                    "labels": [{"name": "bug", "color": "d73a4a"}],
                    "assignees": [{
                        "login": "kuxyy",
                        "avatar_url": "https://avatars.githubusercontent.com/u/1",
                    }],
                    "updated_at": "2026-12-09T00:00:00Z",
                    "sub_issues": ["I_8"],
                    "blocked_by": [],
                    "planning": {
                        "status": null,
                        "priority": "High",
                        "effort": null,
                        "milestone": null,
                    },
                    "write": null,
                }],
                "comments": [{
                    "node_id": "IC_1",
                    "repo": "kuxyy/pard",
                    "issue_number": 7,
                    "author_login": "octo",
                    "author_avatar_url": "https://avatars.githubusercontent.com/u/2",
                    "body": "Looks good",
                    "created_at": "2026-12-09T10:00:00Z",
                    "updated_at": "2026-12-09T11:00:00Z",
                    "write": null,
                }],
                "inbox": [{
                    "key": "alert:check_failed:PR_1:abc:1",
                    "state_key": "local:check_failed:PR_1",
                    "thread_id": null,
                    "source": "PullRequestCheck",
                    "repo": "kuxyy/pard",
                    "repo_id": "R_1",
                    "reason": "check_failed",
                    "title": "Fix the list",
                    "detail": "test / unit",
                    "event_time": "2026-12-09T12:00:00Z",
                    "revision": "2026-12-09T12:00:00Z",
                    "unread": true,
                    "target": {
                        "kind": "PullRequestChecks",
                        "repo": "kuxyy/pard",
                        "repo_id": "R_1",
                        "pr_id": "PR_1",
                        "number": 12,
                        "head_oid": "abc",
                        "check_id": null,
                        "job_id": "99",
                    },
                    "visibility": {"kind": "Snoozed", "until": "2025-12-09T12:00:00Z"},
                    "write": null,
                }],
                "releases": [],
                "tags": [],
                "milestones": [],
                "pull_requests": [],
                "pard_projects": [],
                "planning": [{
                    "repo": "kuxyy/pard",
                    "in_organization": false,
                    "statuses": [{"id": "IS_kgAC", "name": "Backlog", "category": "Backlog"}],
                    "priority": null,
                    "effort": null,
                }],
                "project_sync": {"repo": null, "status": {"state": "off"}},
                "saved_views": [],
            })
        );
    }

    #[test]
    fn an_issues_write_state_reaches_the_ui_tagged() {
        use engine::model::ItemWrite;
        let cases = [
            (ItemWrite::Pending, serde_json::json!({"state": "Pending"})),
            (
                ItemWrite::Retrying {
                    error: "offline".into(),
                },
                serde_json::json!({"state": "Retrying", "error": "offline"}),
            ),
            (
                ItemWrite::Rejected {
                    reason: "no access".into(),
                },
                serde_json::json!({"state": "Rejected", "reason": "no access"}),
            ),
        ];
        for (write, json) in cases {
            let mut written = issue(7);
            written.write = Some(write);
            let view = SnapshotView::from_engine(engine::Snapshot {
                issues: vec![written],
                ..engine::Snapshot::default()
            });
            assert_eq!(serde_json::to_value(&view.issues[0].write).unwrap(), json);
        }
    }

    #[test]
    fn a_refused_create_reaches_the_form_with_its_picks() {
        let view = RefusedCreateView::from(engine::RefusedCreate {
            repo: RepoRef::new("kuxyy", "pard"),
            title: "Crash".into(),
            body: "Steps".into(),
            planning: engine::NewIssuePlanning {
                status: Some("In progress".into()),
                effort: Some("Small".into()),
                ..Default::default()
            },
            labels: vec!["bug".into()],
            reason: "Issues are disabled".into(),
        });
        assert_eq!(
            view,
            RefusedCreateView {
                repo: "kuxyy/pard".into(),
                title: "Crash".into(),
                body: "Steps".into(),
                planning: planning::NewIssuePlanningView {
                    status: Some("In progress".into()),
                    effort: Some("Small".into()),
                    ..Default::default()
                },
                labels: vec!["bug".into()],
                reason: "Issues are disabled".into(),
            }
        );
    }

    #[test]
    fn appearance_view_maps_to_the_engine_and_serializes_ipc_shape() {
        let mut colors = std::collections::BTreeMap::new();
        colors.insert("bg/app".into(), "#10141C".into());
        colors.insert("text/primary".into(), "#BFBDB6".into());
        let view = AppearanceView {
            theme: "Custom".into(),
            ui_font: Some("Inter".into()),
            mono_font: None,
            themes: vec![UserThemeView {
                name: "Custom".into(),
                kind: "dark".into(),
                colors,
                generator: None,
            }],
        };
        assert_eq!(
            AppearanceView::from_engine(view.clone().into_engine()),
            view
        );
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            serde_json::json!({
                "theme": "Custom",
                "ui_font": "Inter",
                "mono_font": null,
                "themes": [
                    {
                        "name": "Custom",
                        "kind": "dark",
                        "colors": {
                            "bg/app": "#10141C",
                            "text/primary": "#BFBDB6"
                        }
                    }
                ]
            })
        );

        let mut generated = view;
        generated.themes[0].generator = Some(ThemeGeneratorView {
            base: "#10141C".into(),
            accent: "#6B57D6".into(),
            contrast: 72,
        });
        assert_eq!(
            AppearanceView::from_engine(generated.clone().into_engine()),
            generated
        );
        assert_eq!(
            serde_json::to_value(&generated.themes[0].generator).unwrap(),
            serde_json::json!({ "base": "#10141C", "accent": "#6B57D6", "contrast": 72 })
        );
    }

    #[test]
    fn repo_issue_options_map_to_the_ui_view() {
        let view = RepoIssueOptionsView::from(engine::model::RepoIssueOptions {
            repo: RepoRef::new("kuxyy", "pard"),
            labels: vec![engine::model::Label {
                name: "bug".into(),
                color: "d73a4a".into(),
            }],
            assignees: vec![engine::model::Assignee {
                login: "kuxyy".into(),
                avatar_url: "https://avatars.githubusercontent.com/u/1".into(),
            }],
        });
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            serde_json::json!({
                "repo": "kuxyy/pard",
                "labels": [{ "name": "bug", "color": "d73a4a" }],
                "assignees": [{ "login": "kuxyy", "avatar_url": "https://avatars.githubusercontent.com/u/1" }],
            })
        );
    }

    /// Every IPC entity, in declaration order. `listed_at` fails to compile when a variant is
    /// added without being listed here.
    const ALL_ENTITIES: [Entity; 18] = [
        Entity::Issues,
        Entity::Links,
        Entity::Comments,
        Entity::Inbox,
        Entity::Releases,
        Entity::Tags,
        Entity::Milestones,
        Entity::ReleaseComparisons,
        Entity::ReleaseNotes,
        Entity::ActionsWorkflows,
        Entity::ActionsRuns,
        Entity::ActionsCommands,
        Entity::ActionsTransitions,
        Entity::PullRequests,
        Entity::PardProjects,
        Entity::Planning,
        Entity::ProjectSync,
        Entity::SavedViews,
    ];

    fn listed_at(entity: Entity) -> usize {
        match entity {
            Entity::Issues => 0,
            Entity::Links => 1,
            Entity::Comments => 2,
            Entity::Inbox => 3,
            Entity::Releases => 4,
            Entity::Tags => 5,
            Entity::Milestones => 6,
            Entity::ReleaseComparisons => 7,
            Entity::ReleaseNotes => 8,
            Entity::ActionsWorkflows => 9,
            Entity::ActionsRuns => 10,
            Entity::ActionsCommands => 11,
            Entity::ActionsTransitions => 12,
            Entity::PullRequests => 13,
            Entity::PardProjects => 14,
            Entity::Planning => 15,
            Entity::ProjectSync => 16,
            Entity::SavedViews => 17,
        }
    }

    #[test]
    fn every_changed_entity_maps_to_the_engine_and_back() {
        for (index, entity) in ALL_ENTITIES.into_iter().enumerate() {
            assert_eq!(
                listed_at(entity),
                index,
                "{entity:?} is listed out of place"
            );
            assert_eq!(Entity::from_engine(entity.to_engine()), entity);
            // Same name on both sides: a swapped pair of arms would still round-trip.
            assert_eq!(format!("{entity:?}"), format!("{:?}", entity.to_engine()));
            // What the UI sends back in `fetch` is the same name.
            let json = serde_json::to_string(&entity).unwrap();
            assert_eq!(json, format!("\"{entity:?}\""));
            assert_eq!(serde_json::from_str::<Entity>(&json).unwrap(), entity);
        }
    }

    /// ADR-0006: the initial load must fit in 1 s with 2,000 issues. The IPC sends JSON; this
    /// measures turning the snapshot into it. Run with `--release -- --nocapture` for the number.
    #[test]
    fn the_snapshot_of_2000_issues_serializes_well_under_a_second() {
        let snapshot = engine::Snapshot {
            issues: (1..=2_000).map(issue).collect(),
            inbox: Vec::new(),
            comments: (1..=6_000)
                .map(|id| engine::model::Comment {
                    node_id: format!("IC_{id}"),
                    database_id: id,
                    repo: engine::model::RepoRef::new("kuxyy", "pard"),
                    issue_number: id % 2_000 + 1,
                    author_login: "octo".into(),
                    author_avatar_url: "https://avatars.githubusercontent.com/u/2".into(),
                    body: "A comment of about two hundred characters, as agents write them. "
                        .repeat(3),
                    created_at: "2026-12-09T10:00:00Z".into(),
                    updated_at: "2026-12-09T10:00:00Z".into(),
                })
                .collect(),
            comment_writes: Default::default(),
            ..engine::Snapshot::default()
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "measures real elapsed time, not the app's clock"
        )]
        let started = std::time::Instant::now();
        let json = serde_json::to_string(&SnapshotView::from_engine(snapshot)).unwrap();
        let elapsed = started.elapsed();
        println!(
            "snapshot of 2,000 issues and 6,000 comments as JSON: {} KiB in {elapsed:?}",
            json.len() / 1024
        );
        assert!(elapsed.as_millis() < 1_000, "{elapsed:?}");
    }
}
