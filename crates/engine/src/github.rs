//! The Github port (architecture rule 2). Every call to GitHub goes through [`Github`].
//!
//! Two adapters: the real one (`github::real`, from milestone 1, the only module allowed to use
//! the HTTP client) and [`FakeGithub`], which keeps state in memory and counts what each call costs.

pub(crate) mod fake;

use std::future::Future;
use std::pin::Pin;

pub use fake::FakeGithub;

use crate::model::{RemoteIssue, RemoteIssueLinks, RemoteProjectItem, RepoRef};

/// A boxed future, so `Github` can be used as `dyn Github`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What one call spent of each GitHub limit. The budget adds these up (ADR-0004, ADR-0011).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub graphql_points: u32,
    pub rest_requests: u32,
}

impl Usage {
    pub const NONE: Usage = Usage {
        graphql_points: 0,
        rest_requests: 0,
    };

    pub fn graphql(points: u32) -> Usage {
        Usage {
            graphql_points: points,
            rest_requests: 0,
        }
    }

    pub fn rest(requests: u32) -> Usage {
        Usage {
            graphql_points: 0,
            rest_requests: requests,
        }
    }

    pub fn plus(self, other: Usage) -> Usage {
        Usage {
            graphql_points: self.graphql_points.saturating_add(other.graphql_points),
            rest_requests: self.rest_requests.saturating_add(other.rest_requests),
        }
    }
}

/// A call's result together with what it cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metered<T> {
    pub value: T,
    pub usage: Usage,
}

/// The signed-in user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer {
    pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum GithubError {
    #[error("GitHub refused the token: sign in again")]
    Unauthorized,
    #[error("{0} was not found, or the token cannot see it")]
    NotFound(String),
}

/// The answer to a request sent with `If-None-Match` (ADR-0004 point 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conditional<T> {
    /// `304`: nothing changed. Authenticated, it does not count against the limit.
    NotModified,
    Modified {
        value: T,
        etag: Option<String>,
    },
}

/// Issues per page of the REST list, the maximum GitHub allows.
pub const ISSUES_PER_PAGE: usize = 100;

/// `GET /repos/{owner}/{repo}/issues?state=all&sort=updated&direction=asc&since=…&page=…`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuesQuery {
    pub repo: RepoRef,
    /// Only issues updated at or after this time. `None` lists them all.
    pub since: Option<String>,
    /// From 1.
    pub page: u32,
    /// Sent as `If-None-Match`.
    pub etag: Option<String>,
}

/// One page of issues, oldest update first. Pull requests are already left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuesPage {
    pub issues: Vec<RemoteIssue>,
    pub has_next: bool,
}

/// Items per page of a Project read.
pub const PROJECT_ITEMS_PER_PAGE: usize = 100;

/// GraphQL `node(id: project) { ... on ProjectV2 { items(first: 100, after, query) } }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectItemsQuery {
    pub project_id: String,
    /// `updated:>=YYYY-MM-DD`. GitHub filters by day only: with a time it returns nothing
    /// (API proof, part 1). `None` reads every item.
    pub updated_since_day: Option<String>,
    /// The `endCursor` of the previous page.
    pub after: Option<String>,
}

/// One page of Project items, in the Project's order (there is no order by date).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectItemsPage {
    pub items: Vec<RemoteProjectItem>,
    /// `Some` when there is another page.
    pub end_cursor: Option<String>,
}

/// Open issues per page of a links read.
pub const LINKS_PER_PAGE: usize = 100;

/// What a links page is estimated to cost: 100 issues with two nested connections of 50 come
/// to about 201 requested nodes, which GitHub rounds to 2 points. To be measured in API proof,
/// part 2.
pub const LINKS_PAGE_POINTS: u32 = 2;

/// GraphQL `repository { issues(states: OPEN, first: 100, after) { subIssues blockedBy } }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinksQuery {
    pub repo: RepoRef,
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinksPage {
    pub issues: Vec<RemoteIssueLinks>,
    pub end_cursor: Option<String>,
}

/// The port. Methods grow with the Readers and the Sender that need them.
pub trait Github: Send + Sync {
    /// Who the token belongs to. GraphQL `viewer { login }`, 1 point.
    fn viewer(&self) -> BoxFuture<'_, Result<Metered<Viewer>, GithubError>>;

    /// One page of a repository's issues. 1 REST request, or nothing on `304`.
    fn list_issues(
        &self,
        query: IssuesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<IssuesPage>>, GithubError>>;

    /// One page of a Project's items with their field values. 1 GraphQL point per page of 100.
    fn list_project_items(
        &self,
        query: ProjectItemsQuery,
    ) -> BoxFuture<'_, Result<Metered<ProjectItemsPage>, GithubError>>;

    /// One page of a repository's open issues with their sub-issues and dependencies.
    fn list_issue_links(
        &self,
        query: LinksQuery,
    ) -> BoxFuture<'_, Result<Metered<LinksPage>, GithubError>>;
}
