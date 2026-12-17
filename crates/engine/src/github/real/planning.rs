//! Native issue planning on the real adapter (ADR-0012, api-proof.md › Native issue planning):
//! what a REST or GraphQL issue carries, the definitions query, and the planning mutations.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{ISSUE_FRAGMENT, parse_graphql};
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
/// answered `null` for is left out.
pub(crate) fn parse_definitions(
    body: &str,
    repos: &[RepoRef],
) -> Result<Metered<Vec<RepoPlanning>>, GithubError> {
    #[derive(Deserialize)]
    struct Data {
        #[serde(flatten)]
        aliases: BTreeMap<String, serde_json::Value>,
        #[serde(rename = "rateLimit")]
        rate_limit: Cost,
    }
    #[derive(Deserialize)]
    struct Cost {
        cost: u32,
    }
    let data: Data = parse_graphql(body, "planning definitions")?;
    let mut out = Vec::new();
    for (i, repo) in repos.iter().enumerate() {
        let Some(value) = data.aliases.get(&format!("r{i}")).filter(|v| !v.is_null()) else {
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
            statuses,
            priority: field_named(PRIORITY_FIELD),
            effort: field_named(EFFORT_FIELD),
        });
    }
    Ok(Metered {
        value: out,
        usage: Usage::graphql(data.rate_limit.cost),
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
