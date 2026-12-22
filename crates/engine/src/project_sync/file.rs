//! The file (ADR-0013 decision 7): `projects.json` at the root of the private repository.
//!
//! ```json
//! {"version":1,"order":{"updated_at":0,"ids":["pp_1"]},"projects":[{"id":"pp_1","name":"Backend",
//!  "icon":"Cube","color":"blue","sources":[{"repo":"acme/api","label":null}],"updated_at":0}]}
//! ```
//!
//! `color` is left out for a project that has none.
//!
//! Pretty-printed, projects sorted by id, so a change makes a small diff. Nothing else goes in
//! it: no issue, no token, no login, no path.
//!
//! What this build cannot read is left alone. A file with a higher `version`, or one that is not
//! valid, is a [`FileProblem`]: it is never overwritten. A project whose text breaks a local
//! rule (a blank name, no source, over 80 characters) is skipped and kept as it is
//! ([`Parsed::skipped`]), so the file still holds it for whoever can read it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::merge::{Doc, Order, SyncedProject};
use crate::model::RepoRef;
use crate::pard_projects::{NAME_MAX_CHARS, ProjectSource};

/// Where the file lives, at the root of the repository's default branch.
pub(crate) const FILE_PATH: &str = "projects.json";

/// The format this build reads and writes.
pub(crate) const FILE_VERSION: u64 = 1;

/// The commit message of every write.
pub(crate) const COMMIT_MESSAGE: &str = "Update pard projects";

/// What a readable file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Parsed {
    pub(crate) doc: Doc,
    /// The projects this build skipped, exactly as they were in the file.
    pub(crate) skipped: Vec<Value>,
}

impl Parsed {
    /// The ids of the skipped projects: they stay out of the merge, so they stay as they are.
    pub(crate) fn skipped_ids(&self) -> Vec<String> {
        self.skipped
            .iter()
            .filter_map(|v| v.get("id").and_then(Value::as_str).map(str::to_string))
            .collect()
    }
}

/// Why a file is left alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileProblem {
    /// Written by a newer pard.
    Newer(u64),
    Invalid(String),
}

impl FileProblem {
    /// For people, as the sync status shows it.
    pub(crate) fn reason(&self) -> String {
        match self {
            FileProblem::Newer(version) => format!(
                "{FILE_PATH} was written by a newer pard (format {version}). Update pard to sync again."
            ),
            FileProblem::Invalid(why) => {
                format!("{FILE_PATH} cannot be read: {why}. pard left it as it is.")
            }
        }
    }
}

#[derive(Deserialize)]
struct RawProject {
    id: String,
    name: String,
    icon: String,
    #[serde(default)]
    color: Option<String>,
    sources: Vec<RawSource>,
    updated_at: i64,
    #[serde(default)]
    deleted_at: Option<i64>,
}

#[derive(Deserialize)]
struct RawSource {
    repo: String,
    label: Option<String>,
}

/// The project a raw entry stands for, or `None` when its text breaks a local rule.
fn project_of(raw: RawProject) -> Option<SyncedProject> {
    if raw.id.is_empty()
        || raw.name.trim().is_empty()
        || raw.name.chars().count() > NAME_MAX_CHARS
        || raw.sources.is_empty()
    {
        return None;
    }
    let sources = raw
        .sources
        .into_iter()
        .map(|source| {
            let (owner, name) = source.repo.split_once('/')?;
            if owner.is_empty() || name.is_empty() || name.contains('/') {
                return None;
            }
            Some(ProjectSource {
                repo: RepoRef::new(owner, name),
                label: source.label.filter(|label| !label.trim().is_empty()),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(SyncedProject {
        id: raw.id,
        name: raw.name,
        icon: raw.icon,
        color: raw.color,
        sources,
        updated_at: raw.updated_at,
        deleted_at: raw.deleted_at,
    })
}

/// Reads the file's text.
pub(crate) fn parse(text: &str) -> Result<Parsed, FileProblem> {
    let invalid = |why: &str| FileProblem::Invalid(why.to_string());
    let value: Value = serde_json::from_str(text)
        .map_err(|error| FileProblem::Invalid(format!("it is not JSON ({error})")))?;
    let object = value
        .as_object()
        .ok_or_else(|| invalid("it is not a JSON object"))?;
    let version = object
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid("it has no version"))?;
    if version > FILE_VERSION {
        return Err(FileProblem::Newer(version));
    }
    if version < FILE_VERSION {
        return Err(invalid("its version is not one pard knows"));
    }
    let order = object
        .get("order")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("it has no order"))?;
    let order = Order {
        updated_at: order
            .get("updated_at")
            .and_then(Value::as_i64)
            .ok_or_else(|| invalid("its order has no date"))?,
        ids: order
            .get("ids")
            .and_then(Value::as_array)
            .and_then(|ids| {
                ids.iter()
                    .map(|id| id.as_str().map(str::to_string))
                    .collect::<Option<Vec<_>>>()
            })
            .ok_or_else(|| invalid("its order is not a list of ids"))?,
    };
    let entries = object
        .get("projects")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("it has no list of projects"))?;
    let mut projects = BTreeMap::new();
    let mut skipped = Vec::new();
    for entry in entries {
        let project = serde_json::from_value::<RawProject>(entry.clone())
            .ok()
            .and_then(project_of)
            .filter(|project| !projects.contains_key(&project.id));
        match project {
            Some(project) => {
                projects.insert(project.id.clone(), project);
            }
            None => skipped.push(entry.clone()),
        }
    }
    Ok(Parsed {
        doc: Doc { order, projects },
        skipped,
    })
}

#[derive(Serialize)]
struct OutFile<'a> {
    version: u64,
    order: OutOrder<'a>,
    projects: Vec<OutEntry<'a>>,
}

#[derive(Serialize)]
struct OutOrder<'a> {
    updated_at: i64,
    ids: &'a [String],
}

#[derive(Serialize)]
#[serde(untagged)]
enum OutEntry<'a> {
    Project(OutProject<'a>),
    Skipped(&'a Value),
}

#[derive(Serialize)]
struct OutProject<'a> {
    id: &'a str,
    name: &'a str,
    icon: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<&'a str>,
    sources: Vec<OutSource<'a>>,
    updated_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    deleted_at: Option<i64>,
}

#[derive(Serialize)]
struct OutSource<'a> {
    repo: String,
    label: Option<&'a str>,
}

/// The file's text for `doc`, with the projects this build skipped kept as they were.
pub(crate) fn render(doc: &Doc, skipped: &[Value]) -> String {
    let mut entries: Vec<(&str, OutEntry<'_>)> = doc
        .projects
        .values()
        .map(|p| {
            (
                p.id.as_str(),
                OutEntry::Project(OutProject {
                    id: &p.id,
                    name: &p.name,
                    icon: &p.icon,
                    color: p.color.as_deref(),
                    sources: p
                        .sources
                        .iter()
                        .map(|s| OutSource {
                            repo: s.repo.full_name(),
                            label: s.label.as_deref(),
                        })
                        .collect(),
                    updated_at: p.updated_at,
                    deleted_at: p.deleted_at,
                }),
            )
        })
        .chain(skipped.iter().map(|v| {
            (
                v.get("id").and_then(Value::as_str).unwrap_or(""),
                OutEntry::Skipped(v),
            )
        }))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let file = OutFile {
        version: FILE_VERSION,
        order: OutOrder {
            updated_at: doc.order.updated_at,
            ids: &doc.order.ids,
        },
        projects: entries.into_iter().map(|(_, entry)| entry).collect(),
    };
    // Plain data with string keys: it always serializes.
    let mut text = serde_json::to_string_pretty(&file).unwrap_or_default();
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_sync::merge::canonical;

    fn project(id: &str, name: &str) -> SyncedProject {
        SyncedProject {
            id: id.to_string(),
            name: name.to_string(),
            icon: "Rocket".to_string(),
            color: None,
            sources: vec![
                ProjectSource {
                    repo: RepoRef::new("acme", "api"),
                    label: None,
                },
                ProjectSource {
                    repo: RepoRef::new("acme", "web"),
                    label: Some("ui".to_string()),
                },
            ],
            updated_at: 1_796_774_400_000,
            deleted_at: None,
        }
    }

    fn doc() -> Doc {
        let mut doc = Doc {
            order: Order {
                updated_at: 5,
                ids: vec!["pp_b".to_string(), "pp_a".to_string()],
            },
            ..Doc::default()
        };
        for p in [project("pp_b", "Second"), project("pp_a", "First")] {
            doc.projects.insert(p.id.clone(), p);
        }
        doc
    }

    #[test]
    fn a_file_is_pretty_printed_with_the_projects_sorted_by_id() {
        let text = render(&doc(), &[]);
        assert!(text.ends_with("}\n"));
        assert!(text.contains("\n  \"projects\": [\n"), "{text}");
        assert!(text.find("pp_a").unwrap() < text.rfind("pp_b").unwrap());
        // The fields come in the documented order.
        let first = text.find("\"id\": \"pp_a\"").unwrap();
        let name = text.find("\"name\": \"First\"").unwrap();
        let icon = text.find("\"icon\": \"Rocket\"").unwrap();
        let sources = text.find("\"sources\"").unwrap();
        assert!(first < name && name < icon && icon < sources);
        assert!(text.contains("\"label\": null"));
    }

    #[test]
    fn a_file_reads_back_the_same_and_a_delete_mark_shows_only_when_deleted() {
        let mut doc = doc();
        doc.projects.get_mut("pp_a").unwrap().deleted_at = Some(9);
        let text = render(&doc, &[]);
        assert_eq!(text.matches("deleted_at").count(), 1);
        let parsed = parse(&text).unwrap();
        assert_eq!(parsed.doc, doc);
        assert!(parsed.skipped.is_empty());
    }

    #[test]
    fn an_icon_this_build_does_not_know_keeps_its_name() {
        let mut doc = doc();
        doc.projects.get_mut("pp_a").unwrap().icon = "Sparkle".to_string();
        let back = parse(&render(&doc, &[])).unwrap().doc;
        assert_eq!(back.projects["pp_a"].icon, "Sparkle");
    }

    #[test]
    fn nothing_but_projects_goes_in_the_file() {
        let text = render(&doc(), &[]);
        for word in ["token", "login", "path", "issue"] {
            assert!(!text.contains(word), "{word} in {text}");
        }
    }

    fn file_with(project: &str) -> String {
        format!(r#"{{"version":1,"order":{{"updated_at":1,"ids":[]}},"projects":[{project}]}}"#)
    }

    #[test]
    fn a_project_that_breaks_a_local_rule_is_skipped_and_kept_as_it_is() {
        let long = "x".repeat(81);
        let broken = [
            r#"{"id":"pp_1","name":"  ","icon":"Cube","sources":[{"repo":"a/b","label":null}],"updated_at":1}"#.to_string(),
            r#"{"id":"pp_2","name":"Fine","icon":"Cube","sources":[],"updated_at":1}"#.to_string(),
            format!(
                r#"{{"id":"pp_3","name":"{long}","icon":"Cube","sources":[{{"repo":"a/b","label":null}}],"updated_at":1}}"#
            ),
            r#"{"id":"pp_4","name":"Fine","icon":"Cube","sources":[{"repo":"nobody","label":null}],"updated_at":1}"#.to_string(),
            r#"{"id":"pp_6","name":"Fine","icon":"Cube","sources":[{"repo":"/api","label":null}],"updated_at":1}"#.to_string(),
            r#"{"id":"pp_7","name":"Fine","icon":"Cube","sources":[{"repo":"a/b/c","label":null}],"updated_at":1}"#.to_string(),
            r#"{"id":"pp_5","name":"Fine","icon":"Cube","updated_at":1}"#.to_string(),
        ];
        for entry in &broken {
            let parsed = parse(&file_with(entry)).unwrap();
            assert!(parsed.doc.projects.is_empty(), "{entry}");
            assert_eq!(parsed.skipped.len(), 1, "{entry}");
            assert_eq!(
                parsed.skipped[0],
                serde_json::from_str::<Value>(entry).unwrap()
            );
            // It goes back out as it was.
            let again = parse(&render(&parsed.doc, &parsed.skipped)).unwrap();
            assert_eq!(again.skipped, parsed.skipped, "{entry}");
        }
    }

    #[test]
    fn a_good_project_beside_a_skipped_one_is_read_and_a_repeated_id_is_skipped() {
        let good = r#"{"id":"pp_1","name":"Fine","icon":"Cube","sources":[{"repo":"a/b","label":" "}],"updated_at":1}"#;
        let bad = r#"{"id":"pp_2","name":"","icon":"Cube","sources":[],"updated_at":1}"#;
        let again = r#"{"id":"pp_1","name":"Twin","icon":"Cube","sources":[{"repo":"a/b","label":null}],"updated_at":9}"#;
        let parsed = parse(&file_with(&format!("{good},{bad},{again}"))).unwrap();
        assert_eq!(parsed.doc.projects.len(), 1);
        assert_eq!(parsed.doc.projects["pp_1"].name, "Fine");
        // A blank label is the whole repository.
        assert_eq!(parsed.doc.projects["pp_1"].sources[0].label, None);
        assert_eq!(parsed.skipped.len(), 2);
        assert_eq!(parsed.skipped_ids(), ["pp_2", "pp_1"]);
        // Skipped ones sit among the others, by id.
        let text = render(&parsed.doc, &parsed.skipped);
        assert!(text.contains("Twin") && text.contains("\"pp_2\""));
    }

    #[test]
    fn a_higher_version_or_a_file_that_is_not_valid_is_a_problem() {
        assert_eq!(
            parse(r#"{"version":2,"order":{},"projects":[]}"#),
            Err(FileProblem::Newer(2))
        );
        for text in [
            "not json",
            "[]",
            r#"{"order":{"updated_at":1,"ids":[]},"projects":[]}"#,
            r#"{"version":0,"order":{"updated_at":1,"ids":[]},"projects":[]}"#,
            r#"{"version":1,"projects":[]}"#,
            r#"{"version":1,"order":{"ids":[]},"projects":[]}"#,
            r#"{"version":1,"order":{"updated_at":1,"ids":[1]},"projects":[]}"#,
            r#"{"version":1,"order":{"updated_at":1,"ids":[]}}"#,
        ] {
            assert!(
                matches!(parse(text), Err(FileProblem::Invalid(_))),
                "{text}"
            );
        }
    }

    #[test]
    fn a_problem_says_what_is_wrong_in_words() {
        assert!(FileProblem::Newer(3).reason().contains("newer pard"));
        assert!(
            FileProblem::Invalid("it is not JSON".into())
                .reason()
                .contains("left it as it is")
        );
    }

    #[test]
    fn an_empty_document_is_a_valid_file() {
        let text = render(&Doc::default(), &[]);
        assert_eq!(parse(&text).unwrap().doc, canonical(&Doc::default()));
    }
}
