//! GraphQL queries, mutations, and aliased batches for issue labels, assignees, and repository
//! options (`addLabelsToLabelable`, `removeLabelsFromLabelable`, `addAssigneesToAssignable`,
//! `removeAssigneesFromAssignable`).

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{GqlIssue, ISSUE_FRAGMENT, PageInfo, RateLimitCost, issue_from_gql, parse_graphql};
use crate::github::{GithubError, MUTATION_POINTS, Metered, Usage};
use crate::model::{Assignee, Label, RemoteIssue, RepoIssueOptions, RepoRef};

/// A repository label with its GraphQL `node_id` (needed by `addLabelsToLabelable` and
/// `removeLabelsFromLabelable`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedLabel {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) color: String,
}

/// An assignable user with their GraphQL `node_id` (needed by `addAssigneesToAssignable` and
/// `removeAssigneesFromAssignable`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedAssignee {
    pub(crate) id: String,
    pub(crate) login: String,
    pub(crate) avatar_url: String,
}

/// A repository's labels and assignable users as cached in memory by `RealGithub`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedRepoOptions {
    pub(crate) repo: RepoRef,
    pub(crate) labels: Vec<CachedLabel>,
    pub(crate) assignees: Vec<CachedAssignee>,
}

impl CachedRepoOptions {
    pub(crate) fn into_public(self) -> RepoIssueOptions {
        RepoIssueOptions {
            repo: self.repo,
            labels: self
                .labels
                .into_iter()
                .map(|l| Label {
                    name: l.name,
                    color: l.color,
                })
                .collect(),
            assignees: self
                .assignees
                .into_iter()
                .map(|a| Assignee {
                    login: a.login,
                    avatar_url: a.avatar_url,
                })
                .collect(),
        }
    }

    pub(crate) fn to_public(&self) -> RepoIssueOptions {
        self.clone().into_public()
    }
}

/// A repository's labels and assignable users, paged independently by cursor (1 point per page).
pub(crate) const REPO_OPTIONS_QUERY: &str = "query(
  $owner: String!,
  $name: String!,
  $labelsAfter: String,
  $assigneesAfter: String,
  $includeLabels: Boolean!,
  $includeAssignees: Boolean!
) {
  repository(owner: $owner, name: $name) {
    labels(first: 100, after: $labelsAfter) @include(if: $includeLabels) {
      pageInfo { hasNextPage endCursor }
      nodes { id name color }
    }
    assignableUsers(first: 100, after: $assigneesAfter) @include(if: $includeAssignees) {
      pageInfo { hasNextPage endCursor }
      nodes { id login avatarUrl }
    }
  }
  rateLimit { cost }
}";

pub(crate) fn repo_options_variables(
    repo: &RepoRef,
    labels_after: Option<&str>,
    include_labels: bool,
    assignees_after: Option<&str>,
    include_assignees: bool,
) -> serde_json::Value {
    serde_json::json!({
        "owner": repo.owner,
        "name": repo.name,
        "labelsAfter": labels_after,
        "assigneesAfter": assignees_after,
        "includeLabels": include_labels,
        "includeAssignees": include_assignees,
    })
}

/// Looks up one user's `node_id` by login when they were not in `assignableUsers(first: 100)`.
pub(crate) const USER_ID_QUERY: &str = "query($login: String!) {
  user(login: $login) { id login avatarUrl }
  rateLimit { cost }
}";

pub(crate) const ADD_LABELS_MUTATION: &str = "mutation($id: ID!, $labelIds: [ID!]!) {
  answer: addLabelsToLabelable(input: { labelableId: $id, labelIds: $labelIds }) {
    labelable { ... on Issue { ...issue } }
  }
}";

pub(crate) const REMOVE_LABELS_MUTATION: &str = "mutation($id: ID!, $labelIds: [ID!]!) {
  answer: removeLabelsFromLabelable(input: { labelableId: $id, labelIds: $labelIds }) {
    labelable { ... on Issue { ...issue } }
  }
}";

pub(crate) const ADD_ASSIGNEES_MUTATION: &str = "mutation($id: ID!, $assigneeIds: [ID!]!) {
  answer: addAssigneesToAssignable(input: { assignableId: $id, assigneeIds: $assigneeIds }) {
    assignable { ... on Issue { ...issue } }
  }
}";

pub(crate) const REMOVE_ASSIGNEES_MUTATION: &str = "mutation($id: ID!, $assigneeIds: [ID!]!) {
  answer: removeAssigneesFromAssignable(input: { assignableId: $id, assigneeIds: $assigneeIds }) {
    assignable { ... on Issue { ...issue } }
  }
}";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoOptionsData {
    repository: Option<RepoOptionsNode>,
    rate_limit: RateLimitCost,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoOptionsNode {
    labels: Option<GqlPagedNodes<GqlRepoLabel>>,
    assignable_users: Option<GqlPagedNodes<GqlRepoUser>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlPagedNodes<T> {
    page_info: PageInfo,
    nodes: Vec<Option<T>>,
}

/// One page of [`REPO_OPTIONS_QUERY`], with independent cursors for labels and assignable users.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RepoOptionsPage {
    pub(crate) labels: Vec<CachedLabel>,
    pub(crate) labels_end_cursor: Option<String>,
    pub(crate) assignees: Vec<CachedAssignee>,
    pub(crate) assignees_end_cursor: Option<String>,
}

#[derive(Deserialize)]
struct GqlRepoLabel {
    id: String,
    name: String,
    color: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlRepoUser {
    id: String,
    login: String,
    avatar_url: Option<String>,
}

pub(crate) fn parse_repo_options_page(
    body: &str,
    repo: &RepoRef,
) -> Result<Metered<RepoOptionsPage>, GithubError> {
    check_executed(body)?;
    let what = repo.full_name();
    let data: RepoOptionsData = parse_graphql(body, &what)?;
    let Some(repository) = data.repository else {
        return Err(GithubError::NotFound(what));
    };
    let (labels, labels_end_cursor) = match repository.labels {
        Some(conn) => {
            let next = conn
                .page_info
                .end_cursor
                .filter(|_| conn.page_info.has_next_page);
            let items = conn
                .nodes
                .into_iter()
                .flatten()
                .map(|l| CachedLabel {
                    id: l.id,
                    name: l.name,
                    color: l.color.unwrap_or_default(),
                })
                .collect();
            (items, next)
        }
        None => (Vec::new(), None),
    };
    let (assignees, assignees_end_cursor) = match repository.assignable_users {
        Some(conn) => {
            let next = conn
                .page_info
                .end_cursor
                .filter(|_| conn.page_info.has_next_page);
            let items = conn
                .nodes
                .into_iter()
                .flatten()
                .map(|u| CachedAssignee {
                    id: u.id,
                    login: u.login,
                    avatar_url: u.avatar_url.unwrap_or_default(),
                })
                .collect();
            (items, next)
        }
        None => (Vec::new(), None),
    };

    Ok(Metered {
        value: RepoOptionsPage {
            labels,
            labels_end_cursor,
            assignees,
            assignees_end_cursor,
        },
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

/// Deduplicates (case-insensitively) and sorts accumulated labels and assignable users.
pub(crate) fn finalize_repo_options(
    repo: RepoRef,
    raw_labels: Vec<CachedLabel>,
    raw_assignees: Vec<CachedAssignee>,
) -> CachedRepoOptions {
    let mut labels: Vec<CachedLabel> = Vec::with_capacity(raw_labels.len());
    for label in raw_labels {
        if !labels
            .iter()
            .any(|l| l.name.eq_ignore_ascii_case(&label.name))
        {
            labels.push(label);
        }
    }
    labels.sort_by_key(|a| a.name.to_lowercase());

    let mut assignees: Vec<CachedAssignee> = Vec::with_capacity(raw_assignees.len());
    for assignee in raw_assignees {
        if !assignees
            .iter()
            .any(|a| a.login.eq_ignore_ascii_case(&assignee.login))
        {
            assignees.push(assignee);
        }
    }
    assignees.sort_by_key(|a| a.login.to_lowercase());

    CachedRepoOptions {
        repo,
        labels,
        assignees,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserIdData {
    user: Option<GqlRepoUser>,
    rate_limit: RateLimitCost,
}

pub(crate) fn parse_user_id(
    body: &str,
    login: &str,
) -> Result<Metered<CachedAssignee>, GithubError> {
    check_executed(body)?;
    let what = format!("user {login}");
    let data: UserIdData = parse_graphql(body, &what)?;
    let Some(user) = data.user else {
        return Err(GithubError::NotFound(what));
    };
    Ok(Metered {
        value: CachedAssignee {
            id: user.id,
            login: user.login,
            avatar_url: user.avatar_url.unwrap_or_default(),
        },
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

pub(crate) fn add_labels_mutation(
    issue_id: &str,
    label_ids: &[String],
) -> (String, serde_json::Value) {
    (
        format!("{ADD_LABELS_MUTATION}\n{ISSUE_FRAGMENT}"),
        serde_json::json!({ "id": issue_id, "labelIds": label_ids }),
    )
}

pub(crate) fn remove_labels_mutation(
    issue_id: &str,
    label_ids: &[String],
) -> (String, serde_json::Value) {
    (
        format!("{REMOVE_LABELS_MUTATION}\n{ISSUE_FRAGMENT}"),
        serde_json::json!({ "id": issue_id, "labelIds": label_ids }),
    )
}

pub(crate) fn add_assignees_mutation(
    issue_id: &str,
    assignee_ids: &[String],
) -> (String, serde_json::Value) {
    (
        format!("{ADD_ASSIGNEES_MUTATION}\n{ISSUE_FRAGMENT}"),
        serde_json::json!({ "id": issue_id, "assigneeIds": assignee_ids }),
    )
}

pub(crate) fn remove_assignees_mutation(
    issue_id: &str,
    assignee_ids: &[String],
) -> (String, serde_json::Value) {
    (
        format!("{REMOVE_ASSIGNEES_MUTATION}\n{ISSUE_FRAGMENT}"),
        serde_json::json!({ "id": issue_id, "assigneeIds": assignee_ids }),
    )
}

#[derive(Deserialize)]
struct LabelableMutationData {
    answer: Option<LabelableAnswer>,
}

#[derive(Deserialize)]
struct LabelableAnswer {
    labelable: Option<GqlIssue>,
}

#[derive(Deserialize)]
struct AssignableMutationData {
    answer: Option<AssignableAnswer>,
}

#[derive(Deserialize)]
struct PlanningAnswer {
    issue: Option<GqlIssue>,
}

#[derive(Deserialize)]
struct AssignableAnswer {
    assignable: Option<GqlIssue>,
}

pub(crate) fn parse_labelable_mutation(
    body: &str,
    what: &str,
) -> Result<Metered<RemoteIssue>, GithubError> {
    check_executed(body)?;
    let data: LabelableMutationData = parse_graphql(body, what)?;
    let issue = data
        .answer
        .and_then(|a| a.labelable)
        .ok_or_else(|| GithubError::Unexpected(format!("{what} came back empty")))?;
    Ok(Metered {
        value: issue_from_gql(issue)?,
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

pub(crate) fn parse_assignable_mutation(
    body: &str,
    what: &str,
) -> Result<Metered<RemoteIssue>, GithubError> {
    check_executed(body)?;
    let data: AssignableMutationData = parse_graphql(body, what)?;
    let issue = data
        .answer
        .and_then(|a| a.assignable)
        .ok_or_else(|| GithubError::Unexpected(format!("{what} came back empty")))?;
    Ok(Metered {
        value: issue_from_gql(issue)?,
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

/// One resolved issue label/assignee mutation ready to travel in an aliased GraphQL batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolvedIssueMutation {
    /// A status, issue field or milestone change: it carries its own ids.
    SetPlanning(crate::github::IssuePlanningChange),
    AddLabels {
        issue_id: String,
        label_ids: Vec<String>,
    },
    RemoveLabels {
        issue_id: String,
        label_ids: Vec<String>,
    },
    AddAssignees {
        issue_id: String,
        assignee_ids: Vec<String>,
    },
    RemoveAssignees {
        issue_id: String,
        assignee_ids: Vec<String>,
    },
}

impl ResolvedIssueMutation {
    fn issue_id(&self) -> &str {
        match self {
            ResolvedIssueMutation::SetPlanning(change) => &change.issue_id,
            ResolvedIssueMutation::AddLabels { issue_id, .. }
            | ResolvedIssueMutation::RemoveLabels { issue_id, .. }
            | ResolvedIssueMutation::AddAssignees { issue_id, .. }
            | ResolvedIssueMutation::RemoveAssignees { issue_id, .. } => issue_id,
        }
    }
}

/// Builds a single GraphQL mutation document and its variables map for `mutations`, aliasing
/// entry `i` as `m{i}`.
pub(crate) fn build_batch_request(
    mutations: &[ResolvedIssueMutation],
) -> (String, serde_json::Value) {
    let mut decls = Vec::with_capacity(mutations.len() * 2);
    let mut fields = Vec::with_capacity(mutations.len());
    let mut vars = serde_json::Map::new();

    for (i, mutation) in mutations.iter().enumerate() {
        if let ResolvedIssueMutation::SetPlanning(change) = mutation {
            let (call, call_decls, call_vars) =
                super::planning::planning_call(&format!("p{i}"), &format!("m{i}"), change);
            decls.push(call_decls);
            fields.push(call);
            if let serde_json::Value::Object(call_vars) = call_vars {
                vars.extend(call_vars);
            }
            continue;
        }
        decls.push(format!("$i{i}: ID!"));
        decls.push(format!("$v{i}: [ID!]!"));
        match mutation {
            ResolvedIssueMutation::SetPlanning(_) => {}
            ResolvedIssueMutation::AddLabels {
                issue_id,
                label_ids,
            } => {
                vars.insert(format!("i{i}"), serde_json::Value::String(issue_id.clone()));
                vars.insert(format!("v{i}"), serde_json::json!(label_ids));
                fields.push(format!(
                    "  m{i}: addLabelsToLabelable(input: {{ labelableId: $i{i}, labelIds: $v{i} }}) {{ labelable {{ ... on Issue {{ ...issue }} }} }}"
                ));
            }
            ResolvedIssueMutation::RemoveLabels {
                issue_id,
                label_ids,
            } => {
                vars.insert(format!("i{i}"), serde_json::Value::String(issue_id.clone()));
                vars.insert(format!("v{i}"), serde_json::json!(label_ids));
                fields.push(format!(
                    "  m{i}: removeLabelsFromLabelable(input: {{ labelableId: $i{i}, labelIds: $v{i} }}) {{ labelable {{ ... on Issue {{ ...issue }} }} }}"
                ));
            }
            ResolvedIssueMutation::AddAssignees {
                issue_id,
                assignee_ids,
            } => {
                vars.insert(format!("i{i}"), serde_json::Value::String(issue_id.clone()));
                vars.insert(format!("v{i}"), serde_json::json!(assignee_ids));
                fields.push(format!(
                    "  m{i}: addAssigneesToAssignable(input: {{ assignableId: $i{i}, assigneeIds: $v{i} }}) {{ assignable {{ ... on Issue {{ ...issue }} }} }}"
                ));
            }
            ResolvedIssueMutation::RemoveAssignees {
                issue_id,
                assignee_ids,
            } => {
                vars.insert(format!("i{i}"), serde_json::Value::String(issue_id.clone()));
                vars.insert(format!("v{i}"), serde_json::json!(assignee_ids));
                fields.push(format!(
                    "  m{i}: removeAssigneesFromAssignable(input: {{ assignableId: $i{i}, assigneeIds: $v{i} }}) {{ assignable {{ ... on Issue {{ ...issue }} }} }}"
                ));
            }
        }
    }

    let query = format!(
        "mutation({}) {{\n{}\n}}\n{ISSUE_FRAGMENT}",
        decls.join(", "),
        fields.join("\n")
    );
    (query, serde_json::Value::Object(vars))
}

/// An answer's `data` and its errors.
#[derive(Deserialize)]
struct BatchAnswer {
    data: Option<BTreeMap<String, serde_json::Value>>,
    errors: Option<Vec<BatchError>>,
}

/// GitHub's own failure while executing (a timeout or a bug of theirs), with no error type.
fn gave_up(error: &BatchError) -> bool {
    error.kind.is_none() && error.message.starts_with("Something went wrong")
}

/// Whether GitHub reported a transient execution failure (`"Something went wrong..."` or
/// `RESOURCE_LIMITS_EXCEEDED`) with no data, so the answer says nothing about the changes in it.
/// Such a request is sent again. Untyped null responses without a transient server error are
/// refused so they do not keep retrying forever with backoff.
fn server_failure(data_missing: bool, errors: &[BatchError]) -> Option<GithubError> {
    let transient_limits = data_missing
        && errors
            .iter()
            .any(|e| e.kind.as_deref() == Some("RESOURCE_LIMITS_EXCEEDED"));
    if !transient_limits && !errors.iter().any(gave_up) {
        return None;
    }
    let why: Vec<&str> = errors.iter().map(|e| e.message.as_str()).collect();
    Some(GithubError::NoAnswer(why.join("; ")))
}

/// [`server_failure`] for an answer with one field: a change sent alone, or a lookup. An
/// answer that is not JSON is left to the parser.
fn check_executed(body: &str) -> Result<(), GithubError> {
    let Ok(answer) = serde_json::from_str::<BatchAnswer>(body) else {
        return Ok(());
    };
    let errors = answer.errors.unwrap_or_default();
    match server_failure(answer.data.is_none(), &errors) {
        Some(failure) => Err(failure),
        None => Ok(()),
    }
}

#[derive(Deserialize)]
struct BatchError {
    message: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    path: Option<Vec<serde_json::Value>>,
}

/// Parses an aliased issue-mutation batch response into one `Result<RemoteIssue, GithubError>` per
/// input mutation, in order.
pub(crate) fn parse_batch_response(
    body: &str,
    mutations: &[ResolvedIssueMutation],
) -> Result<Metered<Vec<Result<RemoteIssue, GithubError>>>, GithubError> {
    let answer: BatchAnswer = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("GraphQL batch answer: {e}")))?;
    let errors = answer.errors.unwrap_or_default();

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
        if let Some(failure) = server_failure(true, &errors) {
            return Err(failure);
        }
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
        let what = mutation.issue_id();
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
        results.push(parse_alias_issue(value, mutation, what));
    }

    Ok(Metered {
        value: results,
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

fn alias_of(error: &BatchError) -> Option<&str> {
    error.path.as_ref()?.first()?.as_str()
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
    if errors.iter().any(|e| gave_up(e)) {
        return GithubError::NoAnswer(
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

fn parse_alias_issue(
    value: &serde_json::Value,
    mutation: &ResolvedIssueMutation,
    what: &str,
) -> Result<RemoteIssue, GithubError> {
    let issue = match mutation {
        ResolvedIssueMutation::SetPlanning(_) => {
            let answer: PlanningAnswer = serde_json::from_value(value.clone())
                .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
            answer
                .issue
                .ok_or_else(|| GithubError::Unexpected(format!("{what} came back empty")))?
        }
        ResolvedIssueMutation::AddLabels { .. } | ResolvedIssueMutation::RemoveLabels { .. } => {
            let answer: LabelableAnswer = serde_json::from_value(value.clone())
                .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
            answer
                .labelable
                .ok_or_else(|| GithubError::Unexpected(format!("{what} came back empty")))?
        }
        ResolvedIssueMutation::AddAssignees { .. }
        | ResolvedIssueMutation::RemoveAssignees { .. } => {
            let answer: AssignableAnswer = serde_json::from_value(value.clone())
                .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
            answer
                .assignable
                .ok_or_else(|| GithubError::Unexpected(format!("{what} came back empty")))?
        }
    };
    issue_from_gql(issue)
}

#[cfg(test)]
mod tests {
    use super::super::{RealGithub, Script};
    use super::*;
    use crate::github::{BatchIssueMutation, Github, IssueAssigneeChange, IssueLabelChange};
    use crate::model::IssueState;

    fn sample_issue_json(id: &str, number: u64, labels: &[&str], assignees: &[&str]) -> String {
        let labels_json: Vec<String> = labels
            .iter()
            .map(|n| format!(r#"{{"name":"{n}","color":"d73a4a"}}"#))
            .collect();
        let assignees_json: Vec<String> = assignees
            .iter()
            .map(|l| format!(r#"{{"login":"{l}","avatarUrl":"https://avatars/{l}"}}"#))
            .collect();
        format!(
            r#"{{
                "id": "{id}",
                "number": {number},
                "title": "Issue {number}",
                "body": "Body",
                "state": "OPEN",
                "updatedAt": "2026-12-12T04:00:00Z",
                "repository": {{ "nameWithOwner": "kuxyy/pard" }},
                "labels": {{ "nodes": [{}] }},
                "assignees": {{ "nodes": [{}] }}
            }}"#,
            labels_json.join(","),
            assignees_json.join(",")
        )
    }

    #[test]
    fn repo_options_paginates_labels_and_assignees_independently() {
        let repo = RepoRef::new("kuxyy", "pard");
        let vars1 = repo_options_variables(&repo, None, true, None, true);
        assert_eq!(vars1["includeLabels"], true);
        assert_eq!(vars1["includeAssignees"], true);
        assert!(vars1["labelsAfter"].is_null());

        let page1_body = r#"{
            "data": {
                "repository": {
                    "labels": {
                        "pageInfo": { "hasNextPage": true, "endCursor": "L_CURSOR_1" },
                        "nodes": [
                            { "id": "LA_2", "name": "urgent", "color": "ff0000" },
                            null,
                            { "id": "LA_1", "name": "bug", "color": "d73a4a" }
                        ]
                    },
                    "assignableUsers": {
                        "pageInfo": { "hasNextPage": false, "endCursor": "U_CURSOR_1" },
                        "nodes": [
                            { "id": "U_2", "login": "octo", "avatarUrl": "https://a/octo" },
                            { "id": "U_1", "login": "Alice", "avatarUrl": null }
                        ]
                    }
                },
                "rateLimit": { "cost": 1 }
            }
        }"#;
        let page1 = parse_repo_options_page(page1_body, &repo).unwrap();
        assert_eq!(page1.usage, Usage::graphql(1));
        assert_eq!(page1.value.labels_end_cursor.as_deref(), Some("L_CURSOR_1"));
        assert_eq!(page1.value.assignees_end_cursor, None);

        // Page 2 only asks for labels, omitting assignableUsers via @include(if: false).
        let vars2 = repo_options_variables(
            &repo,
            page1.value.labels_end_cursor.as_deref(),
            true,
            None,
            false,
        );
        assert_eq!(vars2["includeLabels"], true);
        assert_eq!(vars2["includeAssignees"], false);
        assert_eq!(vars2["labelsAfter"], "L_CURSOR_1");

        let page2_body = r#"{
            "data": {
                "repository": {
                    "labels": {
                        "pageInfo": { "hasNextPage": false, "endCursor": null },
                        "nodes": [
                            { "id": "LA_3", "name": "area:sync", "color": "0075ca" }
                        ]
                    }
                },
                "rateLimit": { "cost": 1 }
            }
        }"#;
        let page2 = parse_repo_options_page(page2_body, &repo).unwrap();
        assert_eq!(page2.usage, Usage::graphql(1));
        assert_eq!(page2.value.labels_end_cursor, None);
        assert!(page2.value.assignees.is_empty());

        let mut all_labels = page1.value.labels;
        all_labels.extend(page2.value.labels);
        let merged = finalize_repo_options(repo, all_labels, page1.value.assignees);
        assert_eq!(
            merged
                .labels
                .iter()
                .map(|l| l.name.as_str())
                .collect::<Vec<_>>(),
            ["area:sync", "bug", "urgent"]
        );
        assert_eq!(
            merged
                .assignees
                .iter()
                .map(|a| a.login.as_str())
                .collect::<Vec<_>>(),
            ["Alice", "octo"]
        );
        assert_eq!(merged.assignees[0].avatar_url, "");
    }

    #[test]
    fn label_and_assignee_mutations_parse_full_issue() {
        let issue = sample_issue_json("I_1", 1, &["bug", "urgent"], &["kuxyy"]);
        let label_body = format!(r#"{{"data":{{"answer":{{"labelable":{issue}}}}}}}"#);
        let parsed = parse_labelable_mutation(&label_body, "I_1").unwrap();
        assert_eq!(parsed.usage, Usage::graphql(1));
        assert_eq!(parsed.value.node_id, "I_1");
        assert_eq!(parsed.value.state, IssueState::Open);
        assert_eq!(parsed.value.labels.len(), 2);
        assert_eq!(parsed.value.assignees[0].login, "kuxyy");

        let assignee_body = format!(r#"{{"data":{{"answer":{{"assignable":{issue}}}}}}}"#);
        let parsed = parse_assignable_mutation(&assignee_body, "I_1").unwrap();
        assert_eq!(parsed.value.node_id, "I_1");
        assert_eq!(parsed.value.assignees[0].login, "kuxyy");
    }

    #[test]
    fn batch_builds_aliased_mutations_and_handles_partial_failure() {
        let mutations = vec![
            ResolvedIssueMutation::AddLabels {
                issue_id: "I_1".into(),
                label_ids: vec!["LA_1".into()],
            },
            ResolvedIssueMutation::RemoveLabels {
                issue_id: "I_2".into(),
                label_ids: vec!["LA_2".into()],
            },
            ResolvedIssueMutation::AddAssignees {
                issue_id: "I_3".into(),
                assignee_ids: vec!["U_1".into()],
            },
        ];
        let (query, vars) = build_batch_request(&mutations);
        assert!(query.contains("m0: addLabelsToLabelable"));
        assert!(query.contains("m1: removeLabelsFromLabelable"));
        assert!(query.contains("m2: addAssigneesToAssignable"));
        assert_eq!(vars["i0"], "I_1");
        assert_eq!(vars["v0"], serde_json::json!(["LA_1"]));
        assert_eq!(vars["v2"], serde_json::json!(["U_1"]));

        let i1 = sample_issue_json("I_1", 1, &["bug"], &[]);
        let i3 = sample_issue_json("I_3", 3, &[], &["kuxyy"]);
        let body = format!(
            r#"{{
                "data": {{
                    "m0": {{ "labelable": {i1} }},
                    "m1": null,
                    "m2": {{ "assignable": {i3} }}
                }},
                "errors": [
                    {{ "type": "NOT_FOUND", "path": ["m1"], "message": "Could not resolve to a node" }}
                ]
            }}"#
        );
        let parsed = parse_batch_response(&body, &mutations).unwrap();
        assert_eq!(parsed.usage, Usage::graphql(1));
        assert_eq!(parsed.value.len(), 3);
        assert_eq!(parsed.value[0].as_ref().unwrap().node_id, "I_1");
        assert!(matches!(parsed.value[1], Err(GithubError::NotFound(_))));
        assert_eq!(parsed.value[2].as_ref().unwrap().node_id, "I_3");
    }

    fn scripted(answers: &[String]) -> RealGithub {
        let github = RealGithub::new("test".into());
        *github.script.lock().unwrap() = Some(Script {
            answers: answers.iter().cloned().collect(),
            asked: Vec::new(),
        });
        github
    }

    fn asked(github: &RealGithub) -> Vec<serde_json::Value> {
        github
            .script
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .asked
            .clone()
    }

    fn catalog(label_id: &str, user_id: &str) -> String {
        format!(
            r#"{{"data":{{"repository":{{
                "labels":{{"pageInfo":{{"hasNextPage":false,"endCursor":null}},
                    "nodes":[{{"id":"{label_id}","name":"bug","color":"d73a4a"}}]}},
                "assignableUsers":{{"pageInfo":{{"hasNextPage":false,"endCursor":null}},
                    "nodes":[{{"id":"{user_id}","login":"alice","avatarUrl":null}}]}}
            }},"rateLimit":{{"cost":1}}}}}}"#
        )
    }

    fn not_found(path: &str) -> String {
        format!(
            r#"{{"data":{{"{path}":null}},"errors":[
                {{"type":"NOT_FOUND","path":["{path}"],"message":"Could not resolve to a node"}}]}}"#
        )
    }

    fn written(field: &str) -> String {
        let issue = sample_issue_json("I_1", 1, &["bug"], &["alice"]);
        format!(r#"{{"data":{{"answer":{{"{field}":{issue}}}}}}}"#)
    }

    fn labels(issue: &str, name: &str) -> IssueLabelChange {
        IssueLabelChange {
            issue_id: issue.into(),
            repo: RepoRef::new("kuxyy", "pard"),
            labels: vec![name.into()],
        }
    }

    fn assignees(issue: &str, login: &str) -> IssueAssigneeChange {
        IssueAssigneeChange {
            issue_id: issue.into(),
            repo: RepoRef::new("kuxyy", "pard"),
            assignees: vec![login.into()],
        }
    }

    /// A bulk action naming a label GitHub no longer has: the catalog is read once for the whole
    /// request, not once per issue, and what was read is counted even though every entry is
    /// refused.
    #[tokio::test]
    async fn a_missing_name_is_looked_up_once_per_request_and_counted() {
        let same = catalog("LA_1", "U_1");
        let github = scripted(&[same.clone(), same.clone(), same.clone()]);
        let batch = |name: &str| {
            ["I_1", "I_2", "I_3"]
                .map(|id| BatchIssueMutation::AddLabels(labels(id, name)))
                .to_vec()
        };

        let first = github.batch_issue_writes(batch("ghost")).await.unwrap();
        assert!(
            first
                .value
                .iter()
                .all(|r| matches!(r, Err(GithubError::NotFound(_))))
        );
        assert_eq!(asked(&github).len(), 1);
        assert_eq!(first.usage, Usage::graphql(1));

        // With the catalog in memory, a miss reads it again, once.
        let second = github.batch_issue_writes(batch("phantom")).await.unwrap();
        assert_eq!(asked(&github).len(), 2);
        assert_eq!(second.usage, Usage::graphql(1));

        // The same for a login nobody has: one `user(login:)` for the request.
        let unknown = r#"{"data":{"user":null,"rateLimit":{"cost":1}},"errors":[
            {"type":"NOT_FOUND","path":["user"],"message":"Could not resolve to a User"}]}"#
            .to_string();
        let github = scripted(&[catalog("LA_1", "U_1"), unknown.clone(), unknown]);
        let third = github
            .batch_issue_writes(
                ["I_1", "I_2"]
                    .map(|id| BatchIssueMutation::AddAssignees(assignees(id, "ghost")))
                    .to_vec(),
            )
            .await
            .unwrap();
        assert_eq!(asked(&github).len(), 2);
        assert_eq!(third.usage, Usage::graphql(2));
    }

    /// A label deleted and made again keeps its name under a new id: GitHub not finding the old
    /// one drops it from memory, so the next write of that name works without a restart.
    #[tokio::test]
    async fn a_write_github_cannot_resolve_forgets_the_cached_ids() {
        let github = scripted(&[
            catalog("LA_old", "U_old"),
            not_found("answer"),
            catalog("LA_new", "U_old"),
            written("labelable"),
        ]);
        let refused = github.add_issue_labels(labels("I_1", "bug")).await;
        assert!(matches!(refused, Err(GithubError::NotFound(_))));
        github.add_issue_labels(labels("I_1", "bug")).await.unwrap();
        assert_eq!(asked(&github)[3]["labelIds"], serde_json::json!(["LA_new"]));

        let github = scripted(&[
            catalog("LA_1", "U_old"),
            not_found("answer"),
            catalog("LA_1", "U_new"),
            written("assignable"),
        ]);
        let refused = github.add_issue_assignees(assignees("I_1", "alice")).await;
        assert!(matches!(refused, Err(GithubError::NotFound(_))));
        github
            .add_issue_assignees(assignees("I_1", "alice"))
            .await
            .unwrap();
        assert_eq!(
            asked(&github)[3]["assigneeIds"],
            serde_json::json!(["U_new"])
        );

        // One alias of a batch not resolved does the same.
        let issue = sample_issue_json("I_2", 2, &["bug"], &[]);
        let half = format!(
            r#"{{"data":{{"m0":null,"m1":{{"labelable":{issue}}}}},"errors":[
                {{"type":"NOT_FOUND","path":["m0"],"message":"Could not resolve to a node"}}]}}"#
        );
        let github = scripted(&[
            catalog("LA_old", "U_1"),
            half,
            catalog("LA_new", "U_1"),
            written("labelable"),
        ]);
        github
            .batch_issue_writes(vec![
                BatchIssueMutation::AddLabels(labels("I_1", "bug")),
                BatchIssueMutation::AddLabels(labels("I_2", "bug")),
            ])
            .await
            .unwrap();
        github.add_issue_labels(labels("I_1", "bug")).await.unwrap();
        assert_eq!(asked(&github)[3]["labelIds"], serde_json::json!(["LA_new"]));
    }

    /// A lookup's cost survives the call that fails after it, whether the name is missing, the
    /// write is refused or a later catalog page never comes. Each point is handed out once.
    #[tokio::test]
    async fn what_a_failed_call_spent_on_lookups_is_handed_to_the_budget_once() {
        let unknown = r#"{"data":{"user":null,"rateLimit":{"cost":1}},"errors":[
            {"type":"NOT_FOUND","path":["user"],"message":"Could not resolve to a User"}]}"#
            .to_string();
        let taken = |github: &RealGithub| {
            let usage = github.take_unreported_usage();
            assert_eq!(github.take_unreported_usage(), Usage::NONE);
            usage
        };

        let github = scripted(&[catalog("LA_1", "U_1")]);
        github
            .add_issue_labels(labels("I_1", "ghost"))
            .await
            .unwrap_err();
        assert_eq!(taken(&github), Usage::graphql(1));

        let github = scripted(&[catalog("LA_1", "U_1"), unknown]);
        github
            .add_issue_assignees(assignees("I_1", "ghost"))
            .await
            .unwrap_err();
        assert_eq!(taken(&github), Usage::graphql(2));

        let github = scripted(&[catalog("LA_1", "U_1"), not_found("answer")]);
        github
            .remove_issue_labels(labels("I_1", "bug"))
            .await
            .unwrap_err();
        assert_eq!(taken(&github), Usage::graphql(1));

        // The batch request itself fails (the script ran out).
        let github = scripted(&[catalog("LA_1", "U_1")]);
        github
            .batch_issue_writes(vec![
                BatchIssueMutation::AddLabels(labels("I_1", "bug")),
                BatchIssueMutation::AddLabels(labels("I_2", "bug")),
            ])
            .await
            .unwrap_err();
        assert_eq!(taken(&github), Usage::graphql(1));

        let first_of_two = catalog("LA_1", "U_1").replacen(
            r#""hasNextPage":false,"endCursor":null"#,
            r#""hasNextPage":true,"endCursor":"C1""#,
            1,
        );
        let github = scripted(&[first_of_two]);
        github
            .list_repo_options(RepoRef::new("kuxyy", "pard"))
            .await
            .unwrap_err();
        assert_eq!(taken(&github), Usage::graphql(1));

        // An answered call reports its own cost, and leaves nothing behind.
        let github = scripted(&[catalog("LA_1", "U_1"), written("labelable")]);
        let done = github.add_issue_labels(labels("I_1", "bug")).await.unwrap();
        assert_eq!(done.usage, Usage::graphql(2));
        assert_eq!(taken(&github), Usage::NONE);
    }

    const GAVE_UP: &str = "Something went wrong while executing your query. This may be the \
                           result of a timeout, or it could be a GitHub bug.";

    /// GitHub failing to execute (`data: null`, or its own "Something went wrong") says nothing
    /// about the changes: they are sent again. A request it cannot accept stays refused.
    #[test]
    fn a_server_failure_is_no_answer_and_a_bad_request_is_still_refused() {
        let mutations = vec![
            ResolvedIssueMutation::AddLabels {
                issue_id: "I_1".into(),
                label_ids: vec!["LA_1".into()],
            },
            ResolvedIssueMutation::AddLabels {
                issue_id: "I_2".into(),
                label_ids: vec!["LA_1".into()],
            },
        ];
        let gave_up = format!(r#"{{"message":"{GAVE_UP}"}}"#);
        let limits = r#"{"type":"RESOURCE_LIMITS_EXCEEDED","message":"limits"}"#;
        for body in [
            format!(r#"{{"data":null,"errors":[{gave_up}]}}"#),
            format!(r#"{{"errors":[{gave_up}]}}"#),
            format!(r#"{{"data":null,"errors":[{limits}]}}"#),
        ] {
            let parsed = parse_batch_response(&body, &mutations);
            assert!(
                matches!(parsed, Err(GithubError::NoAnswer(_))),
                "{body}: {parsed:?}"
            );
        }
        for body in [
            r#"{"errors":[{"message":"Variable $v0 was provided invalid value"}]}"#,
            r#"{"data":null,"errors":[{"type":"FORBIDDEN","message":"no access"}]}"#,
            r#"{"data":null,"errors":[{"message":"Variable $v0 was provided invalid value"}]}"#,
            r#"{"data":null}"#,
        ] {
            let parsed = parse_batch_response(body, &mutations);
            assert!(
                matches!(parsed, Err(GithubError::Unexpected(_))),
                "{body}: {parsed:?}"
            );
        }

        // Single-write and lookup parsers also refuse untyped null responses instead of retrying.
        let untyped_null = r#"{"data":null,"errors":[{"message":"Invalid input"}]}"#;
        let repo = RepoRef::new("kuxyy", "pard");
        for err in [
            parse_labelable_mutation(untyped_null, "I_1").err(),
            parse_assignable_mutation(untyped_null, "I_1").err(),
            parse_repo_options_page(untyped_null, &repo).err(),
            parse_user_id(untyped_null, "alice").err(),
            parse_labelable_mutation(r#"{"data":null}"#, "I_1").err(),
        ] {
            assert!(matches!(err, Some(GithubError::Unexpected(_))), "{err:?}");
        }

        // One alias GitHub gave up on, the other applied.
        let issue = sample_issue_json("I_1", 1, &["bug"], &[]);
        for path in ["", r#""path":["m1"],"#] {
            let body = format!(
                r#"{{"data":{{"m0":{{"labelable":{issue}}},"m1":null}},
                    "errors":[{{{path}"message":"{GAVE_UP}"}}]}}"#
            );
            let parsed = parse_batch_response(&body, &mutations).unwrap();
            assert!(parsed.value[0].is_ok());
            assert!(
                matches!(parsed.value[1], Err(GithubError::NoAnswer(_))),
                "{:?}",
                parsed.value[1]
            );
        }

        // A change sent alone, and the lookups before one.
        let body = format!(r#"{{"data":null,"errors":[{gave_up}]}}"#);
        let lost = |error: Option<GithubError>| {
            assert!(matches!(error, Some(GithubError::NoAnswer(_))), "{error:?}");
        };
        let repo = RepoRef::new("kuxyy", "pard");
        lost(parse_labelable_mutation(&body, "I_1").err());
        lost(parse_assignable_mutation(&body, "I_1").err());
        lost(parse_repo_options_page(&body, &repo).err());
        lost(parse_user_id(&body, "alice").err());
    }

    #[tokio::test]
    async fn repo_options_paginates_past_ten_pages_and_stops_on_stalled_cursor() {
        let mut pages = Vec::new();
        for i in 1..=12 {
            let has_next = i < 12;
            let cursor = if has_next {
                format!(r#""L_{i}""#)
            } else {
                "null".to_string()
            };
            let assignees = if i == 1 {
                r#","assignableUsers":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"id":"U_1","login":"alice","avatarUrl":null}]}"#
            } else {
                ""
            };
            pages.push(format!(
                r#"{{"data":{{"repository":{{"labels":{{"pageInfo":{{"hasNextPage":{has_next},"endCursor":{cursor}}},"nodes":[{{"id":"LA_{i}","name":"label-{i:02}","color":"000000"}}]}} {assignees}}},"rateLimit":{{"cost":1}}}}}}"#
            ));
        }
        pages.push(written("labelable"));
        let github = scripted(&pages);

        let repo = RepoRef::new("kuxyy", "pard");
        let opts = github.list_repo_options(repo.clone()).await.unwrap();
        assert_eq!(opts.value.labels.len(), 12);
        assert_eq!(opts.value.labels[11].name, "label-12");
        assert_eq!(opts.usage, Usage::graphql(12));
        assert_eq!(asked(&github).len(), 12);

        // Resolving a label from page 12 uses the cached catalog and succeeds.
        github
            .add_issue_labels(labels("I_1", "label-12"))
            .await
            .unwrap();
        assert_eq!(asked(&github)[12]["labelIds"], serde_json::json!(["LA_12"]));

        // A server repeating the same cursor stops instead of looping forever.
        let stalled = r#"{"data":{"repository":{"labels":{"pageInfo":{"hasNextPage":true,"endCursor":"STUCK"},"nodes":[{"id":"LA_1","name":"bug","color":"d73a4a"}]},"assignableUsers":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]}},"rateLimit":{"cost":1}}}"#.to_string();
        let github = scripted(&[stalled.clone(), stalled]);
        let opts = github.list_repo_options(repo.clone()).await.unwrap();
        assert_eq!(opts.value.labels.len(), 1);
        assert_eq!(asked(&github).len(), 2);

        // A 2-step cursor cycle (A -> B -> A) on either labels or assignableUsers stops cleanly.
        let cycle_a = r#"{"data":{"repository":{"labels":{"pageInfo":{"hasNextPage":true,"endCursor":"L_A"},"nodes":[{"id":"LA_1","name":"bug","color":"d73a4a"}]},"assignableUsers":{"pageInfo":{"hasNextPage":true,"endCursor":"U_A"},"nodes":[{"id":"U_1","login":"alice","avatarUrl":null}]}},"rateLimit":{"cost":1}}}"#.to_string();
        let cycle_b = r#"{"data":{"repository":{"labels":{"pageInfo":{"hasNextPage":true,"endCursor":"L_B"},"nodes":[{"id":"LA_2","name":"feat","color":"000000"}]},"assignableUsers":{"pageInfo":{"hasNextPage":true,"endCursor":"U_B"},"nodes":[{"id":"U_2","login":"bob","avatarUrl":null}]}},"rateLimit":{"cost":1}}}"#.to_string();
        let github = scripted(&[cycle_a.clone(), cycle_b, cycle_a]);
        let opts = github.list_repo_options(repo).await.unwrap();
        assert_eq!(opts.value.labels.len(), 2);
        assert_eq!(opts.value.assignees.len(), 2);
        assert_eq!(asked(&github).len(), 3);
    }
}
