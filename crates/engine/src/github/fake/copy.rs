//! The Projects the planning copy reads, in the fake GitHub (ADR-0012): which Projects the token
//! can read, their fields and items page by page, a token without the Projects scope, and a read
//! that fails part way.

use std::collections::BTreeMap;

use super::FakeGithub;
use crate::github::{
    COPY_ITEMS_PER_PAGE, COPY_PAGE_POINTS, CopyAnswer, CopyHead, CopyItem, CopyPage, CopyQuery,
    CopyableProject, CopyableProjects, GithubError, Metered, Usage,
};
use crate::model::ProjectField;

#[derive(Debug, Default)]
pub(super) struct FakeCopy {
    projects: Vec<CopyableProject>,
    data: BTreeMap<String, (Vec<ProjectField>, Vec<CopyItem>)>,
    /// Items per page; GitHub's is [`COPY_ITEMS_PER_PAGE`].
    page_size: Option<usize>,
    needs_permission: bool,
    /// The first page leaves out the Project's title and fields.
    omit_head: bool,
    list_error: Option<GithubError>,
    /// Fails the read of the page at this index (from 0), once.
    page_failures: BTreeMap<usize, GithubError>,
}

impl FakeGithub {
    /// A Project the planning copy can read, with its fields and items in the Project's order.
    pub fn put_project_to_copy(
        &self,
        project: CopyableProject,
        fields: Vec<ProjectField>,
        items: Vec<CopyItem>,
    ) {
        let mut state = self.lock();
        state.copy.data.insert(project.id.clone(), (fields, items));
        state.copy.projects.retain(|p| p.id != project.id);
        state.copy.projects.push(project);
    }

    /// Replaces a Project's items, as someone editing it on github.com.
    pub fn set_project_to_copy_items(&self, project_id: &str, items: Vec<CopyItem>) {
        if let Some(data) = self.lock().copy.data.get_mut(project_id) {
            data.1 = items;
        }
    }

    /// Pages of a Project read hold this many items (GitHub: [`COPY_ITEMS_PER_PAGE`]).
    pub fn set_copy_page_size(&self, size: usize) {
        self.lock().copy.page_size = Some(size.max(1));
    }

    /// The token lacks `project` and `read:project` (or has them again).
    pub fn set_copy_needs_permission(&self, missing: bool) {
        self.lock().copy.needs_permission = missing;
    }

    /// The first page of a read comes without the Project's title and fields.
    pub fn set_copy_without_head(&self, omit: bool) {
        self.lock().copy.omit_head = omit;
    }

    /// Listing the Projects fails with `error` until cleared with `None`.
    pub fn set_copy_list_error(&self, error: Option<GithubError>) {
        self.lock().copy.list_error = error;
    }

    /// The read of page `index` (from 0) fails with `error`, once.
    pub fn fail_copy_page_once(&self, index: usize, error: GithubError) {
        self.lock().copy.page_failures.insert(index, error);
    }

    pub(super) fn copyable_projects(&self) -> Result<Metered<CopyableProjects>, GithubError> {
        let usage = Usage::graphql(1);
        self.charge("list_copyable_projects", usage);
        let state = self.lock();
        if let Some(error) = &state.copy.list_error {
            return Err(error.clone());
        }
        let value = if state.copy.needs_permission {
            CopyableProjects::NeedsPermission
        } else {
            CopyableProjects::Found(state.copy.projects.clone())
        };
        Ok(Metered { value, usage })
    }

    pub(super) fn copy_page(&self, query: &CopyQuery) -> Result<Metered<CopyAnswer>, GithubError> {
        let usage = Usage::graphql(COPY_PAGE_POINTS);
        self.charge("read_project_for_copy", usage);
        let mut state = self.lock();
        if state.copy.needs_permission {
            return Ok(Metered {
                value: CopyAnswer::NeedsPermission,
                usage,
            });
        }
        let size = state.copy.page_size.unwrap_or(COPY_ITEMS_PER_PAGE);
        let start: usize = query
            .after
            .as_deref()
            .and_then(|a| a.parse().ok())
            .unwrap_or(0);
        if let Some(error) = state.copy.page_failures.remove(&(start / size)) {
            return Err(error);
        }
        let Some((fields, items)) = state.copy.data.get(&query.project_id) else {
            return Err(GithubError::NotFound(query.project_id.clone()));
        };
        let end = start.saturating_add(size);
        let head = (start == 0 && !state.copy.omit_head).then(|| CopyHead {
            id: query.project_id.clone(),
            title: state
                .copy
                .projects
                .iter()
                .find(|p| p.id == query.project_id)
                .map(|p| p.title.clone())
                .unwrap_or_default(),
            fields: fields.clone(),
        });
        let page = CopyPage {
            head,
            items: items.iter().skip(start).take(size).cloned().collect(),
            end_cursor: (items.len() > end).then(|| end.to_string()),
        };
        Ok(Metered {
            value: CopyAnswer::Page(page),
            usage,
        })
    }
}
