//! Project writes in the fake GitHub: create a Project, replace a field's options, add a field,
//! link a repository, and the lookups of a create whose answer was lost. Like GitHub (api-proof.md
//! › Create and adapt Projects): a new Project has the built-in `Status` field (`Todo`,
//! `In Progress`, `Done`); replacing options keeps those sent with their id and deletes the rest,
//! clearing the item values that used them.

use std::collections::BTreeMap;

use super::{FakeGithub, State};
use crate::clock::Timestamp;
use crate::github::{
    CreatedProject, CreatedProjectQuery, FieldOptions, GithubError, Metered, NewField,
    NewFieldKind, NewProject, ReadmeChange, RepositoryLink, Usage,
};
use crate::model::{
    FieldIteration, FieldOption, ProjectField, ProjectFieldType, RemoteProject, RepoRef,
};

/// What the fake keeps about Project writes.
#[derive(Debug, Default)]
pub(super) struct ProjectWrites {
    /// Numbers the ids the fake gives Projects, fields and options.
    last_id: u64,
    /// Projects created through `create_project`: id → when, by whom, and their URL.
    created: BTreeMap<String, (Timestamp, String, String)>,
    /// Every `set_field_options` received, in order: tests check which option ids were sent.
    option_requests: Vec<FieldOptions>,
}

impl ProjectWrites {
    fn next(&mut self, prefix: &str) -> String {
        self.last_id += 1;
        format!("{prefix}_{}", self.last_id)
    }
}

impl FakeGithub {
    /// Every `set_field_options` the fake received, oldest first.
    pub fn option_requests(&self) -> Vec<FieldOptions> {
        self.lock().project_writes.option_requests.clone()
    }

    /// The Project as GitHub holds it now: title, fields and repositories.
    pub fn project_now(&self, project_id: &str) -> Option<RemoteProject> {
        self.lock().project_meta.get(project_id).cloned()
    }

    /// Every Project with this title, as GitHub holds them now.
    pub fn projects_titled(&self, title: &str) -> Vec<RemoteProject> {
        self.lock()
            .project_meta
            .values()
            .filter(|p| p.title == title)
            .cloned()
            .collect()
    }
}

impl State {
    /// After pard's own write to a Project's layout, the real adapter forgets the layout, so its
    /// next read finds the new one. The fake drops what it knows without charging that find,
    /// which the tests' budgets count apart.
    fn layout_changed(&mut self, project_id: &str) {
        self.known_layouts.remove(project_id);
    }

    pub(super) fn create_project(
        &mut self,
        new: NewProject,
    ) -> Result<Metered<CreatedProject>, GithubError> {
        self.begin_write("create_project")?;
        if !self.repos.contains_key(&new.repo) {
            return Err(GithubError::NotFound(new.repo.full_name()));
        }
        let at = self.clock.as_ref().map_or(Timestamp(0), |c| c.now());
        let login = self
            .viewer
            .as_ref()
            .map(|v| v.login.clone())
            .unwrap_or_default();
        let id = self.project_writes.next("PVT");
        let status = ProjectField {
            id: self.project_writes.next("PVTSSF"),
            name: "Status".into(),
            data_type: ProjectFieldType::SingleSelect,
            options: ["Todo", "In Progress", "Done"]
                .into_iter()
                .map(|name| FieldOption {
                    id: self.project_writes.next("opt"),
                    name: name.into(),
                })
                .collect(),
            iterations: vec![],
        };
        let number = self.project_writes.created.len() + 1;
        let url = format!("https://github.com/users/{login}/projects/{number}");
        let project = RemoteProject {
            id: id.clone(),
            title: new.title,
            fields: vec![status],
            repositories: vec![new.repo],
            // A new Project starts with these on (api-proof.md › Create and adapt Projects).
            workflows: [
                "Item closed",
                "Pull request merged",
                "Auto-close issue",
                "Auto-add sub-issues to project",
                "Pull request linked to issue",
                crate::model::ITEM_ADDED_WORKFLOW,
            ]
            .into_iter()
            .map(|name| crate::model::ProjectWorkflow {
                id: format!("PWF_{name}"),
                name: name.to_string(),
                enabled: true,
                created_at: at.to_iso(),
                updated_at: at.to_iso(),
            })
            .collect(),
            url: url.clone(),
            readme: None,
            short_description: None,
            views: vec![],
        };
        self.project_writes.created.insert(
            id.clone(),
            (Timestamp(at.0 - self.clock_behind_ms), login, url.clone()),
        );
        self.projects.entry(id.clone()).or_default();
        self.project_meta.insert(id, project.clone());
        self.answer(CreatedProject { project, url })
    }

    pub(super) fn set_field_options(
        &mut self,
        change: FieldOptions,
    ) -> Result<Metered<ProjectField>, GithubError> {
        self.begin_write("set_field_options")?;
        self.project_writes.option_requests.push(change.clone());
        self.layout_changed(&change.project_id);
        let mut ids = Vec::new();
        for input in &change.options {
            ids.push(match &input.id {
                Some(id) => id.clone(),
                None => self.project_writes.next("opt"),
            });
        }
        let project = self
            .project_meta
            .get_mut(&change.project_id)
            .ok_or_else(|| GithubError::NotFound(change.project_id.clone()))?;
        let field = project
            .fields
            .iter_mut()
            .find(|f| f.id == change.field_id)
            .ok_or_else(|| GithubError::NotFound(change.field_id.clone()))?;
        if let Some(unknown) = change
            .options
            .iter()
            .filter_map(|o| o.id.as_ref())
            .find(|id| !field.options.iter().any(|o| &o.id == *id))
        {
            return Err(GithubError::Unexpected(format!(
                "{unknown} is not an option of {}",
                field.name
            )));
        }
        let old = std::mem::take(&mut field.options);
        field.options = change
            .options
            .iter()
            .zip(ids)
            .map(|(input, id)| FieldOption {
                id,
                name: input.name.clone(),
            })
            .collect();
        // Item values follow their option by id: renamed with it, cleared when it is gone.
        let renamed: BTreeMap<String, Option<String>> = old
            .iter()
            .map(|o| {
                let now = field.options.iter().find(|n| n.id == o.id);
                (o.name.clone(), now.map(|n| n.name.clone()))
            })
            .collect();
        let (name, answer) = (field.name.clone(), field.clone());
        let now = self.now()?;
        for item in self.projects.entry(change.project_id).or_default() {
            let Some(value) = item.fields.get(&name).cloned() else {
                continue;
            };
            match renamed.get(&value) {
                Some(Some(new)) if *new == value => continue,
                Some(Some(new)) => {
                    item.fields.insert(name.clone(), new.clone());
                }
                _ => {
                    item.fields.remove(&name);
                }
            }
            item.updated_at.clone_from(&now);
        }
        self.answer(answer)
    }

    pub(super) fn create_field(
        &mut self,
        new: NewField,
    ) -> Result<Metered<ProjectField>, GithubError> {
        self.begin_write("create_field")?;
        self.layout_changed(&new.project_id);
        let project = self
            .project_meta
            .get(&new.project_id)
            .ok_or_else(|| GithubError::NotFound(new.project_id.clone()))?;
        if project.fields.iter().any(|f| f.name == new.name) {
            return Err(GithubError::Unexpected(
                "Name has already been taken".into(),
            ));
        }
        let (data_type, options, iterations) = match new.kind {
            NewFieldKind::SingleSelect(options) => (
                ProjectFieldType::SingleSelect,
                options
                    .into_iter()
                    .map(|o| FieldOption {
                        id: self.project_writes.next("opt"),
                        name: o.name,
                    })
                    .collect(),
                vec![],
            ),
            NewFieldKind::Iteration {
                start_date,
                duration,
                titles,
            } => (
                ProjectFieldType::Iteration,
                vec![],
                titles
                    .into_iter()
                    .map(|title| FieldIteration {
                        id: self.project_writes.next("it"),
                        title,
                        start_date: start_date.clone(),
                        duration,
                    })
                    .collect(),
            ),
            NewFieldKind::Number => (ProjectFieldType::Number, vec![], vec![]),
        };
        let field = ProjectField {
            id: self.project_writes.next("PVTF"),
            name: new.name,
            data_type,
            options,
            iterations,
        };
        if let Some(project) = self.project_meta.get_mut(&new.project_id) {
            project.fields.push(field.clone());
        }
        self.answer(field)
    }

    /// As the real adapter, the layout it remembers takes the readme written, so a later `304`
    /// items read never brings back the old one.
    pub(super) fn set_project_readme(
        &mut self,
        change: ReadmeChange,
    ) -> Result<Metered<String>, GithubError> {
        self.begin_write("set_project_readme")?;
        let readme = Some(change.readme.clone()).filter(|r| !r.is_empty());
        let project = self
            .project_meta
            .get_mut(&change.project_id)
            .ok_or_else(|| GithubError::NotFound(change.project_id.clone()))?;
        project.readme = readme.clone();
        if let Some(known) = self.known_layouts.get_mut(&change.project_id) {
            known.readme = readme;
        }
        self.answer(change.readme)
    }

    pub(super) fn link_repository(
        &mut self,
        link: RepositoryLink,
    ) -> Result<Metered<RepoRef>, GithubError> {
        self.begin_write("link_repository")?;
        self.layout_changed(&link.project_id);
        if !self.repos.contains_key(&link.repo) {
            return Err(GithubError::NotFound(link.repo.full_name()));
        }
        let project = self
            .project_meta
            .get_mut(&link.project_id)
            .ok_or_else(|| GithubError::NotFound(link.project_id.clone()))?;
        if !project.repositories.contains(&link.repo) {
            project.repositories.push(link.repo.clone());
        }
        self.answer(link.repo)
    }

    pub(super) fn find_created_project(
        &mut self,
        query: &CreatedProjectQuery,
    ) -> Metered<Option<CreatedProject>> {
        let usage = Usage::graphql(1);
        self.calls.push(("find_created_project", usage));
        let login = self
            .viewer
            .as_ref()
            .map(|v| v.login.clone())
            .unwrap_or_default();
        let found = self
            .project_writes
            .created
            .iter()
            .filter(|(_, (at, by, _))| *by == login && at.to_iso() >= query.created_since)
            .find_map(|(id, (_, _, url))| {
                let project = self.project_meta.get(id)?;
                (project.title == query.title).then(|| CreatedProject {
                    project: project.clone(),
                    url: url.clone(),
                })
            });
        Metered {
            value: found,
            usage,
        }
    }

    pub(super) fn read_project(&mut self, project_id: &str) -> Metered<Option<RemoteProject>> {
        let usage = Usage::graphql(1);
        self.calls.push(("read_project", usage));
        Metered {
            value: self.project_meta.get(project_id).cloned(),
            usage,
        }
    }
}
