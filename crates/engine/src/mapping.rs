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
    FieldOption, MappedPriorityOption, MappedStatusOption, PriorityLevel, ProjectField,
    ProjectFieldType, ProjectInfo, ProjectMapping, RemoteProject, StatusMeaning,
};

/// Field names that mean priority, normalized.
const PRIORITY_FIELD_NAMES: &[&str] = &[
    "priority",
    "priorities",
    "prioridade",
    "prioridad",
    "priorite",
    "prioritat",
    "prio",
    "urgency",
    "urgencia",
    "importance",
    "importancia",
    "severity",
    "severidade",
];

/// Number field names that mean an estimate, normalized.
const ESTIMATE_FIELD_NAMES: &[&str] = &[
    "estimate",
    "estimates",
    "estimation",
    "estimativa",
    "estimacion",
    "points",
    "point",
    "pontos",
    "puntos",
    "size",
    "tamanho",
];

/// Option words per priority level, normalized, checked from the most urgent down.
const PRIORITY_WORDS: &[(PriorityLevel, &[&str])] = &[
    (
        PriorityLevel::Urgent,
        &[
            "p0", "urgent", "urgente", "critical", "critica", "critico", "critique", "blocker",
            "highest",
        ],
    ),
    (
        PriorityLevel::High,
        &["p1", "high", "alta", "alto", "haute"],
    ),
    (
        PriorityLevel::Medium,
        &["p2", "medium", "normal", "media", "medio", "moyenne"],
    ),
    (
        PriorityLevel::Low,
        &[
            "p3", "p4", "low", "lowest", "baixa", "baixo", "baja", "bajo", "basse", "minor",
        ],
    ),
];

/// Status option phrases per meaning, normalized. Checked in this order, so `Won't do` is
/// canceled before `do` could match anything, and `In review` is in progress.
const STATUS_PHRASES: &[(StatusMeaning, &[&str])] = &[
    (
        StatusMeaning::Canceled,
        &[
            "canceled",
            "cancelled",
            "cancel",
            "won t do",
            "wont do",
            "wontfix",
            "won t fix",
            "duplicate",
            "cancelado",
            "cancelada",
            "duplicado",
            "duplicada",
            "descartado",
            "descartada",
        ],
    ),
    (
        StatusMeaning::Done,
        &[
            "done",
            "completed",
            "complete",
            "closed",
            "shipped",
            "released",
            "resolved",
            "feito",
            "feita",
            "concluido",
            "concluida",
            "finalizado",
            "finalizada",
            "hecho",
            "terminado",
            "terminada",
            "pronto",
        ],
    ),
    (
        StatusMeaning::InProgress,
        &[
            "in progress",
            "doing",
            "started",
            "wip",
            "in review",
            "review",
            "reviewing",
            "blocked",
            "testing",
            "qa",
            "em andamento",
            "em progresso",
            "em revisao",
            "revisao",
            "bloqueado",
            "bloqueada",
            "fazendo",
            "en progreso",
            "en curso",
        ],
    ),
    (
        StatusMeaning::Backlog,
        &["backlog", "icebox", "triage", "triagem", "inbox", "someday"],
    ),
    (
        StatusMeaning::Todo,
        &[
            "todo",
            "to do",
            "ready",
            "planned",
            "next",
            "up next",
            "a fazer",
            "pendente",
            "por hacer",
        ],
    ),
];

/// Lowercase, without diacritics, with every run of other characters turned into one space.
pub(crate) fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = true;
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = fold(c);
        if c.is_alphanumeric() {
            out.push(c);
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim_end().to_string()
}

/// A Latin letter without its diacritic; any other character as it is.
fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        'ý' | 'ÿ' => 'y',
        other => other,
    }
}

/// True when `phrase` (normalized) is `text` (normalized) or a run of whole words in it.
fn has_phrase(text: &str, phrase: &str) -> bool {
    text == phrase
        || text.starts_with(&format!("{phrase} "))
        || text.ends_with(&format!(" {phrase}"))
        || text.contains(&format!(" {phrase} "))
}

fn is_status_field(field: &ProjectField) -> bool {
    field.data_type == ProjectFieldType::SingleSelect && normalize(&field.name) == "status"
}

/// The level an option's name says, if it says one.
fn level_by_name(name: &str) -> Option<PriorityLevel> {
    let name = normalize(name);
    let words: Vec<&str> = name.split(' ').collect();
    PRIORITY_WORDS
        .iter()
        .find(|(_, known)| words.iter().any(|w| known.contains(w)))
        .map(|(level, _)| *level)
}

/// The level of the option at `index` of `count`, by order: the top is the most urgent.
fn level_by_order(index: usize, count: usize) -> PriorityLevel {
    use PriorityLevel::{High, Low, Medium, Urgent};
    let order: &[PriorityLevel] = match count {
        0 | 1 => &[Urgent],
        2 => &[Urgent, Low],
        3 => &[Urgent, High, Low],
        _ => &[Urgent, High, Medium, Low],
    };
    order.get(index).copied().unwrap_or(Low)
}

/// Each option's level: by its name, else by its place in the Project's order.
pub(crate) fn priority_levels(options: &[FieldOption]) -> Vec<PriorityLevel> {
    options
        .iter()
        .enumerate()
        .map(|(index, option)| {
            level_by_name(&option.name).unwrap_or_else(|| level_by_order(index, options.len()))
        })
        .collect()
}

/// What a status option's name means; an unknown name is to do.
pub(crate) fn status_meaning(name: &str) -> StatusMeaning {
    let name = normalize(name);
    STATUS_PHRASES
        .iter()
        .find(|(_, phrases)| phrases.iter().any(|p| has_phrase(&name, p)))
        .map_or(StatusMeaning::Todo, |(meaning, _)| *meaning)
}

/// True when most of a field's options (at least two) name a priority.
fn options_look_like_priority(field: &ProjectField) -> bool {
    let named = field
        .options
        .iter()
        .filter(|o| level_by_name(&o.name).is_some())
        .count();
    named >= 2 && named * 2 >= field.options.len()
}

/// Finds the status, priority, cycle and estimate fields among a Project's fields.
///
/// Status is the single-select field named `Status`; the cycle is the first iteration field.
/// Priority is a single-select field (not the status) named priority in some language, else
/// the first whose options name priorities (`P0`..`P4`, `Urgent`..`Low`). The estimate is the
/// first number field named estimate, points or size.
pub(crate) fn detect(fields: &[ProjectField]) -> ProjectMapping {
    let status = fields.iter().find(|f| is_status_field(f));
    let candidates = || {
        fields
            .iter()
            .filter(|f| f.data_type == ProjectFieldType::SingleSelect && !is_status_field(f))
    };
    let by_name = candidates().find(|f| {
        let name = normalize(&f.name);
        name.split(' ').any(|w| PRIORITY_FIELD_NAMES.contains(&w))
    });
    let priority = by_name.or_else(|| candidates().find(|f| options_look_like_priority(f)));
    let cycle = fields
        .iter()
        .find(|f| f.data_type == ProjectFieldType::Iteration);
    let estimate = fields.iter().find(|f| {
        f.data_type == ProjectFieldType::Number
            && normalize(&f.name)
                .split(' ')
                .any(|w| ESTIMATE_FIELD_NAMES.contains(&w))
    });
    ProjectMapping {
        status_field_id: status.map(|f| f.id.clone()),
        priority_field_id: priority.map(|f| f.id.clone()),
        cycle_field_id: cycle.map(|f| f.id.clone()),
        estimate_field_id: estimate.map(|f| f.id.clone()),
    }
}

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
    use crate::github::fake::scenario::{iteration, plain, project, single_select};
    use PriorityLevel::{High, Low, Medium, Urgent};

    fn options(names: &[&str]) -> Vec<FieldOption> {
        single_select("x", names).options
    }

    #[test]
    fn names_are_compared_without_case_diacritics_or_punctuation() {
        assert_eq!(normalize("  Média  "), "media");
        assert_eq!(normalize("Won't do"), "won t do");
        assert_eq!(normalize("🔥 URGENTE!"), "urgente");
        assert_eq!(normalize("Em revisão"), "em revisao");
        assert_eq!(normalize("Priorität"), "prioritat");
    }

    /// The owner's test Project "teste marco 0": Status, a priority called `Prioridade` and a
    /// cycle called `Ciclo`, among the issue's own fields.
    #[test]
    fn the_test_project_is_detected() {
        let fields = vec![
            plain("Notes", ProjectFieldType::Text),
            single_select("Status", &["Todo", "In Progress", "Done"]),
            single_select("Prioridade", &["Urgente", "Alta", "Média", "Baixa"]),
            iteration("Ciclo", 2),
            plain("Estimate", ProjectFieldType::Number),
        ];
        assert_eq!(
            detect(&fields),
            ProjectMapping {
                status_field_id: Some("F_Status".into()),
                priority_field_id: Some("F_Prioridade".into()),
                cycle_field_id: Some("F_Ciclo".into()),
                estimate_field_id: Some("F_Estimate".into()),
            }
        );
    }

    /// The estimate is a number field named estimate, points or size, in a few languages; a
    /// text field of that name, or a number named otherwise, is not.
    #[test]
    fn the_estimate_is_a_number_field_named_so() {
        for name in ["Estimate", "Story points", "Size", "Estimativa", "Pontos"] {
            let fields = vec![plain(name, ProjectFieldType::Number)];
            assert_eq!(
                detect(&fields).estimate_field_id,
                Some(format!("F_{name}")),
                "{name}"
            );
        }
        let fields = vec![
            plain("Estimate", ProjectFieldType::Text),
            plain("Cost", ProjectFieldType::Number),
        ];
        assert_eq!(detect(&fields).estimate_field_id, None);
    }

    #[test]
    fn priority_is_found_by_its_name_in_several_languages() {
        for name in [
            "Priority",
            "PRIORIDADE",
            "Prioridad",
            "Priorité",
            "Priorität",
            "Prio",
            "Urgency",
            "Urgência",
            "Importance",
            "Importancia",
            "Severity",
            "Severidade",
            "Issue priority",
        ] {
            let fields = vec![
                single_select("Status", &["Todo"]),
                single_select("Size", &["S", "M"]),
                single_select(name, &["Tier 1", "Tier 2"]),
            ];
            assert_eq!(
                detect(&fields).priority_field_id,
                Some(format!("F_{name}")),
                "{name}"
            );
        }
    }

    #[test]
    fn without_a_priority_name_the_options_decide() {
        let fields = vec![
            single_select("Status", &["Todo", "Done"]),
            single_select("Size", &["S", "M", "L"]),
            single_select("Importância relativa", &["x"]),
            single_select("Nível", &["P0", "P1", "P2", "P3"]),
        ];
        assert_eq!(
            detect(&fields).priority_field_id.as_deref(),
            Some("F_Importância relativa"),
            "a name wins over options"
        );
        let fields = vec![
            single_select("Status", &["Urgent", "High"]),
            single_select("Size", &["S", "M", "L"]),
            single_select("Nível", &["P0", "P1", "P2", "P3"]),
        ];
        assert_eq!(
            detect(&fields).priority_field_id.as_deref(),
            Some("F_Nível"),
            "the status field is never the priority"
        );
        let fields = vec![
            single_select("Status", &["Todo"]),
            single_select("Size", &["S", "Low"]),
        ];
        assert_eq!(
            detect(&fields).priority_field_id,
            None,
            "one priority-like option is not enough"
        );
    }

    #[test]
    fn status_is_the_single_select_named_status_and_the_cycle_the_first_iteration() {
        let fields = vec![
            plain("status", ProjectFieldType::Text),
            iteration("Sprint", 1),
            single_select("STATUS", &["Todo"]),
            iteration("Ciclo", 1),
        ];
        let mapping = detect(&fields);
        assert_eq!(mapping.status_field_id.as_deref(), Some("F_STATUS"));
        assert_eq!(mapping.cycle_field_id.as_deref(), Some("F_Sprint"));
        assert_eq!(detect(&[]), ProjectMapping::default());
    }

    #[test]
    fn priority_levels_come_from_option_names_in_several_languages() {
        assert_eq!(
            priority_levels(&options(&["P0", "P1", "P2", "P3", "P4"])),
            [Urgent, High, Medium, Low, Low]
        );
        assert_eq!(
            priority_levels(&options(&["Urgent", "High", "Medium", "Low"])),
            [Urgent, High, Medium, Low]
        );
        assert_eq!(
            priority_levels(&options(&["Urgente", "Alta", "Média", "Baixa"])),
            [Urgent, High, Medium, Low]
        );
        assert_eq!(
            priority_levels(&options(&["Crítica", "Normal", "Baja"])),
            [Urgent, Medium, Low]
        );
        assert_eq!(
            priority_levels(&options(&["Low", "Critical"])),
            [Low, Urgent],
            "names win over order"
        );
        assert_eq!(
            priority_levels(&options(&["🔴 P0 - Crítico", "P1 · high"])),
            [Urgent, High]
        );
    }

    #[test]
    fn priority_levels_without_known_names_come_from_the_order() {
        assert_eq!(priority_levels(&options(&["Tier 1"])), [Urgent]);
        assert_eq!(priority_levels(&options(&["A", "B"])), [Urgent, Low]);
        assert_eq!(
            priority_levels(&options(&["A", "B", "C"])),
            [Urgent, High, Low]
        );
        assert_eq!(
            priority_levels(&options(&[
                "Tier 1", "Tier 2", "Tier 3", "Tier 4", "Tier 5"
            ])),
            [Urgent, High, Medium, Low, Low]
        );
        assert_eq!(priority_levels(&[]), []);
    }

    #[test]
    fn status_meaning_comes_from_the_option_name() {
        use StatusMeaning::{Backlog, Canceled, Done, InProgress, Todo};
        let cases = [
            ("Backlog", Backlog),
            ("Icebox", Backlog),
            ("Triagem", Backlog),
            ("Todo", Todo),
            ("To do", Todo),
            ("Ready", Todo),
            ("A fazer", Todo),
            ("Pendente", Todo),
            ("In Progress", InProgress),
            ("Doing", InProgress),
            ("WIP", InProgress),
            ("In review", InProgress),
            ("Ready for review", InProgress),
            ("Blocked", InProgress),
            ("Em andamento", InProgress),
            ("Em revisão", InProgress),
            ("Bloqueado", InProgress),
            ("Done", Done),
            ("✅ Completed", Done),
            ("Shipped", Done),
            ("Concluído", Done),
            ("Finalizado", Done),
            ("Hecho", Done),
            ("Canceled", Canceled),
            ("Cancelled", Canceled),
            ("Won't do", Canceled),
            ("Duplicate", Canceled),
            ("Cancelada", Canceled),
            ("Duplicado", Canceled),
            ("Something else", Todo),
        ];
        for (name, meaning) in cases {
            assert_eq!(status_meaning(name), meaning, "{name}");
        }
    }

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
