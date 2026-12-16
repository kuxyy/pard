//! Project writes against the real GitHub (milestone 3, slice 5): create a Project, replace a
//! single-select field's options, add a field, link a repository, and the reads that look up a
//! create whose answer was lost. The calls are the ones proven in `scripts/proof/project_setup.rs`
//! and `scripts/proof/project_create.rs` (api-proof.md › Create and adapt Projects). Requests and
//! answers are built and read by pure functions tested offline.

use serde::Deserialize;

use super::{GqlField, GqlRepoName, RateLimitCost, parse_graphql, project_field, repo_ref};
use crate::github::{
    CreatedProject, CreatedProjectQuery, FieldOptions, GithubError, MUTATION_POINTS, Metered,
    NewField, NewFieldKind, OptionInput, ReadmeChange, Usage,
};
use crate::model::{ProjectField, RemoteProject, RepoRef};

/// What the cache keeps of a Project, and its page: title, repositories, workflows and its own
/// fields (`parse_project` keeps only those, as the items read does). Sent with
/// [`FIELD_FRAGMENT`]. The workflows say at once whether GitHub sets the status of added items.
pub(crate) const PROJECT_FRAGMENT: &str = "fragment project on ProjectV2 {
  id title url createdAt readme shortDescription
  repositories(first: 100) { nodes { nameWithOwner } }
  workflows(first: 20) { nodes { id name enabled createdAt updatedAt } }
  fields(first: 100) { nodes { ...field } }
}";

/// A field as the items read keeps it.
pub(crate) const FIELD_FRAGMENT: &str = "fragment field on ProjectV2FieldConfiguration {
  ... on ProjectV2FieldCommon { id databaseId name dataType }
  ... on ProjectV2SingleSelectField { options { id name } }
  ... on ProjectV2IterationField {
    configuration {
      iterations { id title startDate duration }
      completedIterations { id title startDate duration }
    }
  }
}";

/// The ids `createProjectV2` needs: the signed-in user (the owner) and the first repository.
pub(crate) const OWNER_AND_REPO_QUERY: &str = "query($owner: String!, $name: String!) {
  viewer { id }
  repository(owner: $owner, name: $name) { id }
  rateLimit { cost }
}";

pub(crate) const CREATE_PROJECT_MUTATION: &str =
    "mutation($owner: ID!, $title: String!, $repo: ID!) {
  answer: createProjectV2(input: { ownerId: $owner, title: $title, repositoryId: $repo }) {
    projectV2 { ...project }
  }
}";

pub(crate) const SET_OPTIONS_MUTATION: &str =
    "mutation($field: ID!, $options: [ProjectV2SingleSelectFieldOptionInput!]!) {
  answer: updateProjectV2Field(input: { fieldId: $field, singleSelectOptions: $options }) {
    projectV2Field { ...field }
  }
}";

pub(crate) const CREATE_FIELD_MUTATION: &str = "mutation(
  $project: ID!, $type: ProjectV2CustomFieldType!, $name: String!,
  $options: [ProjectV2SingleSelectFieldOptionInput!],
  $iterations: ProjectV2IterationFieldConfigurationInput
) {
  answer: createProjectV2Field(input: {
    projectId: $project, dataType: $type, name: $name,
    singleSelectOptions: $options, iterationConfiguration: $iterations
  }) { projectV2Field { ...field } }
}";

pub(crate) const SET_README_MUTATION: &str = "mutation($project: ID!, $readme: String!) {
  answer: updateProjectV2(input: { projectId: $project, readme: $readme }) {
    projectV2 { readme }
  }
}";

pub(crate) const LINK_MUTATION: &str = "mutation($project: ID!, $repo: ID!) {
  answer: linkProjectV2ToRepository(input: { projectId: $project, repositoryId: $repo }) {
    repository { nameWithOwner }
  }
}";

/// The viewer's newest Projects: a lost create is among them (a user creates few Projects).
pub(crate) const NEWEST_PROJECTS_QUERY: &str = "query {
  viewer { projectsV2(first: 20, orderBy: { field: CREATED_AT, direction: DESC }) {
    nodes { ...project }
  } }
  rateLimit { cost }
}";

pub(crate) const READ_PROJECT_QUERY: &str = "query($id: ID!) {
  node(id: $id) { ... on ProjectV2 { ...project } }
  rateLimit { cost }
}";

fn with_project(query: &str) -> String {
    format!("{query}\n{PROJECT_FRAGMENT}\n{FIELD_FRAGMENT}")
}

/// For the mutations that answer one field.
fn with_field(query: &str) -> String {
    format!("{query}\n{FIELD_FRAGMENT}")
}

fn option_json(option: &OptionInput) -> serde_json::Value {
    let mut json = serde_json::json!({
        "name": option.name,
        "color": option.color,
        "description": option.description,
    });
    if let Some(id) = &option.id {
        json["id"] = serde_json::Value::String(id.clone());
    }
    json
}

pub(crate) fn create_project_request(
    owner_id: &str,
    repo_id: &str,
    title: &str,
) -> (String, serde_json::Value) {
    (
        with_project(CREATE_PROJECT_MUTATION),
        serde_json::json!({ "owner": owner_id, "title": title, "repo": repo_id }),
    )
}

/// `updateProjectV2Field` with every option of `change`, those with an id sent with it.
pub(crate) fn set_options_request(change: &FieldOptions) -> (String, serde_json::Value) {
    let options: Vec<serde_json::Value> = change.options.iter().map(option_json).collect();
    (
        with_field(SET_OPTIONS_MUTATION),
        serde_json::json!({ "field": change.field_id, "options": options }),
    )
}

pub(crate) fn set_readme_request(change: &ReadmeChange) -> (String, serde_json::Value) {
    (
        SET_README_MUTATION.to_string(),
        serde_json::json!({ "project": change.project_id, "readme": change.readme }),
    )
}

/// The readme `updateProjectV2` answered: empty when GitHub now holds none.
pub(crate) fn parse_set_readme(
    body: &str,
    project_id: &str,
) -> Result<Metered<String>, GithubError> {
    #[derive(Deserialize)]
    struct Data {
        answer: Option<Answer>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        project_v2: Option<Project>,
    }
    #[derive(Deserialize)]
    struct Project {
        readme: Option<String>,
    }
    let data: Data = parse_graphql(body, project_id)?;
    let project = data
        .answer
        .and_then(|a| a.project_v2)
        .ok_or_else(|| GithubError::Unexpected(format!("{project_id} came back empty")))?;
    Ok(Metered {
        value: project.readme.unwrap_or_default(),
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

pub(crate) fn create_field_request(new: &NewField) -> (String, serde_json::Value) {
    let mut variables = serde_json::json!({
        "project": new.project_id,
        "name": new.name,
        "options": null,
        "iterations": null,
    });
    variables["type"] = match &new.kind {
        NewFieldKind::SingleSelect(options) => {
            variables["options"] = options.iter().map(option_json).collect();
            "SINGLE_SELECT".into()
        }
        NewFieldKind::Iteration {
            start_date,
            duration,
            titles,
        } => {
            let mut start = start_date.clone();
            let mut iterations = Vec::new();
            for title in titles {
                iterations.push(serde_json::json!({
                    "title": title, "startDate": start, "duration": duration,
                }));
                start = crate::clock::add_days(&start, *duration).unwrap_or_default();
            }
            variables["iterations"] = serde_json::json!({
                "startDate": start_date, "duration": duration, "iterations": iterations,
            });
            "ITERATION".into()
        }
        NewFieldKind::Number => "NUMBER".into(),
    };
    (with_field(CREATE_FIELD_MUTATION), variables)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GqlProject {
    id: String,
    title: String,
    url: String,
    created_at: String,
    repositories: GqlRepositories,
    #[serde(default)]
    workflows: Option<super::ProjectWorkflows>,
    fields: GqlFields,
    #[serde(default)]
    readme: Option<String>,
    #[serde(default)]
    short_description: Option<String>,
}

#[derive(Deserialize)]
struct GqlRepositories {
    nodes: Vec<Option<GqlRepoName>>,
}

#[derive(Deserialize)]
struct GqlFields {
    nodes: Vec<GqlField>,
}

fn created_project(project: GqlProject) -> CreatedProject {
    CreatedProject {
        project: RemoteProject {
            id: project.id,
            title: project.title,
            fields: project
                .fields
                .nodes
                .into_iter()
                .filter_map(project_field)
                .collect(),
            repositories: project
                .repositories
                .nodes
                .into_iter()
                .flatten()
                .filter_map(|r| repo_ref(&r.name_with_owner))
                .collect(),
            workflows: super::workflows(project.workflows),
            url: project.url.clone(),
            readme: super::text_or_none(project.readme),
            short_description: super::text_or_none(project.short_description),
            // Not asked here: the newest-Projects lookup would pay 20 Projects times 20 views.
            // The first items read of the Project brings them with its layout.
            views: vec![],
        },
        url: project.url,
    }
}

/// The owner's and the repository's ids, for `createProjectV2`.
pub(crate) fn parse_owner_and_repo(
    body: &str,
    repo: &RepoRef,
) -> Result<Metered<(String, String)>, GithubError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Data {
        viewer: Id,
        repository: Option<Id>,
        rate_limit: RateLimitCost,
    }
    #[derive(Deserialize)]
    struct Id {
        id: String,
    }
    let data: Data = parse_graphql(body, &repo.full_name())?;
    let repo_id = data
        .repository
        .ok_or_else(|| GithubError::NotFound(repo.full_name()))?
        .id;
    Ok(Metered {
        value: (data.viewer.id, repo_id),
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

pub(crate) fn parse_created_project(
    body: &str,
    title: &str,
) -> Result<Metered<CreatedProject>, GithubError> {
    #[derive(Deserialize)]
    struct Data {
        answer: Option<Answer>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        project_v2: Option<GqlProject>,
    }
    let data: Data = parse_graphql(body, title)?;
    let project = data
        .answer
        .and_then(|a| a.project_v2)
        .ok_or_else(|| GithubError::Unexpected(format!("the Project {title} came back empty")))?;
    Ok(Metered {
        value: created_project(project),
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

/// The field `updateProjectV2Field` or `createProjectV2Field` answered.
pub(crate) fn parse_field(body: &str, what: &str) -> Result<Metered<ProjectField>, GithubError> {
    #[derive(Deserialize)]
    struct Data {
        answer: Option<Answer>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        project_v2_field: Option<GqlField>,
    }
    let data: Data = parse_graphql(body, what)?;
    let field = data
        .answer
        .and_then(|a| a.project_v2_field)
        .and_then(project_field)
        .ok_or_else(|| GithubError::Unexpected(format!("the field {what} came back empty")))?;
    Ok(Metered {
        value: field,
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

pub(crate) fn parse_link(body: &str, repo: &RepoRef) -> Result<Metered<RepoRef>, GithubError> {
    #[derive(Deserialize)]
    struct Data {
        answer: Option<Answer>,
    }
    #[derive(Deserialize)]
    struct Answer {
        repository: Option<GqlRepoName>,
    }
    let data: Data = parse_graphql(body, &repo.full_name())?;
    let linked = data
        .answer
        .and_then(|a| a.repository)
        .and_then(|r| repo_ref(&r.name_with_owner))
        .ok_or_else(|| GithubError::Unexpected(format!("{} came back empty", repo.full_name())))?;
    Ok(Metered {
        value: linked,
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

/// Among the viewer's newest Projects, the one with exactly `query.title` created at or after
/// `query.created_since` (both GitHub's ISO text, so text order is time order).
pub(crate) fn parse_newest_projects(
    body: &str,
    query: &CreatedProjectQuery,
) -> Result<Metered<Option<CreatedProject>>, GithubError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Data {
        viewer: Viewer,
        rate_limit: RateLimitCost,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Viewer {
        projects_v2: Nodes,
    }
    #[derive(Deserialize)]
    struct Nodes {
        nodes: Vec<Option<GqlProject>>,
    }
    let data: Data = parse_graphql(body, &query.title)?;
    let found = data
        .viewer
        .projects_v2
        .nodes
        .into_iter()
        .flatten()
        .find(|p| p.title == query.title && p.created_at.as_str() >= query.created_since.as_str())
        .map(created_project);
    Ok(Metered {
        value: found,
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

/// A Project by id; `None` when GitHub has no such Project.
pub(crate) fn parse_read_project(
    body: &str,
    project_id: &str,
) -> Result<Metered<Option<RemoteProject>>, GithubError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Data {
        node: Option<GqlProject>,
        rate_limit: RateLimitCost,
    }
    let data: Data = match parse_graphql(body, project_id) {
        Err(GithubError::NotFound(_)) => {
            return Ok(Metered {
                value: None,
                usage: Usage::graphql(1),
            });
        }
        other => other?,
    };
    Ok(Metered {
        value: data.node.map(|p| created_project(p).project),
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProjectFieldType;

    fn option(id: Option<&str>, name: &str) -> OptionInput {
        OptionInput {
            id: id.map(str::to_string),
            name: name.into(),
            color: "GRAY".into(),
            description: String::new(),
        }
    }

    #[test]
    fn a_kept_option_is_sent_with_its_id_and_a_new_one_without() {
        let (query, variables) = set_options_request(&FieldOptions {
            project_id: "PVT_1".into(),
            field_id: "F_1".into(),
            options: vec![option(Some("o1"), "Todo"), option(None, "Backlog")],
        });
        assert!(query.contains("updateProjectV2Field"));
        assert!(query.contains("fragment field on ProjectV2FieldConfiguration"));
        assert!(
            !query.contains("fragment project"),
            "only the fragment used"
        );
        assert_eq!(
            variables["options"],
            serde_json::json!([
                { "id": "o1", "name": "Todo", "color": "GRAY", "description": "" },
                { "name": "Backlog", "color": "GRAY", "description": "" },
            ])
        );
    }

    #[test]
    fn an_iteration_field_asks_for_cycles_back_to_back() {
        let (_, variables) = create_field_request(&NewField {
            project_id: "PVT_1".into(),
            name: "Cycle".into(),
            kind: NewFieldKind::Iteration {
                start_date: "2026-12-07".into(),
                duration: 14,
                titles: vec!["Cycle 1".into(), "Cycle 2".into(), "Cycle 3".into()],
            },
        });
        assert_eq!(variables["type"], "ITERATION");
        assert_eq!(variables["options"], serde_json::Value::Null);
        assert_eq!(
            variables["iterations"]["iterations"],
            serde_json::json!([
                { "title": "Cycle 1", "startDate": "2026-12-07", "duration": 14 },
                { "title": "Cycle 2", "startDate": "2026-12-21", "duration": 14 },
                { "title": "Cycle 3", "startDate": "2027-01-04", "duration": 14 },
            ])
        );
    }

    const PROJECT: &str = r#"{
      "id": "PVT_1", "title": "pard", "url": "https://github.com/users/kuxyy/projects/7",
      "createdAt": "2026-12-11T23:00:00Z",
      "repositories": { "nodes": [ { "nameWithOwner": "kuxyy/pard" } ] },
      "workflows": { "nodes": [
        { "id": "PWF_1", "name": "Item added to project", "enabled": true,
          "createdAt": "2026-12-11T23:00:00Z", "updatedAt": "2026-12-11T23:00:00Z" }
      ] },
      "fields": { "nodes": [
        { "id": "F_t", "databaseId": 1, "name": "Title", "dataType": "TITLE" },
        { "id": "F_s", "databaseId": 2, "name": "Status", "dataType": "SINGLE_SELECT",
          "options": [ { "id": "o1", "name": "Todo" }, { "id": "o2", "name": "In Progress" } ] }
      ] }
    }"#;

    #[test]
    fn a_created_project_keeps_its_own_fields_repositories_and_url() {
        let body = format!(r#"{{ "data": {{ "answer": {{ "projectV2": {PROJECT} }} }} }}"#);
        let created = parse_created_project(&body, "pard").unwrap();
        assert_eq!(created.usage, Usage::graphql(MUTATION_POINTS));
        let CreatedProject { project, url } = created.value;
        assert_eq!(url, "https://github.com/users/kuxyy/projects/7");
        assert_eq!(
            project.url, url,
            "kept with the Project, for its Workflows link"
        );
        assert_eq!(project.id, "PVT_1");
        assert_eq!(project.repositories, vec![RepoRef::new("kuxyy", "pard")]);
        assert_eq!(
            project.fields.len(),
            1,
            "the issue's own fields are left out"
        );
        assert_eq!(project.fields[0].data_type, ProjectFieldType::SingleSelect);
        assert_eq!(project.fields[0].options[1].name, "In Progress");
    }

    /// Review finding 8: a new Project's answer carries its workflows, so whether GitHub sets the
    /// status of added items is known from the create, not only from the first items read.
    #[test]
    fn a_created_project_carries_its_workflows() {
        assert!(PROJECT_FRAGMENT.contains("workflows(first: 20) { nodes { id name enabled"));
        let body = format!(r#"{{ "data": {{ "answer": {{ "projectV2": {PROJECT} }} }} }}"#);
        let project = parse_created_project(&body, "pard").unwrap().value.project;
        assert!(
            project
                .enabled_workflow(crate::model::ITEM_ADDED_WORKFLOW)
                .is_some(),
            "{:?}",
            project.workflows
        );
    }

    #[test]
    fn the_lookup_takes_only_the_exact_title_created_since_the_send() {
        let body = format!(
            r#"{{ "data": {{ "viewer": {{ "projectsV2": {{ "nodes": [ {PROJECT} ] }} }},
                 "rateLimit": {{ "cost": 1 }} }} }}"#
        );
        let query = |title: &str, since: &str| CreatedProjectQuery {
            title: title.into(),
            created_since: since.into(),
        };
        let found = parse_newest_projects(&body, &query("pard", "2026-12-11T22:59:00Z")).unwrap();
        assert_eq!(found.value.map(|c| c.project.id).as_deref(), Some("PVT_1"));
        assert_eq!(found.usage, Usage::graphql(1));
        let other = parse_newest_projects(&body, &query("pard 2", "2026-12-11T22:59:00Z")).unwrap();
        assert_eq!(other.value, None);
        let older = parse_newest_projects(&body, &query("pard", "2026-12-11T23:00:01Z")).unwrap();
        assert_eq!(older.value, None, "created before the send");
    }

    #[test]
    fn a_field_answer_reads_like_the_items_read() {
        let body = r#"{ "data": { "answer": { "projectV2Field": {
          "id": "F_p", "databaseId": 3, "name": "Priority", "dataType": "SINGLE_SELECT",
          "options": [ { "id": "u", "name": "Urgent" } ] } } } }"#;
        let field = parse_field(body, "Priority").unwrap().value;
        assert_eq!(field.id, "F_p");
        assert_eq!(field.options[0].id, "u");
    }

    #[test]
    fn a_missing_project_reads_as_none() {
        let body = r#"{ "data": { "node": null, "rateLimit": { "cost": 1 } } }"#;
        assert_eq!(parse_read_project(body, "PVT_x").unwrap().value, None);
    }

    #[test]
    fn a_refusal_comes_back_as_an_error() {
        let body = r#"{ "data": { "answer": null },
                        "errors": [ { "message": "Name has already been taken" } ] }"#;
        assert_eq!(
            parse_field(body, "Priority").unwrap_err(),
            GithubError::Unexpected("Name has already been taken".into())
        );
    }

    #[test]
    fn a_link_answers_the_repository() {
        let body =
            r#"{ "data": { "answer": { "repository": { "nameWithOwner": "kuxyy/web" } } } }"#;
        let repo = RepoRef::new("kuxyy", "web");
        assert_eq!(parse_link(body, &repo).unwrap().value, repo);
    }
}
