//! Creating pard's default Project and adding a field an imported one lacks (milestone 3;
//! ADR-0011 decisions 2 and 4). Like every write, neither waits on GitHub: the Project shows at
//! once, chosen and mapped, and the Sender sends the chain in the background (ADR-0005).

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::{App, emit_changed, queued};
use engine::model::RepoRef;

/// A Project created in pard took GitHub's `node_id`: the UI moves what pointed at the temporary
/// one and says where the Project's auto-add settings are (the sources picker).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct ProjectCreated {
    pub temporary_id: String,
    pub node_id: String,
    pub url: String,
}

/// A field pard can add to a Project that lacks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum MissingFieldView {
    Priority,
    Cycle,
    Estimate,
}

pub(crate) fn emit_created(app: &AppHandle, changed: &engine::Changed) {
    for created in &changed.created_projects {
        let _sent = ProjectCreated {
            temporary_id: created.temporary_id.clone(),
            node_id: created.node_id.clone(),
            url: created.url.clone(),
        }
        .emit(app);
    }
}

/// Creates pard's default Project, titled `title`, for `repos` (`owner/name`, the first one
/// linked at creation): Status with pard's six options, Priority, Cycle and Estimate. It becomes
/// a chosen source at once under `temporary_id` (`new-…`), mapped; `projectCreated` tells when it
/// has GitHub's id. The open issues of `repos` go into it, those of a repository not read yet
/// once its first read ends. Fails, with nothing queued, for an empty title, no repository, or a
/// used or malformed id.
#[tauri::command]
pub(crate) async fn create_project(
    app: AppHandle,
    state: State<'_, App>,
    temporary_id: String,
    title: String,
    repos: Vec<String>,
) -> Result<(), String> {
    let mut parsed = Vec::new();
    for full_name in &repos {
        parsed.push(repo_ref(full_name)?);
    }
    queued(
        &app,
        &state,
        engine::Action::CreateProject {
            temporary_id,
            title,
            repos: parsed,
        },
    )
    .map(|_| ())
}

fn repo_ref(full_name: &str) -> Result<RepoRef, String> {
    let (owner, name) = full_name
        .split_once('/')
        .ok_or_else(|| format!("{full_name} is not owner/name"))?;
    Ok(RepoRef::new(owner.trim(), name.trim()))
}

/// Replaces the chosen Project `project_id`'s readme (Markdown; empty clears it). It shows at
/// once and is sent in the background; a refusal rolls it back with GitHub's reason.
#[tauri::command]
pub(crate) async fn set_project_readme(
    app: AppHandle,
    state: State<'_, App>,
    project_id: String,
    readme: String,
) -> Result<(), String> {
    queued(
        &app,
        &state,
        engine::Action::SetProjectReadme { project_id, readme },
    )
    .map(|_| ())
}

/// Links the repository `repo` (`owner/name`) to the chosen Project `project_id` (ADR-0011
/// decision 2). It shows at once; its open issues are then added to the Project.
#[tauri::command]
pub(crate) async fn link_repository(
    app: AppHandle,
    state: State<'_, App>,
    project_id: String,
    repo: String,
) -> Result<(), String> {
    let repo = repo_ref(&repo)?;
    queued(
        &app,
        &state,
        engine::Action::LinkRepository { project_id, repo },
    )
    .map(|_| ())
}

/// Adds `field` to the chosen Project `project_id`, with pard's options, and maps it at once.
/// Fails, with nothing queued, when the Project has such a field or its fields were not read.
#[tauri::command]
pub(crate) async fn add_project_field(
    app: AppHandle,
    state: State<'_, App>,
    project_id: String,
    field: MissingFieldView,
) -> Result<(), String> {
    let field = match field {
        MissingFieldView::Priority => engine::MissingField::Priority,
        MissingFieldView::Cycle => engine::MissingField::Cycle,
        MissingFieldView::Estimate => engine::MissingField::Estimate,
    };
    queued(
        &app,
        &state,
        engine::Action::AddProjectField { project_id, field },
    )
    .map(|_| ())
}

/// Chooses the status option new issues of the chosen Project `project_id` get (`null`: the
/// Project's default; owner, 2026-12-11): the UI hears it as a `changed` of that Project.
#[tauri::command]
pub(crate) async fn set_initial_status(
    app: AppHandle,
    state: State<'_, App>,
    project_id: String,
    option_id: Option<String>,
) -> Result<(), String> {
    let changed = state
        .engine
        .set_initial_status(&project_id, option_id)
        .map_err(|e| e.to_string())?;
    emit_changed(&app, &changed);
    Ok(())
}

/// Whether the sources picker's "Create a Project" comes checked: only on the first setup, and
/// never again once repositories were saved without a Project.
#[tauri::command]
pub(crate) async fn create_project_checked(state: State<'_, App>) -> Result<bool, String> {
    state
        .engine
        .create_project_checked()
        .map_err(|e| e.to_string())
}

/// Remembers that repositories were saved without creating a Project.
#[tauri::command]
pub(crate) async fn decline_project(state: State<'_, App>) -> Result<(), String> {
    state.engine.decline_project().map_err(|e| e.to_string())
}

/// Opens the Workflows page of the Project `project_id` on github.com in the browser, where
/// GitHub's auto-add is turned on (ADR-0011 decision 8). Only such a page: anything else is
/// refused. The Project's workflows are read again when the window is focused next (Issue #35):
/// whatever was changed there shows at once.
#[tauri::command]
pub(crate) async fn open_workflows(
    app: AppHandle,
    state: State<'_, App>,
    project_id: String,
    url: String,
) -> Result<(), String> {
    if !is_workflows_page(&url) {
        return Err(format!(
            "{url} is not a Project's workflows page on github.com"
        ));
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())?;
    state.workflows_opened.record(project_id);
    Ok(())
}

/// Reads the chosen Projects' workflows now (Issue #35): `project_id`'s, or every chosen
/// Project's with `null`. One batched read covers them all for 1 GraphQL point, and still
/// waits while the Budget holds GraphQL.
#[tauri::command]
pub(crate) async fn refresh_project_workflows(
    state: State<'_, App>,
    project_id: Option<String>,
) -> Result<(), String> {
    state
        .engine
        .refresh_project_workflows(project_id.map(|id| vec![id]))
        .await;
    state.wake.notify_one();
    Ok(())
}

/// The Projects whose Workflows page was opened since the window was last focused: their
/// workflows are read when the user comes back (Issue #35), and only then, so it costs nothing
/// while idle.
#[derive(Debug, Default)]
pub(crate) struct WorkflowsOpened(std::sync::Mutex<std::collections::BTreeSet<String>>);

impl WorkflowsOpened {
    /// Remembers that `project_id`'s Workflows page was opened. Opened again, it is kept once.
    pub(crate) fn record(&self, project_id: String) {
        if let Ok(mut opened) = self.0.lock() {
            opened.insert(project_id);
        }
    }

    /// The Projects opened since the last call, once each; `None` when there are none.
    pub(crate) fn drain(&self) -> Option<Vec<String>> {
        let mut opened = self.0.lock().ok()?;
        let drained: Vec<String> = std::mem::take(&mut *opened).into_iter().collect();
        (!drained.is_empty()).then_some(drained)
    }
}

/// `https://github.com/<users|orgs>/<login>/projects/<number>/workflows`.
fn is_workflows_page(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://github.com/") else {
        return false;
    };
    let parts: Vec<&str> = path.split('/').collect();
    let safe = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    matches!(
        parts.as_slice(),
        [kind, login, "projects", number, "workflows"]
            if (*kind == "users" || *kind == "orgs")
                && safe(login)
                && !number.is_empty()
                && number.chars().all(|c| c.is_ascii_digit())
    )
}

#[cfg(test)]
mod tests {
    use super::{WorkflowsOpened, is_workflows_page};

    /// Issue #35: back from GitHub, the Projects whose Workflows page was opened are read once,
    /// each once however many times it was opened.
    #[test]
    fn opened_workflows_pages_are_drained_once_on_focus_return() {
        let opened = WorkflowsOpened::default();
        assert_eq!(opened.drain(), None, "nothing opened, nothing to read");
        opened.record("PVT_2".into());
        opened.record("PVT_1".into());
        opened.record("PVT_2".into());
        assert_eq!(
            opened.drain(),
            Some(vec!["PVT_1".to_string(), "PVT_2".to_string()])
        );
        assert_eq!(opened.drain(), None, "read once per return");
    }

    #[test]
    fn only_a_projects_workflows_page_on_github_opens() {
        assert!(is_workflows_page(
            "https://github.com/users/kuxyy/projects/12/workflows"
        ));
        assert!(is_workflows_page(
            "https://github.com/orgs/acme-co/projects/3/workflows"
        ));
        for other in [
            "https://github.com/users/kuxyy/projects/12",
            "http://github.com/users/kuxyy/projects/12/workflows",
            "https://github.com.evil.io/users/kuxyy/projects/12/workflows",
            "https://github.com/users/kuxyy/projects/x/workflows",
            "https://github.com/users/../projects/12/workflows",
            "file:///etc/passwd",
        ] {
            assert!(!is_workflows_page(other), "{other}");
        }
    }
}
