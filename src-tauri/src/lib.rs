//! The app: exposes the engine as typed IPC commands and events (architecture rule 4), keeps the
//! token in the OS keychain and drives the engine's time with the `advance` loop.
//! No business rules and no SQL here; those live in the engine.

mod actions;
mod comments;
mod inbox;
mod keychain;
mod links;
mod pard_projects;
mod planning;
mod planning_copy;
mod project_sync;
mod projects;
mod prs;
mod releases;
mod sync_loop;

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

use sync_loop::Next;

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

/// Repositories as `owner/name`, Projects by `node_id` with their title.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SourcesView {
    pub repos: Vec<String>,
    pub projects: Vec<ProjectSourceView>,
}

/// A chosen Project. `title` is the one the picker showed, or the one read from GitHub; empty
/// while unknown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ProjectSourceView {
    pub id: String,
    pub title: String,
}

/// A repository the user can sync, as `owner/name`.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AvailableRepoView {
    pub full_name: String,
    pub private: bool,
    pub archived: bool,
}

/// A Project the user can sync.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AvailableProjectView {
    pub id: String,
    pub title: String,
    pub owner: String,
    pub closed: bool,
    /// The first 20 repositories linked to it, `owner/name`.
    pub repositories: Vec<String>,
}

/// Everything the sources picker offers. Nothing is chosen by default.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AvailableView {
    pub repos: Vec<AvailableRepoView>,
    pub projects: Vec<AvailableProjectView>,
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
    ProjectItems,
    /// Issues whose sub-issues or dependencies changed: fetched as issues.
    Links,
    /// Projects whose title, fields or mapping changed: fetched as Projects.
    Projects,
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
}

impl Entity {
    fn from_engine(entity: engine::Entity) -> Self {
        match entity {
            engine::Entity::Issues => Entity::Issues,
            engine::Entity::ProjectItems => Entity::ProjectItems,
            engine::Entity::Links => Entity::Links,
            engine::Entity::Projects => Entity::Projects,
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
        }
    }

    fn to_engine(self) -> engine::Entity {
        match self {
            Entity::Issues => engine::Entity::Issues,
            Entity::ProjectItems => engine::Entity::ProjectItems,
            Entity::Links => engine::Entity::Links,
            Entity::Projects => engine::Entity::Projects,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum ProjectFieldTypeView {
    SingleSelect,
    Iteration,
    Text,
    Number,
    Date,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FieldOptionView {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FieldIterationView {
    pub id: String,
    pub title: String,
    /// `YYYY-MM-DD`.
    pub start_date: String,
    /// In days.
    pub duration: u32,
}

/// A Project's own field; options and iterations in the Project's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ProjectFieldView {
    pub id: String,
    pub name: String,
    pub data_type: ProjectFieldTypeView,
    pub options: Vec<FieldOptionView>,
    pub iterations: Vec<FieldIterationView>,
}

/// Which field ids play status, priority, cycle and estimate; `null` when none does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ProjectMappingView {
    pub status_field_id: Option<String>,
    pub priority_field_id: Option<String>,
    pub cycle_field_id: Option<String>,
    /// A number field.
    #[serde(default)]
    pub estimate_field_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum StatusMeaningView {
    Backlog,
    Todo,
    InProgress,
    Done,
    Canceled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum PriorityLevelView {
    Urgent,
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct MappedStatusOptionView {
    pub id: String,
    pub name: String,
    pub meaning: StatusMeaningView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct MappedPriorityOptionView {
    pub id: String,
    pub name: String,
    pub level: PriorityLevelView,
}

/// A chosen Project: its fields, the mapping and the mapped fields' options in the Project's
/// order. `fields_loaded` is false until the fields were read: a missing field is then not
/// known to be missing yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ProjectView {
    pub id: String,
    /// Empty while unknown.
    pub title: String,
    pub fields: Vec<ProjectFieldView>,
    pub mapping: ProjectMappingView,
    pub status_field_name: Option<String>,
    pub priority_field_name: Option<String>,
    pub cycle_field_name: Option<String>,
    pub estimate_field_name: Option<String>,
    pub status_options: Vec<MappedStatusOptionView>,
    pub priority_options: Vec<MappedPriorityOptionView>,
    /// The cycle field's iterations, oldest first.
    pub iterations: Vec<FieldIterationView>,
    pub fields_loaded: bool,
    /// The repositories linked to the Project (`owner/name`): a new issue in one of them goes
    /// into it.
    pub repositories: Vec<String>,
    /// The Project's page on github.com (`null` while unknown); GitHub's auto-add is turned on
    /// at `<url>/workflows`, opened with `open_workflows`.
    pub url: Option<String>,
    /// Its `readme` (Markdown), once read; `null` when empty.
    pub readme: Option<String>,
    /// Its one-line description, once read; `null` when empty.
    pub short_description: Option<String>,
    /// Its GitHub views, in GitHub's order (ADR-0011 decision 9).
    pub views: Vec<ProjectGithubView>,
    /// The status option id new issues get in it, chosen in Sources (`null`: the first option);
    /// it applies while "Item added to project" is off (owner, 2026-12-11).
    pub initial_status: Option<String>,
    /// Whether GitHub's "Item added to project" is on: GitHub then decides the initial status.
    pub status_set_by_github: bool,
    /// The status option id that workflow puts on new items, once pard learned it.
    pub github_status: Option<String>,
    /// A Project created or adapted in pard and not settled yet, or the last such change
    /// GitHub refused.
    pub write: Option<ItemWriteView>,
}

/// How a Project view draws its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum ViewLayoutView {
    Board,
    Table,
    Roadmap,
}

/// One sort key of a view: a field's name and its direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ViewSortView {
    pub field: String,
    pub descending: bool,
}

/// One of a Project's GitHub views (`ProjectV2View`), read from GitHub. Not to be confused with
/// `ProjectView`, the Project itself as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ProjectGithubView {
    pub id: String,
    pub number: u32,
    pub name: String,
    pub layout: ViewLayoutView,
    /// GitHub's filter string, empty when the view has none.
    pub filter: String,
    /// The fields a table's or roadmap's rows are grouped by, by name.
    pub group_by: Vec<String>,
    /// The fields a board's columns are, by name.
    pub vertical_group_by: Vec<String>,
    pub sort_by: Vec<ViewSortView>,
}

impl ProjectGithubView {
    fn from_engine(v: engine::model::ProjectView) -> Self {
        use engine::model::ViewLayout;
        ProjectGithubView {
            id: v.id,
            number: u32::try_from(v.number).unwrap_or(u32::MAX),
            name: v.name,
            layout: match v.layout {
                ViewLayout::Board => ViewLayoutView::Board,
                ViewLayout::Table => ViewLayoutView::Table,
                ViewLayout::Roadmap => ViewLayoutView::Roadmap,
            },
            filter: v.filter,
            group_by: v.group_by,
            vertical_group_by: v.vertical_group_by,
            sort_by: v
                .sort_by
                .into_iter()
                .map(|s| ViewSortView {
                    field: s.field,
                    descending: s.descending,
                })
                .collect(),
        }
    }
}

impl ProjectMappingView {
    fn from_engine(m: engine::model::ProjectMapping) -> Self {
        ProjectMappingView {
            status_field_id: m.status_field_id,
            priority_field_id: m.priority_field_id,
            cycle_field_id: m.cycle_field_id,
            estimate_field_id: m.estimate_field_id,
        }
    }

    fn into_engine(self) -> engine::model::ProjectMapping {
        engine::model::ProjectMapping {
            status_field_id: self.status_field_id,
            priority_field_id: self.priority_field_id,
            cycle_field_id: self.cycle_field_id,
            estimate_field_id: self.estimate_field_id,
        }
    }
}

fn iteration_view(i: engine::model::FieldIteration) -> FieldIterationView {
    FieldIterationView {
        id: i.id,
        title: i.title,
        start_date: i.start_date,
        duration: i.duration,
    }
}

impl ProjectView {
    fn from_engine(p: engine::model::ProjectInfo) -> Self {
        use engine::model::{PriorityLevel, ProjectFieldType, StatusMeaning};
        ProjectView {
            id: p.id,
            title: p.title,
            fields: p
                .fields
                .into_iter()
                .map(|f| ProjectFieldView {
                    id: f.id,
                    name: f.name,
                    data_type: match f.data_type {
                        ProjectFieldType::SingleSelect => ProjectFieldTypeView::SingleSelect,
                        ProjectFieldType::Iteration => ProjectFieldTypeView::Iteration,
                        ProjectFieldType::Text => ProjectFieldTypeView::Text,
                        ProjectFieldType::Number => ProjectFieldTypeView::Number,
                        ProjectFieldType::Date => ProjectFieldTypeView::Date,
                    },
                    options: f
                        .options
                        .into_iter()
                        .map(|o| FieldOptionView {
                            id: o.id,
                            name: o.name,
                        })
                        .collect(),
                    iterations: f.iterations.into_iter().map(iteration_view).collect(),
                })
                .collect(),
            mapping: ProjectMappingView::from_engine(p.mapping),
            status_field_name: p.status_field_name,
            priority_field_name: p.priority_field_name,
            cycle_field_name: p.cycle_field_name,
            estimate_field_name: p.estimate_field_name,
            status_options: p
                .status_options
                .into_iter()
                .map(|o| MappedStatusOptionView {
                    id: o.id,
                    name: o.name,
                    meaning: match o.meaning {
                        StatusMeaning::Backlog => StatusMeaningView::Backlog,
                        StatusMeaning::Todo => StatusMeaningView::Todo,
                        StatusMeaning::InProgress => StatusMeaningView::InProgress,
                        StatusMeaning::Done => StatusMeaningView::Done,
                        StatusMeaning::Canceled => StatusMeaningView::Canceled,
                    },
                })
                .collect(),
            priority_options: p
                .priority_options
                .into_iter()
                .map(|o| MappedPriorityOptionView {
                    id: o.id,
                    name: o.name,
                    level: match o.level {
                        PriorityLevel::Urgent => PriorityLevelView::Urgent,
                        PriorityLevel::High => PriorityLevelView::High,
                        PriorityLevel::Medium => PriorityLevelView::Medium,
                        PriorityLevel::Low => PriorityLevelView::Low,
                    },
                })
                .collect(),
            iterations: p.iterations.into_iter().map(iteration_view).collect(),
            fields_loaded: p.fields_loaded,
            repositories: p.repositories.iter().map(RepoRef::full_name).collect(),
            url: p.url,
            readme: p.readme,
            short_description: p.short_description,
            views: p
                .views
                .into_iter()
                .map(ProjectGithubView::from_engine)
                .collect(),
            initial_status: p.initial_status,
            status_set_by_github: p.status_set_by_github,
            github_status: p.github_status,
            write: p.write.map(ItemWriteView::from_engine),
        }
    }
}

/// A Project item: its issue's field values (Status, Priority, ...) by field name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ProjectItemView {
    pub node_id: String,
    pub project_id: String,
    /// The issue's `node_id`; `null` for a draft item.
    pub content_id: Option<String>,
    /// A pending change already shows here.
    pub fields: std::collections::BTreeMap<String, String>,
    pub updated_at: String,
    /// The latest change made in pard, while it is not settled, or the last one GitHub refused.
    pub write: Option<ItemWriteView>,
}

/// Where the latest change made in pard to a Project item or an issue stands.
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

/// Which of pard's fields a change sets, through the Project's mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum FieldRoleView {
    Status,
    Priority,
}

impl FieldRoleView {
    fn to_engine(self) -> engine::FieldRole {
        match self {
            FieldRoleView::Status => engine::FieldRole::Status,
            FieldRoleView::Priority => engine::FieldRole::Priority,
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
    pub project_items: Vec<ProjectItemView>,
    /// The chosen Projects, in source order.
    pub projects: Vec<ProjectView>,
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
            project_items: snapshot
                .project_items
                .into_iter()
                .map(|p| ProjectItemView {
                    node_id: p.node_id,
                    project_id: p.project_id,
                    content_id: p.content_id,
                    fields: p.fields,
                    updated_at: p.updated_at,
                    write: p.write.map(ItemWriteView::from_engine),
                })
                .collect(),
            projects: snapshot
                .projects
                .into_iter()
                .map(ProjectView::from_engine)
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

/// The first full read of one scope: `issues of kuxyy/pard`, `items of Project …`, `links of …`.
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
    /// Projects whose Workflows page on github.com was opened: read when the window is focused
    /// again (Issue #35).
    workflows_opened: projects::WorkflowsOpened,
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
        self.github.set_token(token.access_token.clone());
        *self.token.lock().await = Some(token);
        self.wake.notify_one();
        Ok(())
    }

    async fn forget(&self) -> Result<(), String> {
        *self.token.lock().await = None;
        self.github.set_token(String::new());
        keychain::delete().map_err(|e| e.to_string())
    }

    /// Trades the refresh token for a new pair. False when that is not possible.
    async fn refresh(&self) -> bool {
        let refresh_token = match self.token.lock().await.as_ref() {
            Some(Token {
                refresh_token: Some(r),
                ..
            }) => r.clone(),
            _ => return false,
        };
        match self.sign_in.refresh(&refresh_token, self.clock.now()).await {
            Ok(Grant::Granted(token)) => self.accept(token).await.is_ok(),
            _ => false,
        }
    }

    async fn refresh_if_due(&self) {
        let due = self
            .token
            .lock()
            .await
            .as_ref()
            .is_some_and(|t| t.should_refresh(self.clock.now()));
        if due {
            self.refresh().await;
        }
    }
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
    let titles = state.engine.project_titles().map_err(|e| e.to_string())?;
    Ok(SourcesView {
        repos: sources.repos.iter().map(RepoRef::full_name).collect(),
        projects: sources
            .projects
            .into_iter()
            .map(|id| ProjectSourceView {
                title: titles.get(&id).cloned().unwrap_or_default(),
                id,
            })
            .collect(),
    })
}

/// Asks GitHub what the user can sync: repositories most recently pushed first, then Projects.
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
        projects: available
            .projects
            .into_iter()
            .map(|p| AvailableProjectView {
                id: p.id,
                title: p.title,
                owner: p.owner,
                closed: p.closed,
                repositories: p.repositories.iter().map(RepoRef::full_name).collect(),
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
    let titles = sources
        .projects
        .iter()
        .map(|p| (p.id.clone(), p.title.clone()))
        .collect();
    state
        .engine
        .set_sources_with_titles(
            Sources {
                repos,
                projects: sources.projects.into_iter().map(|p| p.id).collect(),
            },
            titles,
        )
        .await
        .map_err(|e| e.to_string())?;
    state.wake.notify_one();
    Ok(())
}

/// Corrects which fields of a Project play status, priority and cycle. The UI hears it as a
/// `changed` of that Project and fetches it.
#[tauri::command]
async fn set_project_mapping(
    app: AppHandle,
    state: State<'_, App>,
    project_id: String,
    mapping: ProjectMappingView,
) -> Result<(), String> {
    state
        .engine
        .set_project_mapping(&project_id, mapping.into_engine())
        .map_err(|e| e.to_string())?;
    let _sent = Changed {
        entity: Entity::Projects,
        ids: vec![project_id],
    }
    .emit(&app);
    Ok(())
}

/// Sets an issue's status or priority in a chosen Project: an option of the mapped field, or
/// `null` to clear it. Never waits on GitHub: the UI hears `changed` for the item at once, and
/// the change is sent in the background (ADR-0005). Answers whether a change was queued: `false`
/// when the engine already shows that value, and then no `changed` follows. Fails, with nothing
/// queued, when the issue has no item in that Project or the option is not the field's.
#[tauri::command]
async fn set_issue_field(
    app: AppHandle,
    state: State<'_, App>,
    issue_id: String,
    project_id: String,
    role: FieldRoleView,
    option_id: Option<String>,
) -> Result<bool, String> {
    let changed = state
        .engine
        .execute(engine::Action::SetField {
            issue_id,
            project_id,
            role: role.to_engine(),
            option_id,
        })
        .map_err(|e| e.to_string())?;
    if changed.is_empty() {
        return Ok(false);
    }
    emit_changed(&app, &changed);
    // The Sender runs in `advance`.
    state.wake.notify_one();
    Ok(true)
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

/// Closes or reopens an issue. Like `set_issue_field`.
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

/// The Project a new issue goes into, with its status and priority (option ids of the mapped
/// fields; `null` leaves one empty).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
pub struct NewIssueProjectView {
    pub project_id: String,
    pub status_option_id: Option<String>,
    pub priority_option_id: Option<String>,
}

/// Creates an issue in `repo` (`owner/name`), and puts it into `project` when given. The UI
/// names it with `temporary_id` (`new-` and letters, digits, `-` or `_`): the issue shows at once
/// under that id with number 0, and `issueCreated` tells when it has GitHub's. `replaces` names
/// a refused new issue it is made again from: that one leaves in the same step. Fails, with
/// nothing queued, for an empty title, a used or malformed id, a Project not chosen, or a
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
    project: Option<NewIssueProjectView>,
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
            project: project.map(|p| engine::NewIssueProject {
                project_id: p.project_id,
                status: p.status_option_id,
                priority: p.priority_option_id,
            }),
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
    /// The Project it was going into, with the status and priority picked (option ids).
    pub project_id: Option<String>,
    pub status_option_id: Option<String>,
    pub priority_option_id: Option<String>,
    /// What was picked for its own planning, and its labels.
    pub planning: planning::NewIssuePlanningView,
    pub labels: Vec<String>,
    /// GitHub's reason.
    pub reason: String,
}

impl From<engine::RefusedCreate> for RefusedCreateView {
    fn from(r: engine::RefusedCreate) -> Self {
        let project = r.project;
        Self {
            repo: r.repo.full_name(),
            title: r.title,
            body: r.body,
            project_id: project.as_ref().map(|p| p.project_id.clone()),
            status_option_id: project.as_ref().and_then(|p| p.status.clone()),
            priority_option_id: project.and_then(|p| p.priority),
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
    projects::emit_created(app, changed);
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
    loop {
        if !state.signed_in().await {
            state.wake.notified().await;
            continue;
        }
        state.refresh_if_due().await;
        let advanced = state.engine.advance(state.attention()).await;
        report(&app, &advanced);
        match sync_loop::after_advance(&advanced, state.clock.now(), just_refreshed) {
            Next::Sleep { ms } => {
                just_refreshed = false;
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_millis(ms.unsigned_abs())) => {}
                    () = state.wake.notified() => {}
                }
            }
            Next::Refresh => just_refreshed = state.refresh().await,
            Next::SignOut => {
                just_refreshed = false;
                let problem = state.forget().await.err();
                let _sent = AuthChanged {
                    signed_in: false,
                    problem: Some(problem.unwrap_or_else(|| {
                        "GitHub refused the sign-in. Sign in again.".to_string()
                    })),
                }
                .emit(&app);
            }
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
            set_project_mapping,
            set_issue_field,
            edit_issue,
            set_issue_state,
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
            projects::create_project,
            projects::add_project_field,
            projects::open_workflows,
            projects::refresh_project_workflows,
            projects::set_project_readme,
            projects::link_repository,
            projects::set_initial_status,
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
            releases::local_release_draft,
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
            project_sync::enable_project_sync,
            project_sync::disable_project_sync,
            prs::pr_detail,
            prs::request_pr_detail,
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
            projects::ProjectCreated,
            releases::ReleaseCreatedEvent,
            releases::ReleaseTransitionEvent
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
        .invoke_handler(ipc.invoke_handler())
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(focused) = event {
                let state = window.state::<App>();
                state.focused.store(*focused, Ordering::Relaxed);
                // Focusing makes stale sources due at once (ADR-0004 point 2).
                if *focused {
                    // Back from a Project's Workflows page: register the workflows refresh before
                    // waking the loop so one `advance` runs stale probes and workflows together
                    // (Issue #35).
                    if let Some(ids) = state.workflows_opened.drain() {
                        let app = window.app_handle().clone();
                        tauri::async_runtime::spawn(async move {
                            let state = app.state::<App>();
                            state.engine.refresh_project_workflows(Some(ids)).await;
                            state.wake.notify_one();
                        });
                    } else {
                        state.wake.notify_one();
                    }
                }
            }
        })
        .setup(move |app| {
            ipc.mount_events(app)?;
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
                workflows_opened: projects::WorkflowsOpened::default(),
                project_access: Mutex::new(None),
            });
            tauri::async_runtime::spawn(run_loop(app.handle().clone()));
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
            "setProjectMapping",
            "ProjectView",
            "ProjectSourceView",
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
            "refreshProjectWorkflows",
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

    fn item(n: u64) -> engine::model::ProjectItem {
        engine::model::ProjectItem {
            node_id: format!("PVTI_{n}"),
            project_id: "PVT_roadmap".into(),
            content_id: Some(format!("I_{n}")),
            fields: [
                ("Status".to_string(), "In progress".to_string()),
                ("Priority".to_string(), "P1".to_string()),
            ]
            .into(),
            updated_at: "2026-12-09T00:00:00Z".into(),
            write: None,
        }
    }

    fn project() -> engine::model::ProjectInfo {
        use engine::model::{
            FieldIteration, FieldOption, MappedPriorityOption, MappedStatusOption, PriorityLevel,
            ProjectField, ProjectFieldType, ProjectInfo, ProjectMapping, StatusMeaning,
        };
        let cycle = FieldIteration {
            id: "IT_1".into(),
            title: "Ciclo 1".into(),
            start_date: "2026-12-07".into(),
            duration: 7,
        };
        ProjectInfo {
            id: "PVT_roadmap".into(),
            title: "Roadmap".into(),
            fields: vec![
                ProjectField {
                    id: "F_status".into(),
                    name: "Status".into(),
                    data_type: ProjectFieldType::SingleSelect,
                    options: vec![FieldOption {
                        id: "O_done".into(),
                        name: "Done".into(),
                    }],
                    iterations: vec![],
                },
                ProjectField {
                    id: "F_cycle".into(),
                    name: "Ciclo".into(),
                    data_type: ProjectFieldType::Iteration,
                    options: vec![],
                    iterations: vec![cycle.clone()],
                },
            ],
            mapping: ProjectMapping {
                status_field_id: Some("F_status".into()),
                priority_field_id: None,
                cycle_field_id: Some("F_cycle".into()),
                estimate_field_id: None,
            },
            status_field_name: Some("Status".into()),
            priority_field_name: None,
            cycle_field_name: Some("Ciclo".into()),
            estimate_field_name: None,
            status_options: vec![MappedStatusOption {
                id: "O_done".into(),
                name: "Done".into(),
                meaning: StatusMeaning::Done,
            }],
            priority_options: vec![MappedPriorityOption {
                id: "O_p0".into(),
                name: "P0".into(),
                level: PriorityLevel::Urgent,
            }],
            iterations: vec![cycle],
            fields_loaded: true,
            repositories: vec![RepoRef::new("kuxyy", "pard")],
            url: Some("https://github.com/users/kuxyy/projects/1".into()),
            readme: Some("# Overview".into()),
            short_description: None,
            views: vec![engine::model::ProjectView {
                id: "PVTV_1".into(),
                number: 1,
                name: "Board".into(),
                layout: engine::model::ViewLayout::Board,
                filter: "is:open".into(),
                group_by: vec![],
                vertical_group_by: vec!["Status".into()],
                sort_by: vec![engine::model::ViewSort {
                    field: "Priority".into(),
                    descending: true,
                }],
            }],
            initial_status: Some("O_done".into()),
            status_set_by_github: true,
            github_status: Some("O_done".into()),
            write: Some(engine::model::ItemWrite::Pending),
        }
    }

    #[test]
    fn a_project_mapping_maps_to_the_engine_and_back() {
        let view = ProjectMappingView {
            status_field_id: Some("F_status".into()),
            priority_field_id: None,
            cycle_field_id: Some("F_cycle".into()),
            estimate_field_id: Some("F_estimate".into()),
        };
        let engine = view.clone().into_engine();
        assert_eq!(engine.status_field_id.as_deref(), Some("F_status"));
        assert_eq!(engine.priority_field_id, None);
        assert_eq!(ProjectMappingView::from_engine(engine), view);
    }

    #[test]
    fn the_snapshot_reaches_the_ui_as_the_engine_read_it() {
        let view = SnapshotView::from_engine(engine::Snapshot {
            issues: vec![issue(7)],
            project_items: vec![item(7)],
            projects: vec![project()],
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
                "project_items": [{
                    "node_id": "PVTI_7",
                    "project_id": "PVT_roadmap",
                    "content_id": "I_7",
                    "fields": {"Priority": "P1", "Status": "In progress"},
                    "updated_at": "2026-12-09T00:00:00Z",
                    "write": null,
                }],
                "projects": [{
                    "id": "PVT_roadmap",
                    "title": "Roadmap",
                    "fields": [
                        {
                            "id": "F_status",
                            "name": "Status",
                            "data_type": "SingleSelect",
                            "options": [{"id": "O_done", "name": "Done"}],
                            "iterations": [],
                        },
                        {
                            "id": "F_cycle",
                            "name": "Ciclo",
                            "data_type": "Iteration",
                            "options": [],
                            "iterations": [{
                                "id": "IT_1",
                                "title": "Ciclo 1",
                                "start_date": "2026-12-07",
                                "duration": 7,
                            }],
                        },
                    ],
                    "mapping": {
                        "status_field_id": "F_status",
                        "priority_field_id": null,
                        "cycle_field_id": "F_cycle",
                        "estimate_field_id": null,
                    },
                    "status_field_name": "Status",
                    "priority_field_name": null,
                    "cycle_field_name": "Ciclo",
                    "estimate_field_name": null,
                    "status_options": [{"id": "O_done", "name": "Done", "meaning": "Done"}],
                    "priority_options": [{"id": "O_p0", "name": "P0", "level": "Urgent"}],
                    "iterations": [{
                        "id": "IT_1",
                        "title": "Ciclo 1",
                        "start_date": "2026-12-07",
                        "duration": 7,
                    }],
                    "fields_loaded": true,
                    "repositories": ["kuxyy/pard"],
                    "url": "https://github.com/users/kuxyy/projects/1",
                    "readme": "# Overview",
                    "short_description": null,
                    "views": [{
                        "id": "PVTV_1",
                        "number": 1,
                        "name": "Board",
                        "layout": "Board",
                        "filter": "is:open",
                        "group_by": [],
                        "vertical_group_by": ["Status"],
                        "sort_by": [{"field": "Priority", "descending": true}],
                    }],
                    "initial_status": "O_done",
                    "status_set_by_github": true,
                    "github_status": "O_done",
                    "write": {"state": "Pending"},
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
            })
        );
    }

    #[test]
    fn an_items_write_state_reaches_the_ui_tagged() {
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
            let mut written = item(7);
            written.write = Some(write);
            let view = SnapshotView::from_engine(engine::Snapshot {
                project_items: vec![written],
                ..engine::Snapshot::default()
            });
            assert_eq!(
                serde_json::to_value(&view.project_items[0].write).unwrap(),
                json
            );
        }
    }

    #[test]
    fn a_refused_create_reaches_the_form_with_its_picks() {
        let view = RefusedCreateView::from(engine::RefusedCreate {
            repo: RepoRef::new("kuxyy", "pard"),
            title: "Crash".into(),
            body: "Steps".into(),
            project: Some(engine::NewIssueProject {
                project_id: "P".into(),
                status: Some("O_Todo".into()),
                priority: None,
            }),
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
                project_id: Some("P".into()),
                status_option_id: Some("O_Todo".into()),
                priority_option_id: None,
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
    fn a_field_role_maps_to_the_engine() {
        assert_eq!(FieldRoleView::Status.to_engine(), engine::FieldRole::Status);
        assert_eq!(
            FieldRoleView::Priority.to_engine(),
            engine::FieldRole::Priority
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
    const ALL_ENTITIES: [Entity; 19] = [
        Entity::Issues,
        Entity::ProjectItems,
        Entity::Links,
        Entity::Projects,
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
    ];

    fn listed_at(entity: Entity) -> usize {
        match entity {
            Entity::Issues => 0,
            Entity::ProjectItems => 1,
            Entity::Links => 2,
            Entity::Projects => 3,
            Entity::Comments => 4,
            Entity::Inbox => 5,
            Entity::Releases => 6,
            Entity::Tags => 7,
            Entity::Milestones => 8,
            Entity::ReleaseComparisons => 9,
            Entity::ReleaseNotes => 10,
            Entity::ActionsWorkflows => 11,
            Entity::ActionsRuns => 12,
            Entity::ActionsCommands => 13,
            Entity::ActionsTransitions => 14,
            Entity::PullRequests => 15,
            Entity::PardProjects => 16,
            Entity::Planning => 17,
            Entity::ProjectSync => 18,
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
            project_items: (1..=2_000).map(item).collect(),
            projects: vec![project()],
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
            "snapshot of 2,000 issues, 2,000 items and 6,000 comments as JSON: {} KiB in {elapsed:?}",
            json.len() / 1024
        );
        assert!(elapsed.as_millis() < 1_000, "{elapsed:?}");
    }
}
