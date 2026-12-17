//! Reading a GitHub Project for the planning copy on the real adapter (ADR-0012): the Projects
//! the token can read, and a Project's fields and items with their values, page by page.
//!
//! One path tells a token without the Projects scope: the `X-OAuth-Scopes` header, which comes
//! with the answer before its body is read. GitHub also answers `INSUFFICIENT_SCOPES` inside the
//! body of such a query, but the header is seen first, so only the header is used.

use reqwest::header::HeaderMap;
use serde::Deserialize;

use super::{PageInfo, RateLimitCost, header_text, parse_graphql};
use crate::github::{
    CopyAnswer, CopyHead, CopyItem, CopyItemKind, CopyPage, CopyValue, CopyableProject,
    CopyableProjects, GithubError, Metered, Usage,
};
use crate::model::RepoRef;
use crate::planning_copy::{FieldIteration, FieldOption, ProjectField, ProjectFieldType};

/// The user's Projects and their organizations'.
pub(super) const COPYABLE_QUERY: &str = "query {
  viewer {
    login
    projectsV2(first: 50) { nodes { id title closed url } }
    organizations(first: 20) { nodes { login projectsV2(first: 20) {
      nodes { id title closed url }
    } } }
  }
  rateLimit { cost }
}";

/// One page of a Project's items with the values of its single-select, iteration and number
/// fields. The Project's own fields come with the first page only.
pub(super) const COPY_PAGE_QUERY: &str = "query($id: ID!, $after: String, $first_page: Boolean!) {
  node(id: $id) {
    ... on ProjectV2 {
      id
      title
      fields(first: 50) @include(if: $first_page) { nodes {
        ... on ProjectV2FieldCommon { id name dataType }
        ... on ProjectV2SingleSelectField { options { id name } }
        ... on ProjectV2IterationField { configuration {
          iterations { id title startDate duration }
          completedIterations { id title startDate duration }
        } }
      } }
      items(first: 100, after: $after) {
        pageInfo { hasNextPage endCursor }
        nodes {
          isArchived
          content {
            __typename
            ... on Issue { id number repository { nameWithOwner } }
          }
          fieldValues(first: 50) { nodes {
            __typename
            ... on ProjectV2ItemFieldSingleSelectValue {
              optionId field { ... on ProjectV2FieldCommon { id } }
            }
            ... on ProjectV2ItemFieldIterationValue {
              title field { ... on ProjectV2FieldCommon { id } }
            }
            ... on ProjectV2ItemFieldNumberValue {
              number field { ... on ProjectV2FieldCommon { id } }
            }
          } }
        }
      }
    }
  }
  rateLimit { cost }
}";

/// What a token without `project` and `read:project` is told: whether the answer's
/// `X-OAuth-Scopes` header lists neither. A token whose header is missing (a fine-grained one)
/// is not judged: its answer decides.
pub(super) fn lacks_project_scope(headers: &HeaderMap) -> bool {
    header_text(headers, "x-oauth-scopes").is_some_and(|scopes| {
        !scopes
            .split(',')
            .map(str::trim)
            .any(|s| s == "project" || s == "read:project")
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CopyableData {
    viewer: CopyableViewer,
    rate_limit: RateLimitCost,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CopyableViewer {
    login: String,
    projects_v2: Option<SummaryNodes>,
    organizations: Option<OrgNodes>,
}

#[derive(Deserialize)]
struct OrgNodes {
    nodes: Vec<Option<OrgSummary>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OrgSummary {
    login: String,
    projects_v2: SummaryNodes,
}

#[derive(Deserialize)]
struct SummaryNodes {
    nodes: Vec<Option<Summary>>,
}

#[derive(Deserialize)]
struct Summary {
    id: String,
    title: String,
    closed: bool,
    url: String,
}

pub(crate) fn parse_copyable(body: &str) -> Result<Metered<CopyableProjects>, GithubError> {
    let data: CopyableData = parse_graphql(body, "the viewer")?;
    let owned = |owner: &str, nodes: SummaryNodes| -> Vec<CopyableProject> {
        nodes
            .nodes
            .into_iter()
            .flatten()
            .map(|p| CopyableProject {
                id: p.id,
                title: p.title,
                owner: owner.to_string(),
                url: p.url,
                closed: p.closed,
            })
            .collect()
    };
    let mut projects = data
        .viewer
        .projects_v2
        .map(|nodes| owned(&data.viewer.login, nodes))
        .unwrap_or_default();
    for org in data
        .viewer
        .organizations
        .map(|o| o.nodes)
        .unwrap_or_default()
        .into_iter()
        .flatten()
    {
        projects.extend(owned(&org.login, org.projects_v2));
    }
    Ok(Metered {
        value: CopyableProjects::Found(projects),
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageData {
    node: Option<ProjectNode>,
    rate_limit: RateLimitCost,
}

#[derive(Deserialize)]
struct ProjectNode {
    id: String,
    title: String,
    fields: Option<FieldNodes>,
    items: Items,
}

#[derive(Deserialize)]
struct FieldNodes {
    nodes: Vec<FieldNode>,
}

/// A field as the query asks for it: the common part, and what a single-select or an iteration
/// field adds. A field of another kind (a title, labels) has a data type this adapter skips.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FieldNode {
    id: Option<String>,
    name: Option<String>,
    data_type: Option<String>,
    options: Option<Vec<FieldOption>>,
    configuration: Option<IterationConfig>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IterationConfig {
    iterations: Vec<IterationNode>,
    completed_iterations: Vec<IterationNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IterationNode {
    id: String,
    title: String,
    start_date: String,
    duration: u32,
}

#[derive(Deserialize)]
struct Items {
    #[serde(rename = "pageInfo")]
    page_info: PageInfo,
    nodes: Vec<Option<ItemNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemNode {
    is_archived: bool,
    content: Option<ContentNode>,
    field_values: ValueNodes,
}

#[derive(Deserialize)]
struct ContentNode {
    #[serde(rename = "__typename")]
    typename: String,
    id: Option<String>,
    number: Option<u64>,
    repository: Option<RepoName>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoName {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct ValueNodes {
    nodes: Vec<Option<ValueNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ValueNode {
    #[serde(rename = "__typename")]
    typename: String,
    option_id: Option<String>,
    title: Option<String>,
    number: Option<f64>,
    field: Option<FieldId>,
}

#[derive(Deserialize)]
struct FieldId {
    id: Option<String>,
}

fn field_of(node: FieldNode) -> Option<ProjectField> {
    let data_type = match node.data_type.as_deref()? {
        "SINGLE_SELECT" => ProjectFieldType::SingleSelect,
        "ITERATION" => ProjectFieldType::Iteration,
        "NUMBER" => ProjectFieldType::Number,
        "TEXT" => ProjectFieldType::Text,
        "DATE" => ProjectFieldType::Date,
        _ => return None,
    };
    let iterations = |c: IterationConfig| -> Vec<FieldIteration> {
        c.iterations
            .into_iter()
            .chain(c.completed_iterations)
            .map(|i| FieldIteration {
                id: i.id,
                title: i.title,
                start_date: i.start_date,
                duration: i.duration,
            })
            .collect()
    };
    Some(ProjectField {
        id: node.id?,
        name: node.name?,
        data_type,
        options: node.options.unwrap_or_default(),
        iterations: node.configuration.map(iterations).unwrap_or_default(),
    })
}

fn item_of(node: ItemNode) -> CopyItem {
    let kind = match node.content {
        Some(ContentNode {
            typename,
            id: Some(node_id),
            number: Some(number),
            repository: Some(repository),
        }) if typename == "Issue" => repository.name_with_owner.split_once('/').map_or(
            CopyItemKind::Draft,
            |(owner, name)| CopyItemKind::Issue {
                node_id,
                repo: RepoRef::new(owner, name),
                number,
            },
        ),
        Some(ContentNode { typename, .. }) if typename == "PullRequest" => {
            CopyItemKind::PullRequest
        }
        // A draft, or content the token cannot see.
        _ => CopyItemKind::Draft,
    };
    let values = node
        .field_values
        .nodes
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let field = v.field?.id?;
            let value = match v.typename.as_str() {
                "ProjectV2ItemFieldSingleSelectValue" => CopyValue::Option(v.option_id?),
                "ProjectV2ItemFieldIterationValue" => CopyValue::Iteration(v.title?),
                "ProjectV2ItemFieldNumberValue" => CopyValue::Number(v.number?),
                _ => return None,
            };
            Some((field, value))
        })
        .collect();
    CopyItem {
        kind,
        archived: node.is_archived,
        values,
    }
}

pub(crate) fn parse_copy_page(
    body: &str,
    project_id: &str,
) -> Result<Metered<CopyPage>, GithubError> {
    let data: PageData = parse_graphql(body, project_id)?;
    let node = data
        .node
        .ok_or_else(|| GithubError::NotFound(project_id.to_string()))?;
    let head = node.fields.map(|fields| CopyHead {
        id: node.id,
        title: node.title,
        fields: fields.nodes.into_iter().filter_map(field_of).collect(),
    });
    let items = node.items;
    Ok(Metered {
        value: CopyPage {
            head,
            items: items.nodes.into_iter().flatten().map(item_of).collect(),
            end_cursor: items
                .page_info
                .end_cursor
                .filter(|_| items.page_info.has_next_page),
        },
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

/// What the user's Projects answer says, with the token's scopes first.
fn copyable_of(answer: &super::Answer) -> Result<Metered<CopyableProjects>, GithubError> {
    if lacks_project_scope(&answer.headers) {
        return Ok(Metered {
            value: CopyableProjects::NeedsPermission,
            usage: Usage::graphql(1),
        });
    }
    super::read_graphql(answer, "the viewer", parse_copyable)
}

/// What a page of a Project answers, with the token's scopes first.
fn page_of(answer: &super::Answer, project_id: &str) -> Result<Metered<CopyAnswer>, GithubError> {
    if lacks_project_scope(&answer.headers) {
        return Ok(Metered {
            value: CopyAnswer::NeedsPermission,
            usage: Usage::graphql(1),
        });
    }
    let page = super::read_graphql(answer, project_id, |body| parse_copy_page(body, project_id))?;
    Ok(Metered {
        value: CopyAnswer::Page(page.value),
        usage: page.usage,
    })
}

impl super::RealGithub {
    pub(super) async fn copyable_projects(&self) -> Result<Metered<CopyableProjects>, GithubError> {
        let answer = self.graphql(COPYABLE_QUERY, serde_json::json!({})).await?;
        copyable_of(&answer)
    }

    pub(super) async fn copy_page(
        &self,
        query: crate::github::CopyQuery,
    ) -> Result<Metered<CopyAnswer>, GithubError> {
        let variables = serde_json::json!({
            "id": query.project_id,
            "after": query.after,
            "first_page": query.after.is_none(),
        });
        let answer = self.graphql(COPY_PAGE_QUERY, variables).await?;
        page_of(&answer, &query.project_id)
    }
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;
    use reqwest::header::HeaderMap;

    use super::super::{Answer, RealGithub, Script};
    use super::*;
    use crate::github::{COPY_ITEMS_PER_PAGE, CopyQuery, Github};

    fn answer(scopes: Option<&str>, body: &str) -> Answer {
        let mut headers = HeaderMap::new();
        if let Some(scopes) = scopes {
            headers.insert("x-oauth-scopes", scopes.parse().unwrap());
        }
        Answer {
            status: StatusCode::OK,
            headers,
            body: body.into(),
        }
    }

    #[test]
    fn a_token_has_the_projects_scope_with_project_or_read_project() {
        let lacks = |scopes| lacks_project_scope(&answer(scopes, "").headers);
        assert!(lacks(Some("repo, read:org")));
        assert!(lacks(Some("")));
        assert!(!lacks(Some("repo, project")));
        assert!(!lacks(Some("repo,read:project")));
        assert!(
            !lacks(Some("repo, write:project_x, project")),
            "only whole names count"
        );
        assert!(lacks(Some("repo, write:project_x")));
        assert!(!lacks(None), "no header: the answer decides");
    }

    const COPYABLE: &str = r#"{"data":{"viewer":{"login":"octo",
      "projectsV2":{"nodes":[{"id":"PVT_1","title":"Mine","closed":false,"url":"https://github.com/users/octo/projects/1"},null]},
      "organizations":{"nodes":[{"login":"acme","projectsV2":{"nodes":[
        {"id":"PVT_2","title":"Roadmap","closed":true,"url":"https://github.com/orgs/acme/projects/2"}]}},null]}},
      "rateLimit":{"cost":1}}}"#;

    #[test]
    fn the_projects_of_the_user_and_their_organizations_are_listed_with_their_owner() {
        let read = copyable_of(&answer(Some("repo, project"), COPYABLE)).unwrap();
        assert_eq!(read.usage, Usage::graphql(1));
        let owners: Vec<(String, String, bool)> = match &read.value {
            CopyableProjects::Found(found) => found
                .iter()
                .map(|p| (p.id.clone(), p.owner.clone(), p.closed))
                .collect(),
            CopyableProjects::NeedsPermission => Vec::new(),
        };
        assert_eq!(
            owners,
            [
                ("PVT_1".to_string(), "octo".to_string(), false),
                ("PVT_2".to_string(), "acme".to_string(), true)
            ]
        );
        assert!(
            matches!(&read.value, CopyableProjects::Found(f) if f[1].url == "https://github.com/orgs/acme/projects/2")
        );
    }

    #[test]
    fn a_token_without_the_scope_is_told_to_ask_before_its_body_is_read() {
        let denied =
            r#"{"data":null,"errors":[{"type":"INSUFFICIENT_SCOPES","message":"scopes"}]}"#;
        let read = copyable_of(&answer(Some("repo"), denied)).unwrap();
        assert_eq!(read.value, CopyableProjects::NeedsPermission);
        let page = page_of(&answer(Some("repo"), denied), "PVT_1").unwrap();
        assert_eq!(page.value, CopyAnswer::NeedsPermission);
    }

    const FIRST_PAGE: &str = r#"{"data":{"node":{"id":"PVT_1","title":"Roadmap",
      "fields":{"nodes":[
        {"id":"PVTSSF_s","name":"Status","dataType":"SINGLE_SELECT","options":[{"id":"o1","name":"Todo"},{"id":"o2","name":"Done"}]},
        {"id":"PVTIF_i","name":"Sprint","dataType":"ITERATION","configuration":{
          "iterations":[{"id":"it1","title":"Sprint 1","startDate":"2026-12-07","duration":14}],
          "completedIterations":[{"id":"it0","title":"Sprint 0","startDate":"2026-11-23","duration":14}]}},
        {"id":"PVTF_n","name":"Estimate","dataType":"NUMBER"},
        {"id":"PVTF_t","name":"Notes","dataType":"TEXT"},
        {"id":"PVTF_d","name":"Due","dataType":"DATE"},
        {"id":"PVTF_title","name":"Title","dataType":"TITLE"},
        {"id":"PVTF_x"}]},
      "items":{"pageInfo":{"hasNextPage":true,"endCursor":"c1"},"nodes":[
        {"isArchived":false,"content":{"__typename":"Issue","id":"I_1","number":7,"repository":{"nameWithOwner":"acme/app"}},
         "fieldValues":{"nodes":[
           {"__typename":"ProjectV2ItemFieldSingleSelectValue","optionId":"o1","field":{"id":"PVTSSF_s"}},
           {"__typename":"ProjectV2ItemFieldIterationValue","title":"Sprint 1","field":{"id":"PVTIF_i"}},
           {"__typename":"ProjectV2ItemFieldNumberValue","number":3.0,"field":{"id":"PVTF_n"}},
           {"__typename":"ProjectV2ItemFieldTextValue","field":{"id":"PVTF_t"}},{"__typename":"ProjectV2ItemFieldTextValue"},
           {"__typename":"ProjectV2ItemFieldSingleSelectValue","optionId":"o9","field":{}},
           null]}},
        {"isArchived":true,"content":{"__typename":"PullRequest"},"fieldValues":{"nodes":[]}},
        {"isArchived":false,"content":{"__typename":"DraftIssue"},"fieldValues":{"nodes":[]}},
        {"isArchived":false,"content":null,"fieldValues":{"nodes":[]}},
        {"isArchived":false,"content":{"__typename":"Issue","id":"I_2","number":8,"repository":{"nameWithOwner":"broken"}},"fieldValues":{"nodes":[]}},
        null]}},
      "rateLimit":{"cost":2}}}"#;

    #[test]
    fn the_first_page_names_the_project_its_fields_and_what_each_item_is() {
        let page = parse_copy_page(FIRST_PAGE, "PVT_1").unwrap();
        assert_eq!(page.usage, Usage::graphql(2));
        let page = page.value;
        assert_eq!(page.end_cursor.as_deref(), Some("c1"));
        let head = page.head.unwrap();
        assert_eq!(head.title, "Roadmap");
        let kinds: Vec<(&str, ProjectFieldType)> = head
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.data_type))
            .collect();
        assert_eq!(
            kinds,
            [
                ("Status", ProjectFieldType::SingleSelect),
                ("Sprint", ProjectFieldType::Iteration),
                ("Estimate", ProjectFieldType::Number),
                ("Notes", ProjectFieldType::Text),
                ("Due", ProjectFieldType::Date),
            ],
            "title and the like belong to the issue and are left out"
        );
        assert_eq!(head.fields[0].options.len(), 2);
        assert_eq!(
            head.fields[1]
                .iterations
                .iter()
                .map(|i| i.title.as_str())
                .collect::<Vec<_>>(),
            ["Sprint 1", "Sprint 0"]
        );
        assert_eq!(page.items.len(), 5);
        assert_eq!(
            page.items[0].kind,
            CopyItemKind::Issue {
                node_id: "I_1".into(),
                repo: RepoRef::new("acme", "app"),
                number: 7
            }
        );
        assert_eq!(
            page.items[0].values,
            [
                ("PVTSSF_s".to_string(), CopyValue::Option("o1".into())),
                (
                    "PVTIF_i".to_string(),
                    CopyValue::Iteration("Sprint 1".into())
                ),
                ("PVTF_n".to_string(), CopyValue::Number(3.0)),
            ],
            "a text value, one with no field and a null are not kept"
        );
        assert!(!page.items[0].archived);
        assert_eq!(page.items[1].kind, CopyItemKind::PullRequest);
        assert!(page.items[1].archived, "ProjectV2Item.isArchived");
        assert_eq!(page.items[2].kind, CopyItemKind::Draft);
        assert_eq!(
            page.items[3].kind,
            CopyItemKind::Draft,
            "content the token cannot see"
        );
        assert_eq!(
            page.items[4].kind,
            CopyItemKind::Draft,
            "a repository that is not owner/name"
        );
    }

    #[test]
    fn a_later_page_has_no_fields_and_the_last_has_no_cursor() {
        let body = r#"{"data":{"node":{"id":"PVT_1","title":"Roadmap",
          "items":{"pageInfo":{"hasNextPage":false,"endCursor":"c9"},"nodes":[]}},
          "rateLimit":{"cost":1}}}"#;
        let page = parse_copy_page(body, "PVT_1").unwrap().value;
        assert!(page.head.is_none());
        assert_eq!(page.end_cursor, None, "no next page, whatever the cursor");
        assert!(page.items.is_empty());
    }

    #[test]
    fn a_project_that_is_not_there_is_not_found() {
        let body = r#"{"data":{"node":null,"rateLimit":{"cost":1}}}"#;
        let error = parse_copy_page(body, "PVT_gone").unwrap_err();
        assert_eq!(error, GithubError::NotFound("PVT_gone".into()));
    }

    #[tokio::test]
    async fn a_read_asks_for_the_fields_on_the_first_page_only_and_costs_what_github_says() {
        let github = RealGithub::new("test".into());
        let later = r#"{"data":{"node":{"id":"PVT_1","title":"Roadmap",
          "items":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]}},
          "rateLimit":{"cost":1}}}"#;
        *github.script.lock().unwrap() = Some(Script {
            answers: [
                FIRST_PAGE.to_string(),
                later.to_string(),
                COPYABLE.to_string(),
            ]
            .into_iter()
            .collect(),
            asked: Vec::new(),
        });

        let first = github
            .read_project_for_copy(CopyQuery {
                project_id: "PVT_1".into(),
                after: None,
            })
            .await
            .unwrap();
        let second = github
            .read_project_for_copy(CopyQuery {
                project_id: "PVT_1".into(),
                after: Some("c1".into()),
            })
            .await
            .unwrap();
        let listed = github.list_copyable_projects().await.unwrap();

        assert_eq!(first.usage, Usage::graphql(2));
        assert_eq!(second.usage, Usage::graphql(1));
        assert_eq!(listed.usage, Usage::graphql(1));
        let asked = github
            .script
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .asked
            .clone();
        assert_eq!(
            asked,
            [
                serde_json::json!({ "id": "PVT_1", "after": null, "first_page": true }),
                serde_json::json!({ "id": "PVT_1", "after": "c1", "first_page": false }),
                serde_json::json!({}),
            ]
        );
    }

    #[test]
    fn the_queries_ask_for_what_the_parsing_reads() {
        for needed in [
            "isArchived",
            "optionId",
            "nameWithOwner",
            "completedIterations",
        ] {
            assert!(COPY_PAGE_QUERY.contains(needed), "{needed}");
        }
        assert!(
            COPY_PAGE_QUERY.contains("first: 100"),
            "{COPY_ITEMS_PER_PAGE}"
        );
        assert!(COPYABLE_QUERY.contains("closed"));
    }
}
