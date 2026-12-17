//! Native issue planning on the real adapter (ADR-0012, api-proof.md › Native issue planning):
//! what a REST or GraphQL issue carries, the definitions query, and the planning mutations.

use serde::Deserialize;

use super::ISSUE_FRAGMENT;
use crate::github::{GithubError, IssuePlanningChange, Metered, NewIssue, PlanningOp, Usage};
use crate::model::RepoRef;
use crate::planning::{
    EFFORT_FIELD, IssueMilestone, IssuePlanning, IssueStatus, PRIORITY_FIELD, PlanningField,
    PlanningOption, RepoPlanning, StatusCategory, StatusOption,
};

/// The planning selection of every GraphQL answer that carries an issue, inside
/// [`ISSUE_FRAGMENT`]: a write that answers an issue without it would erase the planning from
/// the cache.
macro_rules! planning_selection {
    () => {
        "status { id name category { key state } }
  milestone { id number title }
  issueFieldValues(first: 25) { nodes { ... on IssueFieldSingleSelectValue { optionId name field { ... on IssueFieldSingleSelect { id name } } } } }"
    };
}
pub(super) use planning_selection;

// ---- what an issue carries ----

/// A REST issue's `status`.
#[derive(Deserialize)]
pub(super) struct RestStatus {
    name: String,
    category: Option<String>,
}

/// A REST issue's `milestone`.
#[derive(Deserialize)]
pub(super) struct RestMilestone {
    number: u64,
    title: String,
}

/// One of a REST issue's `issue_field_values`. Only single selects carry an option.
#[derive(Deserialize)]
pub(super) struct RestIssueField {
    issue_field_name: Option<String>,
    single_select_option: Option<RestOption>,
}

#[derive(Deserialize)]
struct RestOption {
    name: String,
}

/// An issue's planning from the REST list.
pub(super) fn from_rest(
    status: Option<RestStatus>,
    milestone: Option<RestMilestone>,
    fields: Option<Vec<RestIssueField>>,
) -> IssuePlanning {
    from_parts(
        status.map(|s| (s.name, s.category.unwrap_or_default())),
        milestone.map(|m| (m.number, m.title)),
        fields
            .unwrap_or_default()
            .into_iter()
            .filter_map(|f| Some((f.issue_field_name?, f.single_select_option?.name))),
    )
}

#[derive(Deserialize)]
pub(super) struct GqlStatus {
    name: String,
    category: Option<GqlCategory>,
}

#[derive(Deserialize)]
struct GqlCategory {
    key: String,
}

#[derive(Deserialize)]
pub(super) struct GqlMilestone {
    number: u64,
    title: String,
}

/// A node of `issueFieldValues`: `{}` for a field that is not a single select.
#[derive(Deserialize)]
pub(super) struct GqlFieldValue {
    name: Option<String>,
    field: Option<GqlFieldName>,
}

#[derive(Deserialize)]
struct GqlFieldName {
    name: Option<String>,
}

/// An issue's planning from a GraphQL answer.
pub(super) fn from_gql(
    status: Option<GqlStatus>,
    milestone: Option<GqlMilestone>,
    fields: Vec<GqlFieldValue>,
) -> IssuePlanning {
    from_parts(
        status.map(|s| (s.name, s.category.map(|c| c.key).unwrap_or_default())),
        milestone.map(|m| (m.number, m.title)),
        fields
            .into_iter()
            .filter_map(|f| Some((f.field?.name?, f.name?))),
    )
}

/// The planning of an issue: `fields` are (field name, option name) of its single-select issue
/// field values, of which the ones named Priority and Effort, in any case, count.
fn from_parts(
    status: Option<(String, String)>,
    milestone: Option<(u64, String)>,
    fields: impl Iterator<Item = (String, String)>,
) -> IssuePlanning {
    let mut planning = IssuePlanning {
        status: status.map(|(name, key)| IssueStatus {
            name,
            category: StatusCategory::parse(&key),
        }),
        milestone: milestone.map(|(number, title)| IssueMilestone { number, title }),
        ..IssuePlanning::default()
    };
    for (field, option) in fields {
        if field.eq_ignore_ascii_case(PRIORITY_FIELD) {
            planning.priority = Some(option);
        } else if field.eq_ignore_ascii_case(EFFORT_FIELD) {
            planning.effort = Some(option);
        }
    }
    planning
}

// ---- definitions ----

/// The query for what `repos` offer, aliased `r0`, `r1`…: 1 point for all of them.
pub(crate) fn definitions_query(repos: &[RepoRef]) -> (String, serde_json::Value) {
    let mut decls = Vec::new();
    let mut fields = Vec::new();
    let mut vars = serde_json::Map::new();
    for (i, repo) in repos.iter().enumerate() {
        decls.push(format!("$o{i}: String!, $n{i}: String!"));
        vars.insert(format!("o{i}"), repo.owner.clone().into());
        vars.insert(format!("n{i}"), repo.name.clone().into());
        fields.push(format!(
            "  r{i}: repository(owner: $o{i}, name: $n{i}) {{
    isInOrganization
    planningStatuses(first: 20) {{ nodes {{ id name category {{ key }} }} }}
    issueFields(first: 25) {{ nodes {{ ... on IssueFieldSingleSelect {{ id name options {{ id name color }} }} }} }}
  }}"
        ));
    }
    (
        format!(
            "query({}) {{\n{}\n  rateLimit {{ cost }}\n}}",
            decls.join(", "),
            fields.join("\n")
        ),
        serde_json::Value::Object(vars),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoDefinition {
    #[serde(default)]
    is_in_organization: bool,
    planning_statuses: Option<Nodes<GqlStatusOption>>,
    issue_fields: Option<Nodes<GqlIssueField>>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<Option<T>>,
}

#[derive(Deserialize)]
struct GqlStatusOption {
    id: String,
    name: String,
    category: Option<GqlCategory>,
}

/// A node of `issueFields`: `{}` for a field that is not a single select.
#[derive(Deserialize)]
struct GqlIssueField {
    id: Option<String>,
    name: Option<String>,
    options: Option<Vec<GqlFieldOption>>,
}

#[derive(Deserialize)]
struct GqlFieldOption {
    id: String,
    name: String,
    color: Option<String>,
}

/// What each repository offers, from the answer to [`definitions_query`]. A repository GitHub
/// cannot show comes back as `rN: null` plus an error whose path starts with `rN` (`NOT_FOUND`,
/// `FORBIDDEN`, whatever its type or depth): it is left out and the others are read. A rate
/// limit, an error that names no alias, or an answer without data fails the whole read.
pub(crate) fn parse_definitions(
    body: &str,
    repos: &[RepoRef],
) -> Result<Metered<Vec<RepoPlanning>>, GithubError> {
    #[derive(Deserialize)]
    struct Cost {
        cost: u32,
    }
    let answer: super::LinksBatchAnswer = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("GraphQL answer: {e}")))?;
    let errors = answer.errors.unwrap_or_default();
    if errors
        .iter()
        .any(|e| e.kind.as_deref() == Some("RATE_LIMITED"))
    {
        return Err(GithubError::RateLimited {
            retry_after_secs: None,
            reset_at: None,
        });
    }
    let aliases: Vec<String> = (0..repos.len()).map(|i| format!("r{i}")).collect();
    let outside: Vec<&str> = errors
        .iter()
        .filter(|e| !e.alias().is_some_and(|a| aliases.iter().any(|x| x == a)))
        .map(|e| e.message.as_str())
        .collect();
    if !outside.is_empty() {
        return Err(GithubError::Unexpected(outside.join("; ")));
    }
    let Some(mut data) = answer.data else {
        return Err(GithubError::Unexpected(
            "GraphQL answer without data".into(),
        ));
    };
    let cost: Cost = data
        .remove("rateLimit")
        .ok_or_else(|| GithubError::Unexpected("planning definitions: no rateLimit".into()))
        .and_then(|v| {
            serde_json::from_value(v)
                .map_err(|e| GithubError::Unexpected(format!("planning definitions: {e}")))
        })?;
    let mut out = Vec::new();
    for (i, repo) in repos.iter().enumerate() {
        let alias = &aliases[i];
        if errors.iter().any(|e| e.alias() == Some(alias.as_str())) {
            continue;
        }
        let Some(value) = data.get(alias).filter(|v| !v.is_null()) else {
            continue;
        };
        let found: RepoDefinition = serde_json::from_value(value.clone()).map_err(|e| {
            GithubError::Unexpected(format!("planning of {}: {e}", repo.full_name()))
        })?;
        let statuses = found
            .planning_statuses
            .map(|n| n.nodes)
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .map(|s| StatusOption {
                id: s.id,
                name: s.name,
                category: StatusCategory::parse(&s.category.map(|c| c.key).unwrap_or_default()),
            })
            .collect();
        let fields: Vec<GqlIssueField> = found
            .issue_fields
            .map(|n| n.nodes)
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .collect();
        let field_named = |wanted: &str| {
            fields.iter().find_map(|f| {
                let (id, name, options) = (f.id.as_ref()?, f.name.as_ref()?, f.options.as_ref()?);
                name.eq_ignore_ascii_case(wanted).then(|| PlanningField {
                    id: id.clone(),
                    options: options
                        .iter()
                        .map(|o| PlanningOption {
                            id: o.id.clone(),
                            name: o.name.clone(),
                            color: o.color.clone().unwrap_or_default(),
                        })
                        .collect(),
                })
            })
        };
        out.push(RepoPlanning {
            repo: repo.clone(),
            in_organization: found.is_in_organization,
            statuses,
            priority: field_named(PRIORITY_FIELD),
            effort: field_named(EFFORT_FIELD),
        });
    }
    Ok(Metered {
        value: out,
        usage: Usage::graphql(cost.cost),
    })
}

// ---- writes ----

/// The mutation and variables of one planning change.
pub(crate) fn set_planning_mutation(change: &IssuePlanningChange) -> (String, serde_json::Value) {
    let (call, decls, vars) = planning_call("i", "answer", change);
    (
        format!("mutation({decls}) {{\n{call}\n}}\n{ISSUE_FRAGMENT}"),
        vars,
    )
}

/// One planning mutation as an aliased field named `alias`: its text, its variable
/// declarations and its variables, all named from `prefix`.
pub(crate) fn planning_call(
    prefix: &str,
    alias: &str,
    change: &IssuePlanningChange,
) -> (String, String, serde_json::Value) {
    let issue = format!("${prefix}i");
    let mut decls = vec![format!("{issue}: ID!")];
    let mut vars = serde_json::Map::new();
    vars.insert(format!("{prefix}i"), change.issue_id.clone().into());
    let call = match &change.op {
        PlanningOp::Status { status_id } => {
            decls.push(format!("${prefix}s: ID!"));
            vars.insert(format!("{prefix}s"), status_id.clone().into());
            format!(
                "  {alias}: setIssueStatus(input: {{ issueId: {issue}, statusId: ${prefix}s }}) {{ issue {{ ...issue }} }}"
            )
        }
        PlanningOp::Field {
            field_id,
            option_id,
        } => {
            decls.push(format!("${prefix}f: ID!"));
            vars.insert(format!("{prefix}f"), field_id.clone().into());
            let value = match option_id {
                Some(option) => {
                    decls.push(format!("${prefix}o: ID!"));
                    vars.insert(format!("{prefix}o"), option.clone().into());
                    format!("singleSelectOptionId: ${prefix}o")
                }
                None => "delete: true".to_string(),
            };
            format!(
                "  {alias}: setIssueFieldValue(input: {{ issueId: {issue}, issueFields: [{{ fieldId: ${prefix}f, {value} }}] }}) {{ issue {{ ...issue }} }}"
            )
        }
        PlanningOp::Milestone { milestone_id } => {
            decls.push(format!("${prefix}m: ID"));
            vars.insert(
                format!("{prefix}m"),
                milestone_id
                    .clone()
                    .map_or(serde_json::Value::Null, Into::into),
            );
            format!(
                "  {alias}: updateIssue(input: {{ id: {issue}, milestoneId: ${prefix}m }}) {{ issue {{ ...issue }} }}"
            )
        }
    };
    (call, decls.join(", "), serde_json::Value::Object(vars))
}

/// The `createIssue` input: the text, and what the form picked, in the same call.
pub(crate) fn create_input(
    repo_id: &str,
    new: &NewIssue,
    label_ids: &[String],
) -> serde_json::Value {
    let mut input = serde_json::json!({
        "repositoryId": repo_id,
        "title": new.title,
        "body": new.body,
    });
    if let Some(status) = &new.picks.status_id {
        input["statusId"] = status.clone().into();
    }
    if let Some(milestone) = &new.picks.milestone_id {
        input["milestoneId"] = milestone.clone().into();
    }
    if !label_ids.is_empty() {
        input["labelIds"] = serde_json::json!(label_ids);
    }
    if !new.picks.fields.is_empty() {
        input["issueFields"] = new
            .picks
            .fields
            .iter()
            .map(|f| serde_json::json!({ "fieldId": f.field_id, "singleSelectOptionId": f.option_id }))
            .collect();
    }
    input
}

#[cfg(test)]
mod tests {
    use super::super::{
        create_issue_mutation, edit_issue_mutation, issue_fields, issue_state_mutation,
        parse_issue_mutation, parse_issues,
    };
    use super::*;
    use crate::github::{FieldChoice, IssueEdit, NewIssuePicks};
    use crate::model::IssueState;
    use issue_fields::{ResolvedIssueMutation, build_batch_request, parse_batch_response};

    fn repo() -> RepoRef {
        RepoRef::new("kuxyy", "pard")
    }

    /// REST issues as GitHub answered them (api-proof.md › Native issue planning): a status, a
    /// milestone and field values of every type; a bare issue; the field name in another case.
    const REST: &str = r#"[
      {"node_id":"I_1","number":1,"title":"Full","body":null,"state":"open","labels":[],
       "updated_at":"2026-12-08T17:51:58Z",
       "status":{"id":"IS_kgAI","name":"In review","category":"started"},
       "milestone":{"number":4,"title":"v4","state":"open"},
       "issue_field_values":[
         {"data_type":"single_select","issue_field_name":"Priority",
          "single_select_option":{"id":"O_1","name":"Urgent","color":"red"}},
         {"data_type":"single_select","issue_field_name":"effort",
          "single_select_option":{"id":"O_2","name":"Large","color":"blue"}},
         {"data_type":"date","issue_field_name":"Due","value":"2026-12-31"},
         {"data_type":"text","issue_field_name":"Notes","value":"x"}
       ]},
      {"node_id":"I_2","number":2,"title":"Bare","body":null,"state":"open","labels":[],
       "updated_at":"2026-12-08T17:51:58Z","status":null,"milestone":null,
       "issue_field_values":[]},
      {"node_id":"I_3","number":3,"title":"Old","body":null,"state":"closed","labels":[],
       "updated_at":"2026-12-08T17:51:58Z"},
      {"node_id":"I_4","number":4,"title":"Odd","body":null,"state":"open","labels":[],
       "updated_at":"2026-12-08T17:51:58Z",
       "status":{"id":"IS_x","name":"Someday"},
       "issue_field_values":[{"data_type":"single_select","issue_field_name":"Priority"}]}
    ]"#;

    #[test]
    fn a_rest_issue_carries_status_priority_effort_and_milestone() {
        let issues = parse_issues(REST, &repo()).unwrap().issues;

        assert_eq!(
            issues[0].planning,
            IssuePlanning {
                status: Some(IssueStatus {
                    name: "In review".into(),
                    category: StatusCategory::Started
                }),
                priority: Some("Urgent".into()),
                effort: Some("Large".into()),
                milestone: Some(IssueMilestone {
                    number: 4,
                    title: "v4".into()
                }),
            },
            "a date and a text field are ignored; `effort` is found in any case"
        );
        assert_eq!(
            issues[1].planning,
            IssuePlanning::default(),
            "null is empty"
        );
        assert_eq!(
            issues[2].planning,
            IssuePlanning::default(),
            "missing is empty"
        );
        assert_eq!(
            issues[3].planning,
            IssuePlanning {
                status: Some(IssueStatus {
                    name: "Someday".into(),
                    category: StatusCategory::Other
                }),
                ..IssuePlanning::default()
            },
            "no category is `other`; a field with no option is empty"
        );
    }

    const GRAPHQL_ISSUE: &str = r#"{
        "id":"I_7","number":7,"title":"Crash","body":null,"state":"CLOSED",
        "updatedAt":"2026-12-11T10:00:00Z","repository":{"nameWithOwner":"kuxyy/pard"},
        "labels":{"nodes":[]},"assignees":{"nodes":[]},
        "status":{"id":"IS_kgAF","name":"Done","category":{"key":"completed","state":"CLOSED"}},
        "milestone":{"id":"M_1","number":2,"title":"v2"},
        "issueFieldValues":{"nodes":[
          {"optionId":"O_9","name":"High","field":{"id":"F_1","name":"Priority"}},
          {},
          {"optionId":"O_8","name":"Small","field":{"id":"F_2","name":"EFFORT"}}
        ]}
    }"#;

    #[test]
    fn a_mutation_answer_carries_the_planning_too() {
        let body = format!(r#"{{"data":{{"answer":{{"issue":{GRAPHQL_ISSUE}}}}}}}"#);

        let answered = parse_issue_mutation(&body, "setIssueStatus").unwrap().value;

        assert_eq!(
            answered.planning.status.unwrap().category,
            StatusCategory::Completed
        );
        assert_eq!(answered.planning.priority.as_deref(), Some("High"));
        assert_eq!(answered.planning.effort.as_deref(), Some("Small"));
        assert_eq!(answered.planning.milestone.unwrap().number, 2);
        assert_eq!(answered.state, IssueState::Closed);
    }

    /// A write that answers an issue and does not ask for its planning would erase the planning
    /// from the cache (the answer lands there): every issue-answering mutation asks for it.
    #[test]
    fn every_mutation_that_answers_an_issue_asks_for_its_planning() {
        let change = |op| IssuePlanningChange {
            issue_id: "I_7".into(),
            repo: repo(),
            op,
        };
        let new = NewIssue {
            repo: repo(),
            title: "T".into(),
            body: String::new(),
            picks: NewIssuePicks::default(),
        };
        let asks = |query: &str| {
            for part in [
                "status { id name category { key state } }",
                "milestone { id number title }",
                "issueFieldValues(first: 25)",
            ] {
                assert!(query.contains(part), "`{part}` missing in {query}");
            }
        };
        asks(
            &edit_issue_mutation(&IssueEdit {
                issue_id: "I_7".into(),
                title: Some("T".into()),
                body: None,
            })
            .0,
        );
        asks(&issue_state_mutation("I_7", IssueState::Closed).0);
        asks(&issue_state_mutation("I_7", IssueState::Open).0);
        asks(&create_issue_mutation("R_1", &new, &[]).0);
        asks(&issue_fields::add_labels_mutation("I_7", &[]).0);
        asks(&issue_fields::remove_labels_mutation("I_7", &[]).0);
        asks(&issue_fields::add_assignees_mutation("I_7", &[]).0);
        asks(&issue_fields::remove_assignees_mutation("I_7", &[]).0);
        asks(
            &set_planning_mutation(&change(PlanningOp::Status {
                status_id: "IS_1".into(),
            }))
            .0,
        );
        let batch = build_batch_request(&[ResolvedIssueMutation::SetPlanning(change(
            PlanningOp::Milestone { milestone_id: None },
        ))]);
        asks(&batch.0);
        assert!(!batch.0.contains("projectV2Ids"));
    }

    #[test]
    fn a_title_edit_does_not_erase_the_planning_in_the_answer() {
        let body = format!(r#"{{"data":{{"answer":{{"issue":{GRAPHQL_ISSUE}}}}}}}"#);
        let after_edit = parse_issue_mutation(&body, "updateIssue").unwrap().value;
        assert_ne!(after_edit.planning, IssuePlanning::default());
    }

    #[test]
    fn the_three_planning_mutations_name_their_inputs() {
        let call = |op| {
            set_planning_mutation(&IssuePlanningChange {
                issue_id: "I_7".into(),
                repo: repo(),
                op,
            })
        };

        let (status, vars) = call(PlanningOp::Status {
            status_id: "IS_kgAF".into(),
        });
        assert!(status.contains("setIssueStatus(input: { issueId: $ii, statusId: $is })"));
        assert_eq!(vars, serde_json::json!({ "ii": "I_7", "is": "IS_kgAF" }));

        let (set, vars) = call(PlanningOp::Field {
            field_id: "F_1".into(),
            option_id: Some("O_9".into()),
        });
        assert!(set.contains("setIssueFieldValue"));
        assert!(set.contains("singleSelectOptionId: $io"));
        assert_eq!(
            vars,
            serde_json::json!({ "ii": "I_7", "if": "F_1", "io": "O_9" })
        );

        let (clear, vars) = call(PlanningOp::Field {
            field_id: "F_1".into(),
            option_id: None,
        });
        assert!(clear.contains("delete: true"));
        assert!(!clear.contains("singleSelectOptionId"));
        assert_eq!(vars, serde_json::json!({ "ii": "I_7", "if": "F_1" }));

        let (milestone, vars) = call(PlanningOp::Milestone {
            milestone_id: Some("M_1".into()),
        });
        assert!(milestone.contains("updateIssue(input: { id: $ii, milestoneId: $im })"));
        assert_eq!(vars, serde_json::json!({ "ii": "I_7", "im": "M_1" }));
        let (_, cleared) = call(PlanningOp::Milestone { milestone_id: None });
        assert_eq!(cleared, serde_json::json!({ "ii": "I_7", "im": null }));
    }

    /// 45 issues of two owners go in aliases of their own, each with its own ids and variables.
    #[test]
    fn a_batch_names_every_alias_with_its_own_ids_and_parses_each_answer() {
        let change = |i: usize, op| {
            ResolvedIssueMutation::SetPlanning(IssuePlanningChange {
                issue_id: format!("I_{i}"),
                repo: repo(),
                op,
            })
        };
        let mutations = vec![
            change(
                1,
                PlanningOp::Status {
                    status_id: "IS_1".into(),
                },
            ),
            change(
                2,
                PlanningOp::Field {
                    field_id: "F_b".into(),
                    option_id: Some("O_b".into()),
                },
            ),
            change(
                3,
                PlanningOp::Milestone {
                    milestone_id: Some("M_3".into()),
                },
            ),
        ];

        let (query, vars) = build_batch_request(&mutations);

        assert!(query.contains("m0: setIssueStatus"), "{query}");
        assert!(query.contains("m1: setIssueFieldValue"), "{query}");
        assert!(query.contains("m2: updateIssue"), "{query}");
        assert_eq!(vars["p0i"], "I_1");
        assert_eq!(vars["p1f"], "F_b");
        assert_eq!(vars["p1o"], "O_b");
        assert_eq!(vars["p2m"], "M_3");

        let body = format!(
            r#"{{"data":{{"m0":{{"issue":{GRAPHQL_ISSUE}}},"m1":null,"m2":{{"issue":{GRAPHQL_ISSUE}}}}},
            "errors":[{{"type":"UNPROCESSABLE","path":["m1"],"message":"Option not found"}}]}}"#
        );
        let parsed = parse_batch_response(&body, &mutations).unwrap();
        assert_eq!(parsed.usage, Usage::graphql(1));
        assert_eq!(
            parsed.value[0]
                .as_ref()
                .unwrap()
                .planning
                .priority
                .as_deref(),
            Some("High")
        );
        assert!(parsed.value[1].is_err(), "one alias refused");
        assert!(parsed.value[2].is_ok());
    }

    #[test]
    fn the_definitions_of_many_repositories_are_one_aliased_query() {
        let repos = [
            RepoRef::new("a", "x"),
            RepoRef::new("b", "y"),
            RepoRef::new("c", "z"),
        ];

        let (query, vars) = definitions_query(&repos);

        assert!(query.contains("r0: repository(owner: $o0, name: $n0)"));
        assert!(query.contains("r2: repository(owner: $o2, name: $n2)"));
        assert!(query.contains("planningStatuses(first: 20)"));
        assert!(query.contains("isInOrganization"));
        assert!(query.contains("rateLimit { cost }"));
        assert_eq!(vars["o1"], "b");
        assert_eq!(vars["n2"], "z");
    }

    /// Recorded answer: the first repository offers fields, the second is an owner without
    /// them, the third GitHub answered `null` for.
    #[test]
    fn the_definitions_answer_is_parsed_per_repository() {
        let repos = [
            RepoRef::new("a", "x"),
            RepoRef::new("b", "y"),
            RepoRef::new("c", "z"),
        ];
        let body = r#"{"data":{
          "r0":{"isInOrganization":true,"planningStatuses":{"nodes":[
                  {"id":"IS_kgAC","name":"Backlog","category":{"key":"backlog"}},
                  {"id":"IS_kgAH","name":"Duplicate","category":{"key":"duplicate"}}]},
                "issueFields":{"nodes":[
                  {"id":"F_p","name":"priority","options":[
                     {"id":"O_1","name":"Urgent","color":"RED"},{"id":"O_2","name":"Low","color":"GRAY"}]},
                  {},
                  {"id":"F_e","name":"Effort","options":[{"id":"O_3","name":"Small","color":"BLUE"}]},
                  {"id":"F_d","name":"Due"}]}},
          "r1":{"isInOrganization":false,"planningStatuses":{"nodes":[]},"issueFields":{"nodes":[]}},
          "r2":null,
          "rateLimit":{"cost":1}},
          "errors":[{"type":"NOT_FOUND","path":["r2"],"locations":[{"line":9,"column":3}],
            "message":"Could not resolve to a Repository with the name 'c/z'."}]}"#;

        let parsed = parse_definitions(body, &repos).unwrap();

        assert_eq!(parsed.usage, Usage::graphql(1));
        assert_eq!(
            parsed.value.len(),
            2,
            "the repository answered null is left out"
        );
        let first = &parsed.value[0];
        assert_eq!(first.repo, repos[0]);
        assert!(first.in_organization);
        assert_eq!(first.statuses[1].category, StatusCategory::Duplicate);
        assert_eq!(first.priority.as_ref().unwrap().id, "F_p");
        assert_eq!(first.priority.as_ref().unwrap().options[0].color, "RED");
        assert_eq!(first.effort.as_ref().unwrap().options[0].name, "Small");
        let owner_without_fields = &parsed.value[1];
        assert_eq!(owner_without_fields.repo, repos[1]);
        assert!(!owner_without_fields.in_organization);
        assert_eq!(owner_without_fields.priority, None);
        assert_eq!(owner_without_fields.effort, None);
    }

    /// The answer to three repositories where `error` is what GitHub says about the second.
    fn answer_with_error(error: &str) -> String {
        format!(
            r#"{{"data":{{
              "r0":{{"planningStatuses":{{"nodes":[]}},"issueFields":{{"nodes":[]}}}},
              "r1":null,
              "r2":{{"planningStatuses":{{"nodes":[]}},"issueFields":{{"nodes":[]}}}},
              "rateLimit":{{"cost":1}}}},"errors":[{error}]}}"#
        )
    }

    fn three() -> [RepoRef; 3] {
        [
            RepoRef::new("a", "x"),
            RepoRef::new("b", "y"),
            RepoRef::new("c", "z"),
        ]
    }

    /// Whatever GitHub says about one repository, under its alias, leaves only that one out.
    #[test]
    fn an_error_under_one_alias_leaves_only_that_repository_out() {
        for error in [
            r#"{"type":"NOT_FOUND","path":["r1"],"message":"gone"}"#,
            r#"{"type":"FORBIDDEN","path":["r1"],"message":"hidden"}"#,
            r#"{"type":"SOMETHING_NEW","path":["r1","issueFields"],"message":"odd"}"#,
            r#"{"path":["r1","planningStatuses"],"message":"no type at all"}"#,
        ] {
            let parsed = parse_definitions(&answer_with_error(error), &three()).unwrap();
            let kept: Vec<_> = parsed.value.iter().map(|p| p.repo.name.as_str()).collect();
            assert_eq!(kept, ["x", "z"], "{error}");
            assert_eq!(parsed.usage, Usage::graphql(1));
        }
    }

    /// GitHub can answer a repository partly: its object is there, an error names a field under
    /// its alias. What it half-said is not stored: the repository is left out like any other.
    #[test]
    fn a_repository_answered_partly_is_left_out_whole() {
        let body = r#"{"data":{
          "r0":{"planningStatuses":{"nodes":[]},"issueFields":{"nodes":[]}},
          "r1":{"planningStatuses":{"nodes":[{"id":"IS_1","name":"Backlog","category":{"key":"backlog"}}]},
                "issueFields":null},
          "rateLimit":{"cost":1}},
          "errors":[{"type":"FORBIDDEN","path":["r1","issueFields"],"message":"no access"}]}"#;
        let repos = [RepoRef::new("a", "x"), RepoRef::new("b", "y")];

        let parsed = parse_definitions(body, &repos).unwrap();

        assert_eq!(parsed.value.len(), 1);
        assert_eq!(parsed.value[0].repo, repos[0]);
    }

    /// An answer that is not GraphQL, or that does not say what it cost, is an error, not an
    /// empty list of definitions.
    #[test]
    fn an_answer_that_is_not_readable_is_an_error() {
        let repos = [RepoRef::new("a", "x")];
        for body in [
            "not json",
            r#"{"data":{"r0":{"planningStatuses":{"nodes":[]},"issueFields":{"nodes":[]}}}}"#,
            r#"{"data":{"r0":{"planningStatuses":{"nodes":[]},"issueFields":{"nodes":[]}},"rateLimit":"free"}}"#,
        ] {
            assert!(
                matches!(
                    parse_definitions(body, &repos),
                    Err(GithubError::Unexpected(_))
                ),
                "{body}"
            );
        }
    }

    /// A rate limit, an error that names no alias and an answer without data are not about one
    /// repository: they fail the whole read.
    #[test]
    fn an_error_that_is_not_about_one_alias_fails_the_whole_read() {
        let limited = r#"{"type":"RATE_LIMITED","path":["r1"],"message":"slow down"}"#;
        assert!(matches!(
            parse_definitions(&answer_with_error(limited), &three()),
            Err(GithubError::RateLimited { .. })
        ));
        for error in [
            r#"{"type":"INTERNAL","message":"boom"}"#,
            r#"{"type":"NOT_FOUND","path":["viewer"],"message":"not an alias"}"#,
            r#"{"type":"NOT_FOUND","path":[],"message":"empty path"}"#,
            r#"{"type":"NOT_FOUND","path":["r9"],"message":"an alias not asked for"}"#,
        ] {
            assert!(
                matches!(
                    parse_definitions(&answer_with_error(error), &three()),
                    Err(GithubError::Unexpected(_))
                ),
                "{error}"
            );
        }
        let no_data = r#"{"errors":[{"type":"NOT_FOUND","path":["r0"],"message":"gone"}]}"#;
        assert!(matches!(
            parse_definitions(no_data, &three()),
            Err(GithubError::Unexpected(_))
        ));
    }

    #[test]
    fn a_create_sends_every_pick_in_the_one_input() {
        let new = NewIssue {
            repo: repo(),
            title: "T".into(),
            body: "B".into(),
            picks: NewIssuePicks {
                status_id: Some("IS_kgAE".into()),
                milestone_id: Some("M_1".into()),
                fields: vec![FieldChoice {
                    field_id: "F_p".into(),
                    option_id: "O_1".into(),
                }],
                labels: vec![],
            },
        };

        let input = create_input("R_1", &new, &["LA_1".into()]);

        assert_eq!(
            input,
            serde_json::json!({
                "repositoryId": "R_1", "title": "T", "body": "B",
                "statusId": "IS_kgAE", "milestoneId": "M_1", "labelIds": ["LA_1"],
                "issueFields": [{ "fieldId": "F_p", "singleSelectOptionId": "O_1" }],
            })
        );
        let bare = create_input(
            "R_1",
            &NewIssue {
                picks: NewIssuePicks::default(),
                ..new
            },
            &[],
        );
        assert_eq!(
            bare,
            serde_json::json!({ "repositoryId": "R_1", "title": "T", "body": "B" }),
            "nothing picked sends no status: GitHub answers Backlog"
        );
    }

    // ---- through the adapter, with scripted answers ----

    use crate::github::{BatchIssueMutation, Github};

    fn scripted(answers: &[String]) -> super::super::RealGithub {
        let github = super::super::RealGithub::new("test".into());
        *github.script.lock().unwrap() = Some(super::super::Script {
            answers: answers.iter().cloned().collect(),
            asked: Vec::new(),
        });
        github
    }

    fn asked(github: &super::super::RealGithub) -> Vec<serde_json::Value> {
        github
            .script
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .asked
            .clone()
    }

    fn answer() -> String {
        format!(r#"{{"data":{{"answer":{{"issue":{GRAPHQL_ISSUE}}}}}}}"#)
    }

    fn status_change() -> IssuePlanningChange {
        IssuePlanningChange {
            issue_id: "I_7".into(),
            repo: repo(),
            op: PlanningOp::Status {
                status_id: "IS_kgAF".into(),
            },
        }
    }

    #[tokio::test]
    async fn a_planning_write_is_one_request_and_answers_the_issue_with_its_planning() {
        let github = scripted(&[answer()]);

        let done = github.set_issue_planning(status_change()).await.unwrap();

        assert_eq!(done.value.node_id, "I_7");
        assert_eq!(done.value.planning.priority.as_deref(), Some("High"));
        assert_eq!(done.usage, Usage::graphql(1));
        assert_eq!(
            asked(&github),
            [serde_json::json!({ "ii": "I_7", "is": "IS_kgAF" })]
        );
    }

    #[tokio::test]
    async fn the_definitions_of_the_chosen_repositories_are_one_request_and_none_is_free() {
        let body = r#"{"data":{"r0":{"planningStatuses":{"nodes":[
              {"id":"IS_kgAC","name":"Backlog","category":{"key":"backlog"}}]},
            "issueFields":{"nodes":[]}},"rateLimit":{"cost":1}}}"#;
        let github = scripted(&[body.to_string()]);

        let nothing = github.list_planning(vec![]).await.unwrap();
        assert_eq!((nothing.value, nothing.usage), (vec![], Usage::NONE));
        assert!(asked(&github).is_empty(), "no repository, no request");

        let read = github.list_planning(vec![repo()]).await.unwrap();
        assert_eq!(read.value[0].statuses[0].name, "Backlog");
        assert_eq!(read.usage, Usage::graphql(1));
        assert_eq!(asked(&github).len(), 1);

        let refused = github.list_planning(vec![repo()]).await;
        assert!(refused.is_err(), "the script ran out: {refused:?}");
    }

    /// The labels of a new issue are resolved to ids first, and everything goes in the one
    /// `createIssue`; with no labels there is no lookup.
    #[tokio::test]
    async fn a_create_resolves_its_labels_and_sends_everything_in_one_mutation() {
        let repo_id = r#"{"data":{"repository":{"id":"R_1"},"rateLimit":{"cost":1}}}"#;
        let catalog = r#"{"data":{"repository":{
            "labels":{"pageInfo":{"hasNextPage":false,"endCursor":null},
                "nodes":[{"id":"LA_1","name":"bug","color":"d73a4a"}]},
            "assignableUsers":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]}
        },"rateLimit":{"cost":1}}}"#;
        let github = scripted(&[repo_id.into(), catalog.into(), answer()]);
        let new = NewIssue {
            repo: repo(),
            title: "T".into(),
            body: String::new(),
            picks: NewIssuePicks {
                status_id: Some("IS_kgAE".into()),
                labels: vec!["Bug".into()],
                ..NewIssuePicks::default()
            },
        };

        let created = github.create_issue(new.clone()).await.unwrap();

        assert_eq!(created.value.node_id, "I_7");
        assert_eq!(created.usage, Usage::graphql(3), "id, labels, create");
        let sent = asked(&github);
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[2]["input"]["labelIds"], serde_json::json!(["LA_1"]));
        assert_eq!(sent[2]["input"]["statusId"], "IS_kgAE");

        // The repository id is remembered, and no labels means no catalog.
        let again = scripted(&[repo_id.into(), answer(), answer()]);
        again
            .create_issue(NewIssue {
                picks: NewIssuePicks::default(),
                ..new.clone()
            })
            .await
            .unwrap();
        again
            .create_issue(NewIssue {
                picks: NewIssuePicks::default(),
                ..new
            })
            .await
            .unwrap();
        assert_eq!(asked(&again).len(), 3);
    }

    #[tokio::test]
    async fn a_batch_of_planning_writes_resolves_nothing_and_answers_each_alias() {
        let body = format!(
            r#"{{"data":{{"m0":{{"issue":{GRAPHQL_ISSUE}}},"m1":{{"issue":null}},"m2":5}}}}"#
        );
        let github = scripted(&[body]);
        let change = |n: u32| {
            BatchIssueMutation::SetPlanning(IssuePlanningChange {
                issue_id: format!("I_{n}"),
                ..status_change()
            })
        };

        let done = github
            .batch_issue_writes(vec![change(1), change(2), change(3)])
            .await
            .unwrap();

        assert_eq!(asked(&github).len(), 1, "one request, no lookups");
        assert_eq!(
            done.value[0].as_ref().unwrap().planning.priority.as_deref(),
            Some("High")
        );
        assert!(
            matches!(&done.value[1], Err(GithubError::Unexpected(m)) if m.contains("came back empty")),
            "{:?}",
            done.value[1]
        );
        assert!(
            matches!(&done.value[2], Err(GithubError::Unexpected(_))),
            "{:?}",
            done.value[2]
        );
    }

    #[test]
    fn a_definition_of_a_shape_this_build_does_not_know_is_refused_by_repository() {
        let body = r#"{"data":{"r0":{"planningStatuses":5},"rateLimit":{"cost":1}}}"#;

        let refused = parse_definitions(body, &[repo()]);

        assert!(
            matches!(&refused, Err(GithubError::Unexpected(m)) if m.starts_with("planning of kuxyy/pard")),
            "{refused:?}"
        );
    }
}
