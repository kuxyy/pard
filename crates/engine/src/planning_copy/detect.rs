//! Which of a Project's fields play status, priority, cycle and estimate, and what their
//! options mean. Pure: names are compared ignoring case, diacritics and punctuation, in several
//! languages. `mapping` and the planning copy both read a Project through it.

use crate::model::{
    FieldOption, PriorityLevel, ProjectField, ProjectFieldType, ProjectMapping, StatusMeaning,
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

/// What a status option's name means, when the table knows it.
pub(crate) fn status_meaning_known(name: &str) -> Option<StatusMeaning> {
    let name = normalize(name);
    STATUS_PHRASES
        .iter()
        .find(|(_, phrases)| phrases.iter().any(|p| has_phrase(&name, p)))
        .map(|(meaning, _)| *meaning)
}

/// What a status option's name means; an unknown name is to do.
pub(crate) fn status_meaning(name: &str) -> StatusMeaning {
    status_meaning_known(name).unwrap_or(StatusMeaning::Todo)
}

/// Single-select field names that mean a milestone or a cycle, normalized.
const MILESTONE_FIELD_NAMES: &[&str] = &[
    "milestone",
    "milestones",
    "marco",
    "marcos",
    "cycle",
    "ciclo",
    "sprint",
    "iteration",
    "iteracao",
];

/// The field that plays the milestone: the first iteration field, else the first single-select
/// one named like a milestone or a cycle.
pub(crate) fn detect_milestone_field(fields: &[ProjectField]) -> Option<&ProjectField> {
    fields
        .iter()
        .find(|f| f.data_type == ProjectFieldType::Iteration)
        .or_else(|| {
            fields.iter().find(|f| {
                f.data_type == ProjectFieldType::SingleSelect
                    && normalize(&f.name)
                        .split(' ')
                        .any(|w| MILESTONE_FIELD_NAMES.contains(&w))
            })
        })
}

/// A single-select estimate (`Size: S, M, L`): the first single-select field, other than the
/// ones in `taken`, named estimate, points or size. A number estimate is [`detect`]'s.
pub(crate) fn detect_estimate_choice<'a>(
    fields: &'a [ProjectField],
    taken: &[&str],
) -> Option<&'a ProjectField> {
    fields.iter().find(|f| {
        f.data_type == ProjectFieldType::SingleSelect
            && !taken.contains(&f.id.as_str())
            && normalize(&f.name)
                .split(' ')
                .any(|w| ESTIMATE_FIELD_NAMES.contains(&w))
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::fake::scenario::{iteration, plain, single_select};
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
    fn a_status_name_the_table_does_not_know_has_no_meaning() {
        assert_eq!(status_meaning_known("Waiting on legal"), None);
        assert_eq!(
            status_meaning_known("In review"),
            Some(StatusMeaning::InProgress)
        );
        assert_eq!(status_meaning("Waiting on legal"), StatusMeaning::Todo);
    }

    #[test]
    fn the_milestone_is_the_first_iteration_else_a_select_named_like_one() {
        let fields = vec![
            single_select("Marco", &["v1", "v2"]),
            iteration("Sprint", 2),
        ];
        assert_eq!(
            detect_milestone_field(&fields).map(|f| &*f.id),
            Some("F_Sprint")
        );
        assert_eq!(
            detect_milestone_field(&fields[..1]).map(|f| &*f.id),
            Some("F_Marco")
        );
        let none = vec![
            single_select("Team", &["a"]),
            plain("Marco", ProjectFieldType::Text),
        ];
        assert!(detect_milestone_field(&none).is_none());
    }

    #[test]
    fn a_select_estimate_is_named_so_and_is_not_one_already_taken() {
        let fields = vec![
            single_select("Priority", &["High"]),
            single_select("Size", &["S", "M"]),
            plain("Points", ProjectFieldType::Number),
        ];
        assert_eq!(
            detect_estimate_choice(&fields, &[]).map(|f| &*f.id),
            Some("F_Size")
        );
        assert!(detect_estimate_choice(&fields, &["F_Size"]).is_none());
    }
}
