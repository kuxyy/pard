//! Project writes (milestone 3; ADR-0013 decisions 2, 4 and 9), optimistic like every write
//! (ADR-0005), through the same write queue and Sender, as chains of entries with temporary ids
//! (ADR-0016).
//!
//! - **Create pard's default Project** for the chosen repositories: `createProjectV2` with the
//!   first repository, `updateProjectV2Field` giving `Status` pard's six options,
//!   `createProjectV2Field` for Priority, Cycle and Estimate, `linkProjectV2ToRepository` for
//!   each other repository, and, when asked, an `AddToProject` entry per open issue of those
//!   repositories. All are queued in one `state.db` transaction with the Project's source row and
//!   its mapping, so the Project shows at once as chosen, mapped and pending.
//! - **Status keeps GitHub's three options by id.** The new Status options are sent with the ids
//!   of the built-in `Todo`, `In Progress` (renamed `In progress`) and `Done`. Replaced without
//!   ids, GitHub turns off the five workflows that name an option, "Item added to project" and
//!   "Auto-close issue" among them, and sets no status on added items (api-proof.md › Create and
//!   adapt Projects, `scripts/proof/project_workflow.rs`). With the ids kept the workflows stay on
//!   and set `Todo` on each added item, so pard sets no status itself.
//! - **Temporary ids.** The UI names the Project (`new-…`); its fields and options are named
//!   after it (`new-…:status`, `new-…:status:todo`). A confirmation hands GitHub's ids to the
//!   entries after it, to the source row and to the mapping, in step 1's transaction. A refusal
//!   refuses the entries that needed what it would have made.
//! - **A create with no answer** (`createProjectV2`, `createProjectV2Field`) is `unknown` and
//!   holds the queue until a lookup settles it, by the rule the owner chose for issues and
//!   comments: the viewer's Project with the exact title created after the send, or the
//!   Project's field with the exact name. About 5 s after the send, then at about 30 s; not found
//!   twice, it is sent again.
//! - **Adapt an imported Project** (only when asked): add the priority, cycle or estimate field
//!   it lacks, with pard's options; the mapping points at the new field at once.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{
    ActionError, FIRST_LOOKUP_MS, Flow, LOOKUP_CLOCK_MARGIN_MS, Mutation, Outcome,
    SECOND_LOOKUP_MS, Sending, Sent, after_write, backoff, classify, classify_idempotent, retry,
    spend, to_payload,
};
use crate::clock::Timestamp;
use crate::db::{DbError, Storage};
use crate::github::{
    CreatedProject, CreatedProjectQuery, FieldOptions, Github, GithubError, NewField as NewGhField,
    NewFieldKind, NewProject, OptionInput, RepositoryLink,
};
use crate::model::{
    FieldIteration, FieldOption, ItemWrite, NEW_ISSUE_PREFIX, ProjectField, ProjectFieldType,
    ProjectInfo, ProjectMapping, RemoteProject, RepoRef,
};
use crate::replica::write_queue::{self, Entry, EntryState, MutationId, Response};
use crate::replica::{self, Changed, overlay};
use crate::sync::SyncError;
use crate::sync::budget::Budget;
use crate::sync::issues;

/// Whether `id` is one pard gave something GitHub has not made yet.
pub(crate) fn is_temporary(id: &str) -> bool {
    id.starts_with(NEW_ISSUE_PREFIX)
}

/// A single-select option as queued: GitHub's id for one the field has, or a temporary one for
/// a new option until GitHub answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OptionSpec {
    pub(crate) id: String,
    pub(crate) name: String,
    /// GitHub's color name (`GRAY`, `BLUE`...).
    pub(crate) color: String,
    #[serde(default)]
    pub(crate) description: String,
}

impl OptionSpec {
    fn new(id: String, name: &str, color: &str) -> OptionSpec {
        OptionSpec {
            id,
            name: name.to_string(),
            color: color.to_string(),
            description: String::new(),
        }
    }

    /// What GitHub is sent: the id only for an option the field has.
    fn input(&self) -> OptionInput {
        OptionInput {
            id: (!is_temporary(&self.id)).then(|| self.id.clone()),
            name: self.name.clone(),
            color: self.color.clone(),
            description: self.description.clone(),
        }
    }
}

/// `createProjectV2`, linked to `repo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Create {
    /// The temporary id, chosen by the UI.
    pub(crate) project_id: String,
    pub(crate) title: String,
    pub(crate) repo: RepoRef,
    /// The temporary id of the built-in `Status` field.
    pub(crate) status_field_id: String,
    /// The built-in Status options pard keeps: their temporary id and GitHub's name.
    pub(crate) kept: Vec<(String, String)>,
    /// When it was last sent, in ms, written before sending; `None` until sent.
    #[serde(default)]
    pub(crate) sent_at: Option<i64>,
    /// Lookups made since that send that did not find it.
    #[serde(default)]
    pub(crate) lookups: u32,
}

/// `updateProjectV2Field`: the field's options become exactly these, in this order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SetOptions {
    pub(crate) project_id: String,
    pub(crate) field_id: String,
    pub(crate) field_name: String,
    pub(crate) options: Vec<OptionSpec>,
}

/// The kind of field a [`NewField`] makes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum FieldKind {
    SingleSelect {
        options: Vec<OptionSpec>,
    },
    Iteration {
        start_date: String,
        duration: u32,
        titles: Vec<String>,
    },
    Number,
}

/// `createProjectV2Field`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NewField {
    pub(crate) project_id: String,
    /// The temporary id the field is shown with until GitHub answers.
    pub(crate) field_id: String,
    pub(crate) name: String,
    /// Not `kind`: that key names the mutation in the payload.
    #[serde(rename = "field_type")]
    pub(crate) kind: FieldKind,
    #[serde(default)]
    pub(crate) sent_at: Option<i64>,
    #[serde(default)]
    pub(crate) lookups: u32,
}

/// `linkProjectV2ToRepository`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Link {
    pub(crate) project_id: String,
    pub(crate) repo: RepoRef,
}

/// A field an imported Project lacks, which pard can add with its own options (ADR-0013
/// decision 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingField {
    /// `Priority`: Urgent, High, Medium, Low.
    Priority,
    /// `Cycle`: two-week iterations from this week's Monday.
    Cycle,
    /// `Estimate`: a number.
    Estimate,
}

impl MissingField {
    fn name(self) -> &'static str {
        match self {
            MissingField::Priority => "Priority",
            MissingField::Cycle => "Cycle",
            MissingField::Estimate => "Estimate",
        }
    }

    fn key(self) -> &'static str {
        match self {
            MissingField::Priority => "priority",
            MissingField::Cycle => "cycle",
            MissingField::Estimate => "estimate",
        }
    }
}

/// A Project GitHub confirmed for one created in pard (ADR-0016 point 3, for Projects): the UI
/// moves what named the temporary id, and may say where the Project's auto-add settings are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCreated {
    pub temporary_id: String,
    pub node_id: String,
    /// The Project's page on github.com; its workflows are at `<url>/workflows`.
    pub url: String,
}

/// pard's Status options, in order, with GitHub's name of the built-in option each one keeps.
const STATUS_OPTIONS: [(&str, &str, &str, Option<&str>); 6] = [
    ("backlog", "Backlog", "GRAY", None),
    ("todo", "Todo", "BLUE", Some("Todo")),
    ("in-progress", "In progress", "YELLOW", Some("In Progress")),
    ("in-review", "In review", "PURPLE", None),
    ("done", "Done", "GREEN", Some("Done")),
    ("canceled", "Canceled", "GRAY", None),
];

/// pard's priority options, most urgent first.
const PRIORITY_OPTIONS: [(&str, &str, &str); 4] = [
    ("urgent", "Urgent", "RED"),
    ("high", "High", "ORANGE"),
    ("medium", "Medium", "YELLOW"),
    ("low", "Low", "GRAY"),
];

/// Two-week cycles, three of them, as GitHub's own default count.
const CYCLE_DAYS: u32 = 14;
const CYCLES: u32 = 3;

/// The longest temporary id pard takes from the UI.
const MAX_TEMPORARY_ID: usize = 80;

impl Mutation {
    /// The Project it writes to.
    pub(crate) fn project_id(&self) -> Option<&str> {
        match self {
            Mutation::CreateProject(c) => Some(&c.project_id),
            Mutation::SetFieldOptions(o) => Some(&o.project_id),
            Mutation::CreateField(f) => Some(&f.project_id),
            Mutation::LinkRepository(l) => Some(&l.project_id),
            Mutation::AddToProject { project_id, .. }
            | Mutation::SetItemOption { project_id, .. } => Some(project_id),
            _ => None,
        }
    }

    /// Every Project, field and option id it names.
    fn project_ids(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = self.project_id().into_iter().collect();
        match self {
            Mutation::CreateProject(c) => {
                ids.push(&c.status_field_id);
                ids.extend(c.kept.iter().map(|(id, _)| id.as_str()));
            }
            Mutation::SetFieldOptions(o) => {
                ids.push(&o.field_id);
                ids.extend(o.options.iter().map(|o| o.id.as_str()));
            }
            Mutation::CreateField(f) => {
                ids.push(&f.field_id);
                if let FieldKind::SingleSelect { options } = &f.kind {
                    ids.extend(options.iter().map(|o| o.id.as_str()));
                }
            }
            Mutation::SetItemOption {
                field_id, target, ..
            } => {
                ids.push(field_id);
                ids.extend(target.iter().map(|t| t.id.as_str()));
            }
            _ => {}
        }
        ids
    }

    /// The same mutation naming GitHub's ids where it named temporary ones in `renames`; `None`
    /// when it named none of them.
    fn with_project_ids(&self, renames: &BTreeMap<String, String>) -> Option<Mutation> {
        if !self
            .project_ids()
            .iter()
            .any(|id| renames.contains_key(*id))
        {
            return None;
        }
        let swap = |id: &mut String| {
            if let Some(to) = renames.get(id.as_str()) {
                id.clone_from(to);
            }
        };
        let mut renamed = self.clone();
        match &mut renamed {
            Mutation::CreateProject(c) => {
                swap(&mut c.project_id);
                swap(&mut c.status_field_id);
                c.kept.iter_mut().for_each(|(id, _)| swap(id));
            }
            Mutation::SetFieldOptions(o) => {
                swap(&mut o.project_id);
                swap(&mut o.field_id);
                o.options.iter_mut().for_each(|o| swap(&mut o.id));
            }
            Mutation::CreateField(f) => {
                swap(&mut f.project_id);
                swap(&mut f.field_id);
                if let FieldKind::SingleSelect { options } = &mut f.kind {
                    options.iter_mut().for_each(|o| swap(&mut o.id));
                }
            }
            Mutation::LinkRepository(l) => swap(&mut l.project_id),
            Mutation::AddToProject { project_id, .. } => swap(project_id),
            Mutation::SetItemOption {
                project_id,
                field_id,
                target,
                ..
            } => {
                swap(project_id);
                swap(field_id);
                if let Some(t) = target {
                    swap(&mut t.id);
                }
            }
            _ => {}
        }
        Some(renamed)
    }

    /// Whether it changes the Project itself (not its items): what the Project's write state
    /// follows.
    fn shapes_project(&self) -> bool {
        matches!(
            self,
            Mutation::CreateProject(_)
                | Mutation::SetFieldOptions(_)
                | Mutation::CreateField(_)
                | Mutation::LinkRepository(_)
        )
    }
}

/// What the UI asks for when it creates a Project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewProjectRequest {
    pub(crate) temporary_id: String,
    pub(crate) title: String,
    pub(crate) repos: Vec<RepoRef>,
    pub(crate) add_open_issues: bool,
}

fn well_formed(id: &str) -> bool {
    id.starts_with(NEW_ISSUE_PREFIX)
        && id.len() > NEW_ISSUE_PREFIX.len()
        && id.len() <= MAX_TEMPORARY_ID
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Queues pard's default Project for `request.repos` (ADR-0013 decision 2), with its source and
/// mapping, in one transaction. `now` dates the first cycle.
pub(crate) fn propose_create(
    storage: &Storage,
    request: NewProjectRequest,
    now: Timestamp,
) -> Result<Changed, ActionError> {
    let NewProjectRequest {
        temporary_id: id,
        title,
        repos,
        add_open_issues,
    } = request;
    let title = title.trim().to_string();
    if title.is_empty() {
        return Err(ActionError::EmptyProjectTitle);
    }
    let Some(first) = repos.first().cloned() else {
        return Err(ActionError::NoRepository);
    };
    let entries = write_queue::entries(&storage.state)?;
    let parsed = overlay::parse(&entries);
    let used = parsed
        .iter()
        .any(|(_, m)| m.ids().contains(&id.as_str()) || m.project_ids().contains(&id.as_str()));
    let chosen = storage.state.call({
        let id = id.clone();
        move |c| {
            c.query_row(
                "SELECT count(*) FROM source WHERE kind = 'project' AND key = ?1",
                [id],
                |r| r.get::<_, i64>(0),
            )
        }
    })? > 0;
    if !well_formed(&id) || used || chosen {
        return Err(ActionError::BadTemporaryId(id));
    }

    let status_field = format!("{id}:status");
    let status_options: Vec<OptionSpec> = STATUS_OPTIONS
        .iter()
        .map(|(key, name, color, _)| OptionSpec::new(format!("{status_field}:{key}"), name, color))
        .collect();
    let kept = STATUS_OPTIONS
        .iter()
        .filter_map(|(key, _, _, github)| {
            Some((format!("{status_field}:{key}"), github.map(str::to_string)?))
        })
        .collect();
    let priority = default_field(&id, MissingField::Priority, now);
    let cycle = default_field(&id, MissingField::Cycle, now);
    let estimate = default_field(&id, MissingField::Estimate, now);
    let mapping = ProjectMapping {
        status_field_id: Some(status_field.clone()),
        priority_field_id: Some(priority.field_id.clone()),
        cycle_field_id: Some(cycle.field_id.clone()),
        estimate_field_id: Some(estimate.field_id.clone()),
    };
    let mut chain = vec![
        Mutation::CreateProject(Create {
            project_id: id.clone(),
            title: title.clone(),
            repo: first,
            status_field_id: status_field.clone(),
            kept,
            sent_at: None,
            lookups: 0,
        }),
        Mutation::SetFieldOptions(SetOptions {
            project_id: id.clone(),
            field_id: status_field,
            field_name: "Status".into(),
            options: status_options,
        }),
        Mutation::CreateField(priority),
        Mutation::CreateField(cycle),
        Mutation::CreateField(estimate),
    ];
    chain.extend(repos.iter().skip(1).map(|repo| {
        Mutation::LinkRepository(Link {
            project_id: id.clone(),
            repo: repo.clone(),
        })
    }));
    let mut changed = Changed {
        projects: vec![id.clone()],
        ..Changed::default()
    };
    // The open issues of a repository pard has not finished reading are added when its first
    // read ends (`add_waiting_issues`), so none is left out.
    let mut waiting = Vec::new();
    // The adds go in the background, like auto-add's: a change the user makes meanwhile goes
    // before them (decision log, 2026-12-11). The chain before them stays the user's.
    let mut adds = Vec::new();
    if add_open_issues {
        let mut read = Vec::new();
        for repo in &repos {
            if replica::has_cursor(&storage.cache, issues::READER, repo.full_name())? {
                read.push(repo.clone());
            } else {
                waiting.push(repo.clone());
            }
        }
        for issue in open_issues(storage, &read)? {
            changed.issues.push(issue.clone());
            let add = add_to(&id, issue);
            changed.extend(add.changed());
            adds.push(add);
        }
    }
    let waiting = serde_json::to_string(&waiting).map_err(json_error)?;
    let user = chain.iter().map(|m| (write_queue::Priority::User, m));
    let background = adds.iter().map(|m| (write_queue::Priority::Background, m));
    let payloads = user
        .chain(background)
        .map(|(priority, m)| Ok((priority, to_payload(m)?)))
        .collect::<Result<_, DbError>>()?;
    write_queue::enqueue_each_and(&storage.state, payloads, move |c| {
        c.execute(
            "INSERT OR IGNORE INTO source (kind, key, title) VALUES ('project', ?1, ?2)",
            (&id, &title),
        )?;
        if waiting != "[]" {
            c.execute(
                "INSERT INTO preference (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                (format!("{WAITING_KEY}{id}"), &waiting),
            )?;
        }
        // Leaving the open issues out also leaves pard's auto-add off, which would add them
        // after the first read (ADR-0013 decision 6); Sources turns it on again.
        if !add_open_issues {
            crate::auto_add::set_on(c, &id, false)?;
        }
        crate::mapping::store(c, &id, &mapping)
    })?;
    Ok(changed)
}

/// Adds issue `issue_id` to Project `project_id`, as a new issue's add does (ADR-0016).
fn add_to(project_id: &str, issue_id: String) -> Mutation {
    Mutation::AddToProject {
        project_id: project_id.to_string(),
        item_id: format!("{project_id}:{issue_id}"),
        issue_id,
    }
}

/// The `preference` key under which a created Project keeps the repositories whose open issues
/// it waits for: a JSON list of `owner/name`.
const WAITING_KEY: &str = "project_adds_waiting:";

/// Queues the adds a created Project waits for, for each repository whose first read ended
/// since: its open issues not already in the Project or queued into it. The owner chose this
/// over leaving out what was not read yet (2026-12-11).
pub(crate) fn add_waiting_issues(storage: &Storage) -> Result<Changed, DbError> {
    let waiting: Vec<(String, String)> = storage.state.call(|c| {
        let mut statement =
            c.prepare("SELECT key, value FROM preference WHERE key LIKE ?1 || '%'")?;
        let rows = statement.query_map([WAITING_KEY], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })?;
    let mut changed = Changed::default();
    for (key, value) in waiting {
        let project_id = key.trim_start_matches(WAITING_KEY).to_string();
        let repos: Vec<RepoRef> = serde_json::from_str(&value).unwrap_or_default();
        let mut read = Vec::new();
        let mut still = Vec::new();
        for repo in repos {
            if replica::has_cursor(&storage.cache, issues::READER, repo.full_name())? {
                read.push(repo);
            } else {
                still.push(repo);
            }
        }
        if read.is_empty() {
            continue;
        }
        let entries = write_queue::entries(&storage.state)?;
        let queued: BTreeSet<String> = overlay::parse(&entries)
            .into_iter()
            .filter_map(|(_, m)| match m {
                Mutation::AddToProject {
                    project_id: p,
                    issue_id,
                    ..
                } if p == project_id => Some(issue_id),
                _ => None,
            })
            .collect();
        let items = {
            let id = project_id.clone();
            storage
                .cache_reader
                .call(move |c| replica::read_project_items(c, &[id], None))?
        };
        let mut adds = Vec::new();
        for issue in open_issues(storage, &read)? {
            let in_project = items
                .iter()
                .any(|i| i.content_id.as_deref() == Some(&issue));
            if !queued.contains(&issue) && !in_project {
                adds.push(add_to(&project_id, issue));
            }
        }
        for add in &adds {
            changed.extend(add.changed());
            if let Mutation::AddToProject { issue_id, .. } = add {
                changed.issues.push(issue_id.clone());
            }
        }
        let payloads = adds.iter().map(to_payload).collect::<Result<_, _>>()?;
        let still = serde_json::to_string(&still).map_err(json_error)?;
        let background = write_queue::Priority::Background;
        write_queue::enqueue_all_and_at(&storage.state, background, payloads, move |c| {
            if still == "[]" {
                c.execute("DELETE FROM preference WHERE key = ?1", [&key])?;
            } else {
                c.execute(
                    "UPDATE preference SET value = ?2 WHERE key = ?1",
                    (&key, &still),
                )?;
            }
            Ok(())
        })?;
    }
    Ok(changed)
}

fn json_error(error: serde_json::Error) -> DbError {
    DbError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(error)))
}

/// The `node_id`s of the open issues of `repos` the cache holds, in repository and number order.
fn open_issues(storage: &Storage, repos: &[RepoRef]) -> Result<Vec<String>, DbError> {
    let names: Vec<String> = repos.iter().map(RepoRef::full_name).collect();
    let issues = storage
        .cache_reader
        .call(move |c| replica::read_issues(c, &names, &[], None))?;
    Ok(issues
        .into_iter()
        .filter(|i| i.state == crate::model::IssueState::Open && !is_temporary(&i.node_id))
        .map(|i| i.node_id)
        .collect())
}

/// pard's own version of a field, named after `project_id` (temporary or GitHub's) and `now`, so
/// two adds never share an id.
fn default_field(project_id: &str, field: MissingField, now: Timestamp) -> NewField {
    let field_id = if is_temporary(project_id) {
        format!("{project_id}:{}", field.key())
    } else {
        format!("{NEW_ISSUE_PREFIX}{}-{project_id}-{}", field.key(), now.0)
    };
    let kind = match field {
        MissingField::Priority => FieldKind::SingleSelect {
            options: PRIORITY_OPTIONS
                .iter()
                .map(|(key, name, color)| OptionSpec::new(format!("{field_id}:{key}"), name, color))
                .collect(),
        },
        MissingField::Cycle => FieldKind::Iteration {
            start_date: now.week_start(),
            duration: CYCLE_DAYS,
            titles: (1..=CYCLES).map(|n| format!("Cycle {n}")).collect(),
        },
        MissingField::Estimate => FieldKind::Number,
    };
    NewField {
        project_id: project_id.to_string(),
        field_id,
        name: field.name().to_string(),
        kind,
        sent_at: None,
        lookups: 0,
    }
}

/// Queues adding `field` to `project`, a chosen Project with its fields read, and points the
/// mapping at it at once (ADR-0013 decision 4). Only for a field the mapping does not have.
pub(crate) fn propose_add_field(
    storage: &Storage,
    project: &ProjectInfo,
    field: MissingField,
    now: Timestamp,
) -> Result<Changed, ActionError> {
    let mapped = match field {
        MissingField::Priority => project.mapping.priority_field_id.as_ref(),
        MissingField::Cycle => project.mapping.cycle_field_id.as_ref(),
        MissingField::Estimate => project.mapping.estimate_field_id.as_ref(),
    };
    let taken = project
        .fields
        .iter()
        .any(|f| f.name.eq_ignore_ascii_case(field.name()));
    if !project.fields_loaded || mapped.is_some() || taken {
        return Err(ActionError::FieldExists(field.name().to_string()));
    }
    let new = default_field(&project.id, field, now);
    let (project_id, field_id) = (project.id.clone(), new.field_id.clone());
    let mut mapping = project.mapping.clone();
    match field {
        MissingField::Priority => mapping.priority_field_id = Some(field_id),
        MissingField::Cycle => mapping.cycle_field_id = Some(field_id),
        MissingField::Estimate => mapping.estimate_field_id = Some(field_id),
    }
    let payload = to_payload(&Mutation::CreateField(new))?;
    write_queue::enqueue_all_and(&storage.state, vec![payload], move |c| {
        crate::mapping::store(c, &project_id, &mapping)
    })?;
    Ok(Changed {
        projects: vec![project.id.clone()],
        ..Changed::default()
    })
}

/// The Project `project_id` as the UI sees it: the cache's copy (or, for one created in pard and
/// not confirmed, what its create makes) with the Project writes in the queue applied, and where
/// they stand (ADR-0008 decision 2).
pub(crate) fn overlay(
    project_id: &str,
    remote: Option<RemoteProject>,
    parsed: &[(Entry, Mutation)],
) -> (Option<RemoteProject>, Option<ItemWrite>) {
    let own: Vec<&(Entry, Mutation)> = parsed
        .iter()
        .filter(|(_, m)| m.shapes_project() && m.project_id() == Some(project_id))
        .collect();
    if own.is_empty() {
        return (remote, None);
    }
    let created = own.iter().find_map(|(entry, m)| match m {
        Mutation::CreateProject(c) if entry.state != EntryState::Confirmed => Some(c),
        _ => None,
    });
    let mut project = match (remote, created) {
        (Some(remote), _) => remote,
        (None, Some(create)) => RemoteProject {
            id: create.project_id.clone(),
            title: create.title.clone(),
            fields: vec![ProjectField {
                id: create.status_field_id.clone(),
                name: "Status".into(),
                data_type: ProjectFieldType::SingleSelect,
                options: create
                    .kept
                    .iter()
                    .map(|(id, name)| FieldOption {
                        id: id.clone(),
                        name: name.clone(),
                    })
                    .collect(),
                iterations: vec![],
            }],
            repositories: vec![create.repo.clone()],
            workflows: Vec::new(),
            // Known once GitHub answers.
            url: String::new(),
        },
        (None, None) => return (None, write_of(&own)),
    };
    for (entry, mutation) in &own {
        if entry.state == EntryState::Rejected {
            continue;
        }
        match mutation {
            Mutation::SetFieldOptions(o) => {
                if let Some(field) = project.fields.iter_mut().find(|f| f.id == o.field_id) {
                    field.options = o
                        .options
                        .iter()
                        .map(|o| FieldOption {
                            id: o.id.clone(),
                            name: o.name.clone(),
                        })
                        .collect();
                }
            }
            Mutation::CreateField(f) if !project.fields.iter().any(|x| x.id == f.field_id) => {
                project.fields.push(shown_field(f));
            }
            Mutation::LinkRepository(l) if !project.repositories.contains(&l.repo) => {
                project.repositories.push(l.repo.clone());
            }
            _ => {}
        }
    }
    (Some(project), write_of(&own))
}

/// Where the Project's own writes stand. A refused chain shows the reason of its first refusal,
/// GitHub's, not "not sent" of the entries refused with it.
fn write_of(own: &[&(Entry, Mutation)]) -> Option<ItemWrite> {
    overlay::write_of(own.iter().rev().map(|(e, _)| e))
}

/// A field not created yet, as the UI shows it.
fn shown_field(new: &NewField) -> ProjectField {
    let (data_type, options, iterations) = match &new.kind {
        FieldKind::SingleSelect { options } => (
            ProjectFieldType::SingleSelect,
            options
                .iter()
                .map(|o| FieldOption {
                    id: o.id.clone(),
                    name: o.name.clone(),
                })
                .collect(),
            vec![],
        ),
        FieldKind::Iteration {
            start_date,
            duration,
            titles,
        } => {
            let mut start = start_date.clone();
            let mut iterations = Vec::new();
            for (n, title) in titles.iter().enumerate() {
                iterations.push(FieldIteration {
                    id: format!("{}:{n}", new.field_id),
                    title: title.clone(),
                    start_date: start.clone(),
                    duration: *duration,
                });
                start = crate::clock::add_days(&start, *duration).unwrap_or_default();
            }
            (ProjectFieldType::Iteration, vec![], iterations)
        }
        FieldKind::Number => (ProjectFieldType::Number, vec![], vec![]),
    };
    ProjectField {
        id: new.field_id.clone(),
        name: new.name.clone(),
        data_type,
        options,
        iterations,
    }
}

/// Sends a Project write: refused when what it needs was never created, else sent, then
/// confirmed, refused, tried again later or, for a create with no answer, looked up.
pub(crate) async fn send(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mut mutation: Mutation,
) -> Result<Flow, DbError> {
    sent.changed
        .projects
        .extend(mutation.project_id().map(str::to_string));
    let needs_temporary = match &mutation {
        Mutation::CreateProject(_) => false,
        Mutation::SetFieldOptions(o) => is_temporary(&o.project_id) || is_temporary(&o.field_id),
        other => other.project_id().is_some_and(is_temporary),
    };
    if needs_temporary {
        reject(
            storage,
            entry.id,
            &mutation,
            "its Project was not created".into(),
        )?;
        return Ok(Flow::Next);
    }
    if let Mutation::LinkRepository(link) = &mutation {
        let id = link.project_id.clone();
        let cached = storage
            .cache_reader
            .call(move |c| replica::read_project(c, &id))?;
        if cached.is_some_and(|p| p.repositories.contains(&link.repo)) {
            let response = Response::RepositoryLinked {
                link_project: link.project_id.clone(),
                linked_repo: link.repo.clone(),
            };
            confirm(storage, entry.id, response, BTreeMap::new(), None, sent)?;
            return Ok(Flow::Next);
        }
    }
    // Written before sending: after a crash, the lookup knows since when to look.
    match &mut mutation {
        Mutation::CreateProject(c) => {
            c.sent_at = Some(entry.now.0);
            c.lookups = 0;
        }
        Mutation::CreateField(f) => {
            f.sent_at = Some(entry.now.0);
            f.lookups = 0;
        }
        _ => {}
    }
    if matches!(
        mutation,
        Mutation::CreateProject(_) | Mutation::CreateField(_)
    ) {
        write_queue::rewrite(&storage.state, entry.id, to_payload(&mutation)?)?;
    }
    let answer = call(github, &mutation).await;
    after_write(github, budget, entry.now, sent);
    let error = match answer {
        Ok((answer, usage)) => {
            spend(budget, entry.now, sent, usage);
            settle(storage, entry.id, &mutation, answer, sent)?;
            return Ok(Flow::Next);
        }
        Err(error) => error,
    };
    let creates = !mutation.is_idempotent();
    if creates && matches!(error, GithubError::NoAnswer(_)) {
        let look_at = Timestamp(entry.now.0 + FIRST_LOOKUP_MS);
        write_queue::look_up_later(
            &storage.state,
            entry.id,
            to_payload(&mutation)?,
            entry.attempts,
            LOOKING_UP.into(),
            look_at,
        )?;
        sent.next_wake = Some(look_at);
        sent.failed.push(SyncError::Github(error));
        return Ok(Flow::Stop);
    }
    let outcome = if creates {
        classify(&error, entry.now, entry.attempts)
    } else {
        classify_idempotent(&error, entry.now, entry.attempts)
    };
    match outcome {
        Outcome::Rejected(reason) => {
            reject(storage, entry.id, &mutation, reason)?;
            Ok(Flow::Next)
        }
        Outcome::Retry {
            not_before,
            attempts,
        } => retry(storage, sent, entry, error, not_before, attempts),
    }
}

/// What the UI says while a lost create is looked up.
const LOOKING_UP: &str = "GitHub did not answer; checking whether it made the change";
const SENDING_AGAIN: &str = "GitHub did not show it 30 s after it was sent; sending it again";

/// GitHub's answer to one Project write.
enum Answer {
    Project(CreatedProject),
    Field(ProjectField),
    Linked(RepoRef),
}

async fn call(
    github: &dyn Github,
    mutation: &Mutation,
) -> Result<(Answer, crate::github::Usage), GithubError> {
    match mutation {
        Mutation::CreateProject(c) => github
            .create_project(NewProject {
                title: c.title.clone(),
                repo: c.repo.clone(),
            })
            .await
            .map(|m| (Answer::Project(m.value), m.usage)),
        Mutation::SetFieldOptions(o) => github
            .set_field_options(FieldOptions {
                project_id: o.project_id.clone(),
                field_id: o.field_id.clone(),
                options: o.options.iter().map(OptionSpec::input).collect(),
            })
            .await
            .map(|m| (Answer::Field(m.value), m.usage)),
        Mutation::CreateField(f) => github
            .create_field(NewGhField {
                project_id: f.project_id.clone(),
                name: f.name.clone(),
                kind: match &f.kind {
                    FieldKind::SingleSelect { options } => {
                        NewFieldKind::SingleSelect(options.iter().map(OptionSpec::input).collect())
                    }
                    FieldKind::Iteration {
                        start_date,
                        duration,
                        titles,
                    } => NewFieldKind::Iteration {
                        start_date: start_date.clone(),
                        duration: *duration,
                        titles: titles.clone(),
                    },
                    FieldKind::Number => NewFieldKind::Number,
                },
            })
            .await
            .map(|m| (Answer::Field(m.value), m.usage)),
        Mutation::LinkRepository(l) => github
            .link_repository(RepositoryLink {
                project_id: l.project_id.clone(),
                repo: l.repo.clone(),
            })
            .await
            .map(|m| (Answer::Linked(m.value), m.usage)),
        _ => Err(GithubError::Unexpected(
            "only a Project write is sent by send::projects".into(),
        )),
    }
}

/// Pairs each option queued under a temporary id with the one GitHub answered: by name, else by
/// place.
fn option_renames(
    queued: &[OptionSpec],
    answered: &[FieldOption],
    renames: &mut BTreeMap<String, String>,
) {
    let mut taken = BTreeSet::new();
    for (at, spec) in queued.iter().enumerate() {
        let found = answered
            .iter()
            .enumerate()
            .find(|(n, o)| o.name == spec.name && !taken.contains(n))
            .or_else(|| {
                answered
                    .get(at)
                    .map(|o| (at, o))
                    .filter(|(n, _)| !taken.contains(n))
            });
        if let Some((n, option)) = found {
            taken.insert(n);
            if is_temporary(&spec.id) {
                renames.insert(spec.id.clone(), option.id.clone());
            }
        }
    }
}

/// GitHub answered `mutation` (entry `id`): the confirmation, with GitHub's ids handed on.
fn settle(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
    answer: Answer,
    sent: &mut Sent,
) -> Result<(), DbError> {
    let mut renames = BTreeMap::new();
    match (mutation, answer) {
        (Mutation::CreateProject(create), Answer::Project(created)) => {
            let project = &created.project;
            renames.insert(create.project_id.clone(), project.id.clone());
            let status = project
                .fields
                .iter()
                .find(|f| f.data_type == ProjectFieldType::SingleSelect && f.name == "Status");
            if let Some(status) = status {
                renames.insert(create.status_field_id.clone(), status.id.clone());
                for (temporary, name) in &create.kept {
                    if let Some(option) = status.options.iter().find(|o| &o.name == name) {
                        renames.insert(temporary.clone(), option.id.clone());
                    }
                }
            }
            let made = ProjectCreated {
                temporary_id: create.project_id.clone(),
                node_id: project.id.clone(),
                url: created.url.clone(),
            };
            let response = Response::ProjectCreated {
                created_project: created.project,
            };
            confirm(storage, id, response, renames, Some(made), sent)
        }
        (Mutation::SetFieldOptions(o), Answer::Field(field)) => {
            option_renames(&o.options, &field.options, &mut renames);
            let response = Response::FieldWritten {
                field_project: o.project_id.clone(),
                written_field: field,
            };
            confirm(storage, id, response, renames, None, sent)
        }
        (Mutation::CreateField(f), Answer::Field(field)) => {
            renames.insert(f.field_id.clone(), field.id.clone());
            if let FieldKind::SingleSelect { options } = &f.kind {
                option_renames(options, &field.options, &mut renames);
            }
            let response = Response::FieldWritten {
                field_project: f.project_id.clone(),
                written_field: field,
            };
            confirm(storage, id, response, renames, None, sent)
        }
        (Mutation::LinkRepository(l), Answer::Linked(repo)) => {
            let response = Response::RepositoryLinked {
                link_project: l.project_id.clone(),
                linked_repo: repo,
            };
            confirm(storage, id, response, renames, None, sent)
        }
        _ => write_queue::reject(
            &storage.state,
            id,
            "GitHub answered something else than what was sent".into(),
        ),
    }
}

/// The three confirmation steps, with GitHub's ids handed in step 1 to every later entry that
/// named a temporary one in `renames`, and to the Project's source row and mapping. A created
/// Project is also remembered by its temporary id, so a sources list the UI saved before it heard
/// of GitHub's id still names it.
fn confirm(
    storage: &Storage,
    id: MutationId,
    response: Response,
    renames: BTreeMap<String, String>,
    created: Option<ProjectCreated>,
    sent: &mut Sent,
) -> Result<(), DbError> {
    let mut rewrites = Vec::new();
    for entry in write_queue::entries(&storage.state)? {
        if entry.id.0 <= id.0 {
            continue;
        }
        let Some(later) = Mutation::parse(&entry.payload) else {
            continue;
        };
        if let Some(renamed) = later.with_project_ids(&renames) {
            sent.changed.extend(later.changed());
            sent.changed.extend(renamed.changed());
            rewrites.push((entry.id, to_payload(&renamed)?));
        }
    }
    sent.changed.extend(response.changed());
    if let Some(created) = &created {
        sent.changed.projects.push(created.temporary_id.clone());
    }
    let pairs: Vec<(String, String)> = renames.into_iter().collect();
    let remembered = created.as_ref().map(|c| {
        (
            format!("{CREATED_KEY}{}", c.temporary_id),
            c.node_id.clone(),
        )
    });
    write_queue::confirm_rewrite_and(storage, id, response, rewrites, move |c| {
        for (from, to) in &pairs {
            rename_in_state(c, from, to)?;
        }
        if let Some((key, value)) = &remembered {
            c.execute(
                "INSERT INTO preference (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                (key, value),
            )?;
        }
        Ok(())
    })?;
    sent.changed.created_projects.extend(created);
    Ok(())
}

/// The `project_mapping` columns that name a field.
const MAPPED_COLUMNS: [&str; 4] = [
    "status_field_id",
    "priority_field_id",
    "cycle_field_id",
    "estimate_field_id",
];

/// The `preference` key under which a created Project's temporary id names GitHub's.
const CREATED_KEY: &str = "created_project:";

/// Hands GitHub's id `to` wherever `state.db` names the temporary `from`: a chosen Project and
/// its mapping, or a mapped field.
fn rename_in_state(c: &rusqlite::Connection, from: &str, to: &str) -> rusqlite::Result<()> {
    for prefix in [WAITING_KEY, crate::auto_add::OFF_KEY] {
        c.execute(
            "UPDATE OR IGNORE preference SET key = ?2 WHERE key = ?1",
            (format!("{prefix}{from}"), format!("{prefix}{to}")),
        )?;
    }
    c.execute(
        "UPDATE OR IGNORE source SET key = ?2 WHERE kind = 'project' AND key = ?1",
        (from, to),
    )?;
    c.execute(
        "DELETE FROM source WHERE kind = 'project' AND key = ?1",
        [from],
    )?;
    c.execute(
        "UPDATE OR IGNORE project_mapping SET project_id = ?2 WHERE project_id = ?1",
        (from, to),
    )?;
    c.execute("DELETE FROM project_mapping WHERE project_id = ?1", [from])?;
    for column in MAPPED_COLUMNS {
        c.execute(
            &format!("UPDATE project_mapping SET {column} = ?2 WHERE {column} = ?1"),
            (from, to),
        )?;
    }
    Ok(())
}

/// GitHub's id for a Project created in pard, if it was confirmed: for a sources list saved with
/// the temporary one.
pub(crate) fn created_as(
    conn: &rusqlite::Connection,
    temporary_id: &str,
) -> rusqlite::Result<Option<String>> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT value FROM preference WHERE key = ?1",
        [format!("{CREATED_KEY}{temporary_id}")],
        |r| r.get(0),
    )
    .optional()
}

/// Rejects entry `id` (`mutation`) with `reason`, and with it every later entry that names what
/// it would have made: a refused create refuses the rest of its chain (ADR-0016 point 4). A
/// refused field leaves the mapping that pointed at it.
fn reject(
    storage: &Storage,
    id: MutationId,
    mutation: &Mutation,
    reason: String,
) -> Result<(), DbError> {
    let mut gone: BTreeSet<String> = BTreeSet::new();
    let because = match mutation {
        Mutation::CreateProject(c) => {
            gone.insert(c.project_id.clone());
            gone.insert(c.status_field_id.clone());
            gone.extend(c.kept.iter().map(|(id, _)| id.clone()));
            "not sent: its Project was not created"
        }
        Mutation::CreateField(f) => {
            gone.insert(f.field_id.clone());
            if let FieldKind::SingleSelect { options } = &f.kind {
                gone.extend(options.iter().map(|o| o.id.clone()));
            }
            "not sent: its field was not created"
        }
        Mutation::SetFieldOptions(o) => {
            gone.extend(
                o.options
                    .iter()
                    .filter(|o| is_temporary(&o.id))
                    .map(|o| o.id.clone()),
            );
            "not sent: its option was not created"
        }
        _ => "not sent",
    };
    let mut rejected = vec![(id, reason)];
    for entry in write_queue::entries(&storage.state)? {
        if entry.id.0 <= id.0 || entry.state == EntryState::Rejected {
            continue;
        }
        let Some(later) = Mutation::parse(&entry.payload) else {
            continue;
        };
        let names_gone = later
            .project_ids()
            .into_iter()
            .chain(later.ids())
            .any(|i| gone.contains(i));
        if names_gone {
            gone.extend(later.ids().into_iter().map(str::to_string));
            rejected.push((entry.id, because.to_string()));
        }
    }
    let fields: Vec<String> = gone.into_iter().collect();
    write_queue::reject_all_and(&storage.state, rejected, move |c| {
        for id in &fields {
            c.execute(
                "DELETE FROM preference WHERE key = ?1",
                [format!("{WAITING_KEY}{id}")],
            )?;
        }
        for field in &fields {
            for column in MAPPED_COLUMNS {
                c.execute(
                    &format!("UPDATE project_mapping SET {column} = NULL WHERE {column} = ?1"),
                    [field],
                )?;
            }
        }
        Ok(())
    })
}

/// Looks up a create left without an answer (`unknown`): about 5 s after its send, then at about
/// 30 s. Found: confirmed with what GitHub shows. Not found twice: sent again.
pub(crate) async fn look_up(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mutation: Mutation,
) -> Result<Flow, DbError> {
    sent.changed
        .projects
        .extend(mutation.project_id().map(str::to_string));
    let (sent_at, lookups) = match &mutation {
        Mutation::CreateProject(c) => (c.sent_at, c.lookups),
        Mutation::CreateField(f) => (f.sent_at, f.lookups),
        // Anything else is safe to send again (`resume`).
        _ => {
            write_queue::resend(&storage.state, vec![entry.id])?;
            return Ok(Flow::Next);
        }
    };
    let Some(sent_at) = sent_at else {
        // It never left: `sent_at` is written before every send.
        write_queue::send_again(
            &storage.state,
            entry.id,
            to_payload(&mutation)?,
            SENDING_AGAIN.into(),
        )?;
        return Ok(Flow::Next);
    };
    let due = Timestamp(
        sent_at
            + if lookups == 0 {
                FIRST_LOOKUP_MS
            } else {
                SECOND_LOOKUP_MS
            },
    );
    if entry.now < due {
        write_queue::look_up_later(
            &storage.state,
            entry.id,
            to_payload(&mutation)?,
            entry.attempts,
            LOOKING_UP.into(),
            due,
        )?;
        sent.next_wake = Some(due);
        return Ok(Flow::Stop);
    }
    let found = find(github, &mutation, sent_at).await;
    for reading in github.rate_limits() {
        if budget.observe(reading) {
            sent.readings.push(reading);
        }
    }
    let found = match found {
        Ok((found, usage)) => {
            spend(budget, entry.now, sent, usage);
            found
        }
        Err(error) => {
            // The lookup itself failed: look again later, still before anything after it.
            let attempts = entry.attempts.saturating_add(1);
            let at = Timestamp(entry.now.0 + backoff(attempts));
            write_queue::look_up_later(
                &storage.state,
                entry.id,
                to_payload(&mutation)?,
                attempts,
                LOOKING_UP.into(),
                at,
            )?;
            sent.next_wake = Some(at);
            sent.failed.push(SyncError::Github(error));
            return Ok(Flow::Stop);
        }
    };
    if let Some(answer) = found {
        settle(storage, entry.id, &mutation, answer, sent)?;
        return Ok(Flow::Next);
    }
    let mut again = mutation;
    let first = lookups == 0;
    match &mut again {
        Mutation::CreateProject(c) => {
            c.lookups = if first { 1 } else { 0 };
            c.sent_at = first.then_some(sent_at);
        }
        Mutation::CreateField(f) => {
            f.lookups = if first { 1 } else { 0 };
            f.sent_at = first.then_some(sent_at);
        }
        _ => {}
    }
    if first {
        let at = Timestamp(sent_at + SECOND_LOOKUP_MS).max(Timestamp(entry.now.0 + 1_000));
        write_queue::look_up_later(
            &storage.state,
            entry.id,
            to_payload(&again)?,
            entry.attempts,
            LOOKING_UP.into(),
            at,
        )?;
        sent.next_wake = Some(at);
        return Ok(Flow::Stop);
    }
    write_queue::send_again(
        &storage.state,
        entry.id,
        to_payload(&again)?,
        SENDING_AGAIN.into(),
    )?;
    Ok(Flow::Next)
}

/// Asks GitHub for what a lost create would have made.
async fn find(
    github: &dyn Github,
    mutation: &Mutation,
    sent_at: i64,
) -> Result<(Option<Answer>, crate::github::Usage), GithubError> {
    match mutation {
        Mutation::CreateProject(c) => {
            let found = github
                .find_created_project(CreatedProjectQuery {
                    title: c.title.clone(),
                    created_since: Timestamp(sent_at - LOOKUP_CLOCK_MARGIN_MS).to_iso(),
                })
                .await?;
            Ok((found.value.map(Answer::Project), found.usage))
        }
        Mutation::CreateField(f) => {
            let read = github.read_project(f.project_id.clone()).await?;
            let wanted = match &f.kind {
                FieldKind::SingleSelect { .. } => ProjectFieldType::SingleSelect,
                FieldKind::Iteration { .. } => ProjectFieldType::Iteration,
                FieldKind::Number => ProjectFieldType::Number,
            };
            let field = read.value.and_then(|p| {
                p.fields
                    .into_iter()
                    .find(|x| x.name == f.name && x.data_type == wanted)
            });
            Ok((field.map(Answer::Field), read.usage))
        }
        _ => Ok((None, crate::github::Usage::NONE)),
    }
}

/// Drops from the sources a Project created in pard whose create is no longer in the queue and
/// was never confirmed: refused in an earlier run (`recover` forgets refusals on open).
pub(crate) fn forget_orphans(storage: &Storage) -> Result<(), DbError> {
    let entries = write_queue::entries(&storage.state)?;
    let queued: BTreeSet<String> = overlay::parse(&entries)
        .into_iter()
        .filter_map(|(_, m)| match m {
            Mutation::CreateProject(c) => Some(c.project_id),
            _ => None,
        })
        .collect();
    storage.state.call(move |c| {
        let keys: Vec<String> = {
            let mut statement = c.prepare("SELECT key FROM source WHERE kind = 'project'")?;
            let rows = statement.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for key in keys {
            if is_temporary(&key) && !queued.contains(&key) {
                c.execute(
                    "DELETE FROM source WHERE kind = 'project' AND key = ?1",
                    [&key],
                )?;
                c.execute("DELETE FROM project_mapping WHERE project_id = ?1", [&key])?;
                c.execute(
                    "DELETE FROM preference WHERE key = ?1",
                    [format!("{WAITING_KEY}{key}")],
                )?;
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests;
