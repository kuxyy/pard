//! Aliased GraphQL batches of Project item mutations (`addProjectV2ItemById`,
//! `updateProjectV2ItemFieldValue`, `clearProjectV2ItemFieldValue`).
//!
//! Proven on 2026-12-11 (`docs/api-proof.md` › Aliased mutations):
//! - One HTTP request with N aliases costs 1 primary GraphQL point and 1 content-generating
//!   request (5 secondary points), not N.
//! - Partial failures return HTTP 200 with `data.<alias>: null` and `errors[].path[0]` naming
//!   the failed alias; valid aliases in the same batch still apply.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{AddItemAnswer, ITEM_FRAGMENTS, ItemMutationAnswer, item_from_gql};
use crate::github::{BatchItemMutation, GithubError, MUTATION_POINTS, Metered, Usage};
use crate::model::RemoteProjectItem;

/// Builds a single GraphQL mutation document and its variables map for `mutations`, aliasing
/// entry `i` as `m{i}`.
pub(crate) fn build_request(mutations: &[BatchItemMutation]) -> (String, serde_json::Value) {
    let mut decls = Vec::new();
    let mut fields = Vec::with_capacity(mutations.len());
    let mut vars = serde_json::Map::new();

    for (i, mutation) in mutations.iter().enumerate() {
        match mutation {
            BatchItemMutation::Add(add) => {
                decls.push(format!("$p{i}: ID!"));
                decls.push(format!("$c{i}: ID!"));
                vars.insert(
                    format!("p{i}"),
                    serde_json::Value::String(add.project_id.clone()),
                );
                vars.insert(
                    format!("c{i}"),
                    serde_json::Value::String(add.content_id.clone()),
                );
                fields.push(format!(
                    "  m{i}: addProjectV2ItemById(input: {{ projectId: $p{i}, contentId: $c{i} }}) {{ item {{ ...item }} }}"
                ));
            }
            BatchItemMutation::SetField(change) => {
                decls.push(format!("$p{i}: ID!"));
                decls.push(format!("$t{i}: ID!"));
                decls.push(format!("$f{i}: ID!"));
                vars.insert(
                    format!("p{i}"),
                    serde_json::Value::String(change.project_id.clone()),
                );
                vars.insert(
                    format!("t{i}"),
                    serde_json::Value::String(change.item_id.clone()),
                );
                vars.insert(
                    format!("f{i}"),
                    serde_json::Value::String(change.field_id.clone()),
                );
                match &change.option_id {
                    Some(option) => {
                        decls.push(format!("$o{i}: String!"));
                        vars.insert(format!("o{i}"), serde_json::Value::String(option.clone()));
                        fields.push(format!(
                            "  m{i}: updateProjectV2ItemFieldValue(input: {{ projectId: $p{i}, itemId: $t{i}, fieldId: $f{i}, value: {{ singleSelectOptionId: $o{i} }} }}) {{ projectV2Item {{ ...item }} }}"
                        ));
                    }
                    None => {
                        fields.push(format!(
                            "  m{i}: clearProjectV2ItemFieldValue(input: {{ projectId: $p{i}, itemId: $t{i}, fieldId: $f{i} }}) {{ projectV2Item {{ ...item }} }}"
                        ));
                    }
                }
            }
        }
    }

    let query = format!(
        "mutation({}) {{\n{}\n}}\n{ITEM_FRAGMENTS}",
        decls.join(", "),
        fields.join("\n")
    );
    (query, serde_json::Value::Object(vars))
}

#[derive(Deserialize)]
struct BatchAnswer {
    data: Option<BTreeMap<String, serde_json::Value>>,
    errors: Option<Vec<BatchError>>,
}

#[derive(Deserialize)]
struct BatchError {
    message: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    path: Option<Vec<serde_json::Value>>,
}

/// Parses an aliased batch response into one `Result<RemoteProjectItem, GithubError>` per input
/// mutation, in order. Request-level failures (`RATE_LIMITED`, missing `data`, invalid JSON)
/// return `Err`.
pub(crate) fn parse_response(
    body: &str,
    mutations: &[BatchItemMutation],
) -> Result<Metered<Vec<Result<RemoteProjectItem, GithubError>>>, GithubError> {
    let answer: BatchAnswer = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("GraphQL batch answer: {e}")))?;
    let errors = answer.errors.unwrap_or_default();

    // A request-level rate limit applies to the whole batch; `read_write` attaches the headers.
    if errors
        .iter()
        .any(|e| e.kind.as_deref() == Some("RATE_LIMITED") && alias_of(e).is_none())
    {
        return Err(GithubError::RateLimited {
            retry_after_secs: None,
            reset_at: None,
        });
    }

    let Some(data) = answer.data else {
        if !errors.is_empty() {
            return Err(GithubError::Unexpected(
                errors
                    .into_iter()
                    .map(|e| e.message)
                    .collect::<Vec<_>>()
                    .join("; "),
            ));
        }
        return Err(GithubError::Unexpected(
            "GraphQL batch answer without data".into(),
        ));
    };

    let mut by_alias: BTreeMap<String, Vec<&BatchError>> = BTreeMap::new();
    let mut unpathed: Vec<&BatchError> = Vec::new();
    for error in &errors {
        match alias_of(error) {
            Some(alias) => by_alias.entry(alias.to_string()).or_default().push(error),
            None => unpathed.push(error),
        }
    }

    let mut results = Vec::with_capacity(mutations.len());
    for (i, mutation) in mutations.iter().enumerate() {
        let alias = format!("m{i}");
        let what = target_label(mutation);
        if let Some(alias_errors) = by_alias.get(&alias) {
            results.push(Err(classify_alias_errors(alias_errors, what)));
            continue;
        }
        let Some(value) = data.get(&alias).filter(|v| !v.is_null()) else {
            let err = if !unpathed.is_empty() {
                classify_alias_errors(&unpathed, what)
            } else {
                GithubError::Unexpected(format!("{what} came back empty"))
            };
            results.push(Err(err));
            continue;
        };
        results.push(parse_alias_item(value, mutation, what));
    }

    Ok(Metered {
        value: results,
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

fn alias_of(error: &BatchError) -> Option<&str> {
    error.path.as_ref()?.first()?.as_str()
}

fn target_label(mutation: &BatchItemMutation) -> &str {
    match mutation {
        BatchItemMutation::Add(add) => &add.content_id,
        BatchItemMutation::SetField(change) => &change.item_id,
    }
}

fn classify_alias_errors(errors: &[&BatchError], what: &str) -> GithubError {
    if errors
        .iter()
        .any(|e| e.kind.as_deref() == Some("RATE_LIMITED"))
    {
        return GithubError::RateLimited {
            retry_after_secs: None,
            reset_at: None,
        };
    }
    if errors
        .iter()
        .any(|e| e.kind.as_deref() == Some("RESOURCE_LIMITS_EXCEEDED"))
    {
        return GithubError::Network(
            errors
                .iter()
                .map(|e| e.message.as_str())
                .collect::<Vec<_>>()
                .join("; "),
        );
    }
    if errors
        .iter()
        .any(|e| e.kind.as_deref() == Some("NOT_FOUND"))
    {
        return GithubError::NotFound(what.to_string());
    }
    GithubError::Unexpected(
        errors
            .iter()
            .map(|e| e.message.as_str())
            .collect::<Vec<_>>()
            .join("; "),
    )
}

fn parse_alias_item(
    value: &serde_json::Value,
    mutation: &BatchItemMutation,
    what: &str,
) -> Result<RemoteProjectItem, GithubError> {
    match mutation {
        BatchItemMutation::Add(add) => {
            let answer: AddItemAnswer = serde_json::from_value(value.clone())
                .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
            let item = answer
                .item
                .ok_or_else(|| GithubError::Unexpected(format!("{what} came back empty")))?;
            Ok(item_from_gql(item, &add.project_id))
        }
        BatchItemMutation::SetField(change) => {
            let answer: ItemMutationAnswer = serde_json::from_value(value.clone())
                .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
            let item = answer
                .project_v2_item
                .ok_or_else(|| GithubError::Unexpected(format!("{what} came back empty")))?;
            Ok(item_from_gql(item, &change.project_id))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::{ItemFieldChange, ProjectAdd};

    fn sample_mutations() -> Vec<BatchItemMutation> {
        vec![
            BatchItemMutation::Add(ProjectAdd {
                project_id: "P1".into(),
                content_id: "I_1".into(),
            }),
            BatchItemMutation::SetField(ItemFieldChange {
                project_id: "P1".into(),
                item_id: "PVTI_2".into(),
                field_id: "F_status".into(),
                option_id: Some("O_todo".into()),
            }),
            BatchItemMutation::SetField(ItemFieldChange {
                project_id: "P1".into(),
                item_id: "PVTI_3".into(),
                field_id: "F_prio".into(),
                option_id: None,
            }),
        ]
    }

    #[test]
    fn builds_aliased_document_with_variables_for_add_set_and_clear() {
        let (query, vars) = build_request(&sample_mutations());
        assert!(query.contains("m0: addProjectV2ItemById"));
        assert!(query.contains("m1: updateProjectV2ItemFieldValue"));
        assert!(query.contains("m2: clearProjectV2ItemFieldValue"));
        assert!(query.contains("fragment item on ProjectV2Item"));
        assert_eq!(vars["c0"], "I_1");
        assert_eq!(vars["o1"], "O_todo");
        assert_eq!(vars["t2"], "PVTI_3");
    }

    #[test]
    fn parses_partial_failure_per_alias_and_charges_one_point() {
        let mutations = sample_mutations();
        let body = r#"{
          "data": {
            "m0": {
              "item": {
                "id": "PVTI_1",
                "updatedAt": "2026-12-11T23:14:05Z",
                "content": { "__typename": "Issue", "id": "I_1" },
                "fieldValues": { "nodes": [] }
              }
            },
            "m1": null,
            "m2": {
              "projectV2Item": {
                "id": "PVTI_3",
                "updatedAt": "2026-12-11T23:14:06Z",
                "content": { "__typename": "Issue", "id": "I_3" },
                "fieldValues": {
                  "nodes": [
                    { "name": "Todo", "field": { "name": "Status", "dataType": "SINGLE_SELECT" } }
                  ]
                }
              }
            }
          },
          "errors": [
            {
              "type": "NOT_FOUND",
              "path": ["m1"],
              "message": "Could not resolve to a node with the global id of 'PVTI_2'"
            }
          ]
        }"#;

        let parsed = parse_response(body, &mutations).unwrap();
        assert_eq!(parsed.usage, Usage::graphql(MUTATION_POINTS));
        assert_eq!(parsed.value.len(), 3);
        assert_eq!(parsed.value[0].as_ref().unwrap().node_id, "PVTI_1");
        assert_eq!(parsed.value[1], Err(GithubError::NotFound("PVTI_2".into())));
        let item2 = parsed.value[2].as_ref().unwrap();
        assert_eq!(item2.node_id, "PVTI_3");
        assert_eq!(item2.fields.get("Status").map(String::as_str), Some("Todo"));
    }

    #[test]
    fn resource_limits_exceeded_at_deep_path_is_retryable_network_error() {
        let mutations = vec![
            BatchItemMutation::SetField(ItemFieldChange {
                project_id: "P1".into(),
                item_id: "PVTI_1".into(),
                field_id: "F_status".into(),
                option_id: Some("O_todo".into()),
            }),
            BatchItemMutation::SetField(ItemFieldChange {
                project_id: "P1".into(),
                item_id: "PVTI_2".into(),
                field_id: "F_status".into(),
                option_id: Some("O_todo".into()),
            }),
        ];
        let body = r#"{
          "data": {
            "m0": {
              "projectV2Item": {
                "id": "PVTI_1",
                "updatedAt": "2026-12-11T23:14:05Z",
                "content": { "__typename": "Issue", "id": "I_1" },
                "fieldValues": { "nodes": [] }
              }
            },
            "m1": null
          },
          "errors": [
            {
              "type": "RESOURCE_LIMITS_EXCEEDED",
              "path": ["m0", "projectV2Item", "fieldValues", "nodes", 2, "field", "name"],
              "message": "Resource limits for this query exceeded."
            },
            {
              "type": "RESOURCE_LIMITS_EXCEEDED",
              "path": ["m1"],
              "message": "Resource limits for this query exceeded."
            }
          ]
        }"#;

        let parsed = parse_response(body, &mutations).unwrap();
        assert!(matches!(parsed.value[0], Err(GithubError::Network(_))));
        assert!(matches!(parsed.value[1], Err(GithubError::Network(_))));
    }
}
