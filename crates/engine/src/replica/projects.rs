//! What a confirmed Project write puts in `cache.db` (ADR-0005 point 3): a field as GitHub
//! answered it, and a linked repository. The Project's row is changed in place, so the next read
//! of its fields finds nothing new and makes no event.

use crate::db::{DbError, Writer};
use crate::model::{ProjectField, RepoRef};

use super::{Changed, apply_project, read_project};

/// Puts `field` in the Project's fields: in place of the field with its id, else at the end.
/// Nothing when the Project was never read (its create is confirmed first, in queue order).
pub(crate) fn apply_field(
    cache: &Writer,
    project_id: &str,
    field: ProjectField,
) -> Result<Changed, DbError> {
    let id = project_id.to_string();
    let Some(mut project) = cache.call(move |c| read_project(c, &id))? else {
        return Ok(Changed::default());
    };
    match project.fields.iter_mut().find(|f| f.id == field.id) {
        Some(existing) => *existing = field,
        None => project.fields.push(field),
    }
    apply_project(cache, project)
}

/// Puts `readme` in the Project's row (`None` when empty).
pub(crate) fn apply_readme(
    cache: &Writer,
    project_id: &str,
    readme: String,
) -> Result<Changed, DbError> {
    let id = project_id.to_string();
    let Some(mut project) = cache.call(move |c| read_project(c, &id))? else {
        return Ok(Changed::default());
    };
    project.readme = Some(readme).filter(|r| !r.is_empty());
    apply_project(cache, project)
}

/// Adds `repo` to the Project's linked repositories, unless it is there.
pub(crate) fn apply_link(
    cache: &Writer,
    project_id: &str,
    repo: RepoRef,
) -> Result<Changed, DbError> {
    let id = project_id.to_string();
    let Some(mut project) = cache.call(move |c| read_project(c, &id))? else {
        return Ok(Changed::default());
    };
    if project.repositories.contains(&repo) {
        return Ok(Changed::default());
    }
    project.repositories.push(repo);
    apply_project(cache, project)
}
