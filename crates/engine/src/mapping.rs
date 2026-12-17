//! Which of a Project's fields play pard's status, priority, cycle and estimate, and what their options
//! mean (ADR-0011 decision 3).
//!
//! Detection is pure and runs on the first read of a Project. Its result is stored per Project
//! in `state.db` and never overwritten by later reads, so a correction by the user stays; only
//! a Project with no stored mapping is detected again (after `state.db` was deleted, say).
//!
//! Names are compared ignoring case, diacritics and punctuation, in several languages.

use rusqlite::{Connection, OptionalExtension, params};

use crate::db::{DbError, Writer};
use crate::model::{
    MappedPriorityOption, MappedStatusOption, ProjectField, ProjectInfo, ProjectMapping,
    RemoteProject,
};
use crate::planning_copy::detect::{detect, priority_levels, status_meaning};

/// A chosen Project for the UI. `title` is the one the user knows (the source's), else the
/// Project's own; `remote` is `None` until its fields are read.
pub(crate) fn project_info(
    id: &str,
    title: &str,
    remote: Option<RemoteProject>,
    mapping: ProjectMapping,
) -> ProjectInfo {
    let fields_loaded = remote.is_some();
    let (remote_title, fields, repositories, url, readme, short_description, views) = remote
        .map(|p| {
            (
                p.title,
                p.fields,
                p.repositories,
                p.url,
                p.readme,
                p.short_description,
                p.views,
            )
        })
        .unwrap_or_default();
    let find = |id: &Option<String>| -> Option<&ProjectField> {
        let id = id.as_deref()?;
        fields.iter().find(|f| f.id == id)
    };
    let status = find(&mapping.status_field_id);
    let priority = find(&mapping.priority_field_id);
    let cycle = find(&mapping.cycle_field_id);
    let estimate = find(&mapping.estimate_field_id);
    let status_options = status
        .map(|f| {
            f.options
                .iter()
                .map(|o| MappedStatusOption {
                    id: o.id.clone(),
                    name: o.name.clone(),
                    meaning: status_meaning(&o.name),
                })
                .collect()
        })
        .unwrap_or_default();
    let priority_options = priority
        .map(|f| {
            f.options
                .iter()
                .zip(priority_levels(&f.options))
                .map(|(o, level)| MappedPriorityOption {
                    id: o.id.clone(),
                    name: o.name.clone(),
                    level,
                })
                .collect()
        })
        .unwrap_or_default();
    let info = ProjectInfo {
        id: id.to_string(),
        title: if title.is_empty() {
            remote_title
        } else {
            title.to_string()
        },
        status_field_name: status.map(|f| f.name.clone()),
        priority_field_name: priority.map(|f| f.name.clone()),
        cycle_field_name: cycle.map(|f| f.name.clone()),
        estimate_field_name: estimate.map(|f| f.name.clone()),
        status_options,
        priority_options,
        iterations: cycle.map(|f| f.iterations.clone()).unwrap_or_default(),
        mapping,
        fields: Vec::new(),
        fields_loaded,
        repositories,
        url: Some(url).filter(|u| !u.is_empty()),
        readme,
        short_description,
        views,
        initial_status: None,
        status_set_by_github: false,
        github_status: None,
        write: None,
    };
    ProjectInfo { fields, ..info }
}

/// The mapping stored for a Project, if any.
pub(crate) fn load(
    conn: &Connection,
    project_id: &str,
) -> rusqlite::Result<Option<ProjectMapping>> {
    conn.query_row(
        "SELECT status_field_id, priority_field_id, cycle_field_id, estimate_field_id
         FROM project_mapping WHERE project_id = ?1",
        [project_id],
        |r| {
            Ok(ProjectMapping {
                status_field_id: r.get(0)?,
                priority_field_id: r.get(1)?,
                cycle_field_id: r.get(2)?,
                estimate_field_id: r.get(3)?,
            })
        },
    )
    .optional()
}

/// Detects and stores a Project's mapping unless one is stored already. A stored mapping, the
/// user's correction included, is never overwritten here.
pub(crate) fn detect_once(state: &Writer, project: &RemoteProject) -> Result<(), DbError> {
    let id = project.id.clone();
    let detected = detect(&project.fields);
    state.call(move |c| {
        c.execute(
            "INSERT INTO project_mapping
                 (project_id, status_field_id, priority_field_id, cycle_field_id,
                  estimate_field_id)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (project_id) DO NOTHING",
            params![
                id,
                detected.status_field_id,
                detected.priority_field_id,
                detected.cycle_field_id,
                detected.estimate_field_id
            ],
        )
        .map(|_| ())
    })
}

/// Stores the user's mapping for a Project, replacing whatever was there.
pub(crate) fn save(
    state: &Writer,
    project_id: &str,
    mapping: ProjectMapping,
) -> Result<(), DbError> {
    let id = project_id.to_string();
    state.call(move |c| store(c, &id, &mapping))
}

/// Writes a Project's mapping, replacing whatever was there.
pub(crate) fn store(
    c: &Connection,
    project_id: &str,
    mapping: &ProjectMapping,
) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO project_mapping
             (project_id, status_field_id, priority_field_id, cycle_field_id, estimate_field_id)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (project_id) DO UPDATE SET
             status_field_id = excluded.status_field_id,
             priority_field_id = excluded.priority_field_id,
             cycle_field_id = excluded.cycle_field_id,
             estimate_field_id = excluded.estimate_field_id",
        params![
            project_id,
            mapping.status_field_id,
            mapping.priority_field_id,
            mapping.cycle_field_id,
            mapping.estimate_field_id
        ],
    )
    .map(|_| ())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::fake::scenario::{iteration, project, single_select};
    use crate::model::{PriorityLevel, StatusMeaning};
    use PriorityLevel::{Low, Urgent};

    #[test]
    fn project_info_keeps_the_projects_option_order_and_the_mapped_names() {
        let remote = project(
            "P",
            "Roadmap",
            vec![
                single_select("Status", &["Done", "Backlog", "In review"]),
                single_select("Prioridade", &["Baixa", "Urgente"]),
                iteration("Ciclo", 2),
            ],
        );
        let mapping = detect(&remote.fields);
        let info = project_info("P", "", Some(remote.clone()), mapping.clone());
        assert!(info.fields_loaded);
        assert_eq!(
            info.title, "Roadmap",
            "the Project's own title when none is known"
        );
        assert_eq!(info.fields, remote.fields);
        assert_eq!(info.status_field_name.as_deref(), Some("Status"));
        assert_eq!(info.priority_field_name.as_deref(), Some("Prioridade"));
        assert_eq!(info.cycle_field_name.as_deref(), Some("Ciclo"));
        let status: Vec<(&str, StatusMeaning)> = info
            .status_options
            .iter()
            .map(|o| (o.name.as_str(), o.meaning))
            .collect();
        assert_eq!(
            status,
            [
                ("Done", StatusMeaning::Done),
                ("Backlog", StatusMeaning::Backlog),
                ("In review", StatusMeaning::InProgress)
            ]
        );
        let priority: Vec<(&str, PriorityLevel)> = info
            .priority_options
            .iter()
            .map(|o| (o.name.as_str(), o.level))
            .collect();
        assert_eq!(priority, [("Baixa", Low), ("Urgente", Urgent)]);
        assert_eq!(info.iterations.len(), 2);

        let named = project_info("P", "My roadmap", Some(remote), ProjectMapping::default());
        assert_eq!(named.title, "My roadmap");
        assert_eq!(
            named.status_field_name, None,
            "nothing mapped, nothing named"
        );
        assert!(named.status_options.is_empty());

        let unread = project_info("P", "", None, mapping);
        assert!(!unread.fields_loaded);
        assert!(unread.fields.is_empty());
        assert_eq!(unread.status_field_name, None);
    }
}
