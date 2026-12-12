//! GraphQL queries, mutations, and aliased batches for issue labels, assignees, and repository
//! options (`addLabelsToLabelable`, `removeLabelsFromLabelable`, `addAssigneesToAssignable`,
//! `removeAssigneesFromAssignable`).

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{GqlIssue, ISSUE_FRAGMENT, PageInfo, RateLimitCost, issue_from_gql, parse_graphql};
use crate::github::{GithubError, MUTATION_POINTS, Metered, Usage};
use crate::model::{Assignee, Label, RemoteIssue, RepoIssueOptions, RepoRef};

/// At most this many pages (100 labels and/or 100 assignable users each, up to 1,000 of each)
/// are fetched per repository, matching `AVAILABLE_MAX_PAGES`.
pub(crate) const REPO_OPTIONS_MAX_PAGES: usize = 10;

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
struct AssignableAnswer {
    assignable: Option<GqlIssue>,
}

pub(crate) fn parse_labelable_mutation(
    body: &str,
    what: &str,
) -> Result<Metered<RemoteIssue>, GithubError> {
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
        decls.push(format!("$i{i}: ID!"));
        decls.push(format!("$v{i}: [ID!]!"));
        match mutation {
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
    use super::*;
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
}
