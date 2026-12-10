//! The real GitHub adapter (architecture rule 2): the only module that uses the HTTP client.
//!
//! [`RealGithub`] implements the port. Reading GitHub's answers (bodies, status codes and
//! headers) is done by pure functions tested offline with fixed answers; the HTTP calls are a
//! thin layer on top, proven against GitHub by `scripts/proof/read_issues.rs`.
//!
//! What a call costs: a REST request is 1, a `304` is free; a GraphQL query asks for its own
//! `rateLimit { cost }`.
//!
//! Not yet here: `list_project_items` (REST, needs the Project's owner, number and field ids). It
//! answers [`GithubError::Unexpected`] until then.

pub mod auth;

use std::sync::RwLock;

use reqwest::StatusCode;
use reqwest::header::{self, HeaderMap};
use serde::Deserialize;

use super::{
    BoxFuture, Conditional, Github, GithubError, ISSUES_PER_PAGE, IssuesPage, IssuesQuery,
    LINKS_PER_PAGE, LinksPage, LinksQuery, Metered, ProjectItemsPage, ProjectItemsQuery, Usage,
    Viewer,
};
use crate::clock::Timestamp;
use crate::model::{IssueState, RemoteIssue, RemoteIssueLinks, RepoRef};

const API: &str = "https://api.github.com";
const API_VERSION: &str = "2022-11-28";
/// GitHub refuses requests without a `User-Agent`.
const USER_AGENT: &str = concat!("pard/", env!("CARGO_PKG_VERSION"));

/// The real GitHub, reached with the signed-in user's token.
pub struct RealGithub {
    http: reqwest::Client,
    token: RwLock<String>,
}

impl RealGithub {
    pub fn new(token: String) -> RealGithub {
        RealGithub {
            http: reqwest::Client::new(),
            token: RwLock::new(token),
        }
    }

    /// After a refresh: the old token stops working.
    pub fn set_token(&self, token: String) {
        if let Ok(mut current) = self.token.write() {
            *current = token;
        }
    }

    fn token(&self) -> String {
        self.token.read().map(|t| t.clone()).unwrap_or_default()
    }

    async fn rest_get(
        &self,
        path_and_query: &str,
        etag: Option<&str>,
    ) -> Result<Answer, GithubError> {
        let mut request = self
            .http
            .get(format!("{API}/{path_and_query}"))
            .bearer_auth(self.token())
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .header(header::USER_AGENT, USER_AGENT);
        if let Some(etag) = etag {
            request = request.header(header::IF_NONE_MATCH, etag);
        }
        send(request).await
    }

    async fn graphql(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<Answer, GithubError> {
        let request = self
            .http
            .post(format!("{API}/graphql"))
            .bearer_auth(self.token())
            .header(header::USER_AGENT, USER_AGENT)
            .json(&serde_json::json!({ "query": query, "variables": variables }));
        send(request).await
    }
}

/// What came back, before it is read.
struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

async fn send(request: reqwest::RequestBuilder) -> Result<Answer, GithubError> {
    let response = request
        .send()
        .await
        .map_err(|e| GithubError::Network(e.to_string()))?;
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .text()
        .await
        .map_err(|e| GithubError::Network(e.to_string()))?;
    Ok(Answer {
        status,
        headers,
        body,
    })
}

fn header_text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Turns a failed status into the port's error. `what` names the thing asked for.
pub(crate) fn error_for(status: StatusCode, headers: &HeaderMap, what: &str) -> GithubError {
    let number = |name: &str| header_text(headers, name).and_then(|v| v.trim().parse::<i64>().ok());
    let limited = status == StatusCode::TOO_MANY_REQUESTS
        || (status == StatusCode::FORBIDDEN
            && (number("retry-after").is_some() || number("x-ratelimit-remaining") == Some(0)));
    if limited {
        // ADR-0011 point 4: `retry-after` first, else the reset time of the hourly limit.
        return GithubError::RateLimited {
            retry_after_secs: number("retry-after"),
            reset_at: number("x-ratelimit-reset").map(|secs| Timestamp(secs * 1000)),
        };
    }
    match status {
        StatusCode::UNAUTHORIZED => GithubError::Unauthorized,
        StatusCode::NOT_FOUND => GithubError::NotFound(what.to_string()),
        other => GithubError::Unexpected(format!("{what}: HTTP {}", other.as_u16())),
    }
}

/// True when the `Link` header points to a next page.
pub(crate) fn has_next_page(link: Option<&str>) -> bool {
    link.is_some_and(|l| l.split(',').any(|part| part.contains("rel=\"next\"")))
}

#[derive(Deserialize)]
struct RestIssue {
    node_id: String,
    number: u64,
    title: String,
    body: Option<String>,
    state: String,
    labels: Vec<RestLabel>,
    updated_at: String,
    /// Present only on pull requests, which the issues list also returns.
    pull_request: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct RestLabel {
    name: String,
}

/// Reads a page of `GET /repos/{owner}/{repo}/issues`, leaving pull requests out.
pub(crate) fn parse_issues(body: &str, repo: &RepoRef) -> Result<Vec<RemoteIssue>, GithubError> {
    let issues: Vec<RestIssue> = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("issues of {}: {e}", repo.full_name())))?;
    Ok(issues
        .into_iter()
        .filter(|i| i.pull_request.is_none())
        .map(|i| RemoteIssue {
            node_id: i.node_id,
            repo: repo.clone(),
            number: i.number,
            title: i.title,
            body: i.body.unwrap_or_default(),
            state: if i.state == "closed" {
                IssueState::Closed
            } else {
                IssueState::Open
            },
            labels: i.labels.into_iter().map(|l| l.name).collect(),
            updated_at: i.updated_at,
        })
        .collect())
}

/// The path and query of one page of a repository's issues, oldest update first.
pub(crate) fn issues_path(query: &IssuesQuery) -> String {
    let mut path = format!(
        "repos/{}/{}/issues?state=all&sort=updated&direction=asc&per_page={ISSUES_PER_PAGE}&page={}",
        query.repo.owner, query.repo.name, query.page
    );
    if let Some(since) = &query.since {
        path.push_str("&since=");
        path.push_str(since);
    }
    path
}

#[derive(Deserialize)]
struct GraphqlAnswer<T> {
    data: Option<T>,
    errors: Option<Vec<GraphqlError>>,
}

#[derive(Deserialize)]
struct GraphqlError {
    message: String,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct RateLimitCost {
    cost: u32,
}

/// Reads a GraphQL answer: its data, or the errors GitHub gave. A `NOT_FOUND` error (a missing
/// repository answers `200` with `repository: null` and that error) becomes `NotFound(what)`.
fn parse_graphql<T: serde::de::DeserializeOwned>(body: &str, what: &str) -> Result<T, GithubError> {
    let answer: GraphqlAnswer<T> = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("GraphQL answer: {e}")))?;
    match (answer.data, answer.errors) {
        (_, Some(errors))
            if errors
                .iter()
                .any(|e| e.kind.as_deref() == Some("NOT_FOUND")) =>
        {
            Err(GithubError::NotFound(what.to_string()))
        }
        (_, Some(errors)) if !errors.is_empty() => Err(GithubError::Unexpected(
            errors
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; "),
        )),
        (Some(data), _) => Ok(data),
        (None, _) => Err(GithubError::Unexpected(
            "GraphQL answer without data".into(),
        )),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewerData {
    viewer: ViewerLogin,
    rate_limit: RateLimitCost,
}

#[derive(Deserialize)]
struct ViewerLogin {
    login: String,
}

pub(crate) fn parse_viewer(body: &str) -> Result<Metered<Viewer>, GithubError> {
    let data: ViewerData = parse_graphql(body, "the viewer")?;
    Ok(Metered {
        value: Viewer {
            login: data.viewer.login,
        },
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

/// A repository's open issues with their sub-issues and the issues blocking them. Measured on
/// 2026-12-10: 2 points per page, as [`super::LINKS_PAGE_POINTS`] assumes.
pub(crate) const LINKS_QUERY: &str = "query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(states: OPEN, first: 100, after: $after) {
      pageInfo { hasNextPage endCursor }
      nodes { id subIssues(first: 50) { nodes { id } } blockedBy(first: 50) { nodes { id } } }
    }
  }
  rateLimit { cost }
}";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinksData {
    repository: Option<LinksRepository>,
    rate_limit: RateLimitCost,
}

#[derive(Deserialize)]
struct LinksRepository {
    issues: LinksConnection,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinksConnection {
    page_info: PageInfo,
    nodes: Vec<LinksNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinksNode {
    id: String,
    sub_issues: IdNodes,
    blocked_by: IdNodes,
}

#[derive(Deserialize)]
struct IdNodes {
    nodes: Vec<IdNode>,
}

#[derive(Deserialize)]
struct IdNode {
    id: String,
}

pub(crate) fn parse_links(body: &str, repo: &RepoRef) -> Result<Metered<LinksPage>, GithubError> {
    let data: LinksData = parse_graphql(body, &repo.full_name())?;
    let Some(repository) = data.repository else {
        return Err(GithubError::NotFound(repo.full_name()));
    };
    let issues = repository.issues;
    let ids = |nodes: IdNodes| nodes.nodes.into_iter().map(|n| n.id).collect();
    Ok(Metered {
        value: LinksPage {
            issues: issues
                .nodes
                .into_iter()
                .map(|n| RemoteIssueLinks {
                    node_id: n.id,
                    sub_issues: ids(n.sub_issues),
                    blocked_by: ids(n.blocked_by),
                })
                .collect(),
            end_cursor: issues
                .page_info
                .end_cursor
                .filter(|_| issues.page_info.has_next_page),
        },
        usage: Usage::graphql(data.rate_limit.cost),
    })
}

fn not_yet<T>(call: &str) -> Result<T, GithubError> {
    Err(GithubError::Unexpected(format!(
        "{call} is not implemented in the real adapter yet"
    )))
}

impl Github for RealGithub {
    fn viewer(&self) -> BoxFuture<'_, Result<Metered<Viewer>, GithubError>> {
        Box::pin(async move {
            let answer = self
                .graphql(
                    "query { viewer { login } rateLimit { cost } }",
                    serde_json::Value::Null,
                )
                .await?;
            if !answer.status.is_success() {
                return Err(error_for(answer.status, &answer.headers, "the viewer"));
            }
            parse_viewer(&answer.body)
        })
    }

    fn list_issues(
        &self,
        query: IssuesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<IssuesPage>>, GithubError>> {
        Box::pin(async move {
            let answer = self
                .rest_get(&issues_path(&query), query.etag.as_deref())
                .await?;
            if answer.status == StatusCode::NOT_MODIFIED {
                return Ok(Metered {
                    value: Conditional::NotModified,
                    usage: Usage::NONE,
                });
            }
            if !answer.status.is_success() {
                return Err(error_for(
                    answer.status,
                    &answer.headers,
                    &query.repo.full_name(),
                ));
            }
            let issues = parse_issues(&answer.body, &query.repo)?;
            Ok(Metered {
                value: Conditional::Modified {
                    value: IssuesPage {
                        issues,
                        has_next: has_next_page(header_text(&answer.headers, "link")),
                    },
                    etag: header_text(&answer.headers, "etag").map(str::to_string),
                },
                usage: Usage::rest(1),
            })
        })
    }

    fn list_project_items(
        &self,
        _query: ProjectItemsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<ProjectItemsPage>>, GithubError>> {
        Box::pin(async move { not_yet("list_project_items") })
    }

    fn list_issue_links(
        &self,
        query: LinksQuery,
    ) -> BoxFuture<'_, Result<Metered<LinksPage>, GithubError>> {
        Box::pin(async move {
            debug_assert_eq!(LINKS_PER_PAGE, 100, "LINKS_QUERY asks for first: 100");
            let variables = serde_json::json!({
                "owner": query.repo.owner,
                "name": query.repo.name,
                "after": query.after,
            });
            let answer = self.graphql(LINKS_QUERY, variables).await?;
            if !answer.status.is_success() {
                return Err(error_for(
                    answer.status,
                    &answer.headers,
                    &query.repo.full_name(),
                ));
            }
            parse_links(&answer.body, &query.repo)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    fn repo() -> RepoRef {
        RepoRef {
            owner: "kuxyy".into(),
            name: "pard".into(),
        }
    }

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, HeaderValue::from_static(value));
        }
        map
    }

    #[test]
    fn an_issues_page_leaves_pull_requests_out() {
        let body = r#"[
          {"node_id":"I_1","number":1,"title":"First","body":null,"state":"open",
           "labels":[{"name":"bug"},{"name":"ui"}],"updated_at":"2026-12-08T17:51:58Z"},
          {"node_id":"PR_2","number":2,"title":"A PR","body":"x","state":"open","labels":[],
           "updated_at":"2026-12-08T18:00:00Z","pull_request":{"url":"x"}},
          {"node_id":"I_3","number":3,"title":"Third","body":"text","state":"closed",
           "labels":[],"updated_at":"2026-12-09T09:00:00Z"}
        ]"#;
        let issues = parse_issues(body, &repo()).unwrap();
        assert_eq!(issues.iter().map(|i| i.number).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(issues[0].body, "");
        assert_eq!(issues[0].labels, ["bug", "ui"]);
        assert_eq!(issues[1].state, IssueState::Closed);
        assert_eq!(issues[1].repo, repo());
    }

    #[test]
    fn the_issues_path_asks_for_the_oldest_update_first() {
        let query = IssuesQuery {
            repo: repo(),
            since: Some("2026-12-08T17:51:58Z".into()),
            page: 2,
            etag: None,
        };
        assert_eq!(
            issues_path(&query),
            "repos/kuxyy/pard/issues?state=all&sort=updated&direction=asc&per_page=100&page=2&since=2026-12-08T17:51:58Z"
        );
    }

    #[test]
    fn the_link_header_tells_whether_a_next_page_exists() {
        let next = r#"<https://api.github.com/repositories/1/issues?page=2>; rel="next", <https://api.github.com/repositories/1/issues?page=5>; rel="last""#;
        let last = r#"<https://api.github.com/repositories/1/issues?page=1>; rel="prev", <https://api.github.com/repositories/1/issues?page=1>; rel="first""#;
        assert!(has_next_page(Some(next)));
        assert!(!has_next_page(Some(last)));
        assert!(!has_next_page(None));
    }

    #[test]
    fn failed_statuses_become_the_ports_errors() {
        let none = HeaderMap::new();
        assert_eq!(
            error_for(StatusCode::UNAUTHORIZED, &none, "kuxyy/pard"),
            GithubError::Unauthorized
        );
        assert_eq!(
            error_for(StatusCode::NOT_FOUND, &none, "kuxyy/pard"),
            GithubError::NotFound("kuxyy/pard".into())
        );
        // A 403 without rate-limit headers is a permission problem, not a limit.
        assert!(matches!(
            error_for(StatusCode::FORBIDDEN, &none, "kuxyy/pard"),
            GithubError::Unexpected(_)
        ));
    }

    #[test]
    fn rate_limits_say_how_long_to_wait() {
        let secondary = headers(&[("retry-after", "60")]);
        assert_eq!(
            error_for(StatusCode::FORBIDDEN, &secondary, "x"),
            GithubError::RateLimited {
                retry_after_secs: Some(60),
                reset_at: None
            }
        );
        let hourly = headers(&[
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", "1796870000"),
        ]);
        assert_eq!(
            error_for(StatusCode::FORBIDDEN, &hourly, "x"),
            GithubError::RateLimited {
                retry_after_secs: None,
                reset_at: Some(Timestamp(1_796_870_000_000))
            }
        );
        assert!(matches!(
            error_for(StatusCode::TOO_MANY_REQUESTS, &HeaderMap::new(), "x"),
            GithubError::RateLimited { .. }
        ));
    }

    #[test]
    fn the_viewer_carries_what_the_query_cost() {
        let body = r#"{"data":{"viewer":{"login":"kuxyy"},"rateLimit":{"cost":1}}}"#;
        let viewer = parse_viewer(body).unwrap();
        assert_eq!(viewer.value.login, "kuxyy");
        assert_eq!(viewer.usage, Usage::graphql(1));
    }

    #[test]
    fn a_links_page_carries_each_open_issues_links_and_the_next_cursor() {
        let body = r#"{"data":{"repository":{"issues":{
          "pageInfo":{"hasNextPage":true,"endCursor":"C1"},
          "nodes":[
            {"id":"I_1","subIssues":{"nodes":[{"id":"I_2"}]},"blockedBy":{"nodes":[{"id":"I_3"}]}},
            {"id":"I_2","subIssues":{"nodes":[]},"blockedBy":{"nodes":[]}}
          ]}},"rateLimit":{"cost":2}}}"#;
        let page = parse_links(body, &repo()).unwrap();
        assert_eq!(page.usage, Usage::graphql(2));
        assert_eq!(page.value.end_cursor.as_deref(), Some("C1"));
        assert_eq!(
            page.value.issues[0],
            RemoteIssueLinks {
                node_id: "I_1".into(),
                sub_issues: vec!["I_2".into()],
                blocked_by: vec!["I_3".into()],
            }
        );

        let last = body.replace("\"hasNextPage\":true", "\"hasNextPage\":false");
        assert_eq!(parse_links(&last, &repo()).unwrap().value.end_cursor, None);
    }

    /// GitHub's answer on 2026-12-10 for a repository that does not exist.
    #[test]
    fn a_missing_repository_in_graphql_is_not_found() {
        let body = r#"{"data":{"repository":null,"rateLimit":{"cost":1}},"errors":[{"type":"NOT_FOUND","path":["repository"],"locations":[{"line":1,"column":9}],"message":"Could not resolve to a Repository with the name 'kuxyy/pard'."}]}"#;
        assert_eq!(
            parse_links(body, &repo()).unwrap_err(),
            GithubError::NotFound("kuxyy/pard".into())
        );
    }

    #[test]
    fn graphql_errors_come_back_as_errors() {
        let body =
            r#"{"data":null,"errors":[{"type":"FORBIDDEN","message":"Resource not accessible"}]}"#;
        assert_eq!(
            parse_viewer(body).unwrap_err(),
            GithubError::Unexpected("Resource not accessible".into())
        );
    }
}
