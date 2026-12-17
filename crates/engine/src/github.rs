//! The Github port (architecture rule 2). Every call to GitHub goes through [`Github`].
//!
//! Two adapters: the real one (`github::real`, the only module allowed to use the HTTP client) and [`FakeGithub`], which keeps state in memory and counts what each call costs.

pub mod copy;
pub(crate) mod fake;
pub mod prs;
pub mod real;
pub mod releases;

pub use releases::{
    CompareCommitsQuery, CompareCommitsResult, GenerateNotesInput, GeneratedNotesResponse,
    MILESTONES_PER_PAGE, MilestoneCandidatesQuery, MilestonesPage, MilestonesQuery,
    NewReleaseDraft, RELEASES_PER_PAGE, ReleasePatch, ReleasesPage, ReleasesQuery, TAGS_PER_PAGE,
    TagsPage, TagsQuery,
};

use std::future::Future;
use std::pin::Pin;

pub use copy::{
    COPY_ITEMS_PER_PAGE, COPY_PAGE_POINTS, CopyAnswer, CopyHead, CopyItem, CopyItemKind, CopyPage,
    CopyQuery, CopyValue, CopyableProject, CopyableProjects,
};
pub use fake::FakeGithub;
pub use fake::files::HoldPoint;
pub use prs::{
    DeleteRefRequest, MergePrRequest, NewPrReview, PR_DEFAULT_PER_PAGE, PR_FALLBACK_PER_PAGE,
    PrDetailCollectionPage, PrDetailQuery, PrHeadChecks, PullRequestsPage, PullRequestsQuery,
    SubmittedPrReview,
};

use crate::actions::model::{Workflow, WorkflowJob, WorkflowRun};
use crate::model::{
    Comment, IssueState, ProjectField, ProjectWorkflow, RemoteIssue, RemoteIssueLinks,
    RemoteProject, RemoteProjectItem, RepoIssueOptions, RepoRef,
};
use crate::planning::RepoPlanning;

/// A boxed future, so `Github` can be used as `dyn Github`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What one call spent of each GitHub limit. The budget adds these up (ADR-0004).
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

/// One of GitHub's hourly limits, as `x-ratelimit-resource` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RateResource {
    /// `core`: REST requests.
    Rest,
    /// `graphql`: GraphQL points.
    Graphql,
}

impl RateResource {
    pub const ALL: [RateResource; 2] = [RateResource::Rest, RateResource::Graphql];

    /// GitHub's name, also the `resource` column of `rate_usage`.
    pub fn name(self) -> &'static str {
        match self {
            RateResource::Rest => "core",
            RateResource::Graphql => "graphql",
        }
    }

    /// The part of a [`Usage`] spent on this limit.
    pub fn of(self, usage: Usage) -> u32 {
        match self {
            RateResource::Rest => usage.rest_requests,
            RateResource::Graphql => usage.graphql_points,
        }
    }
}

/// What GitHub said about one limit in the `x-ratelimit-*` headers of an answer. It covers the
/// whole account: the owner's agents spend the same limit (ADR-0004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateReading {
    pub resource: RateResource,
    /// `x-ratelimit-limit`: 5,000 for a user.
    pub limit: u32,
    /// `x-ratelimit-remaining`.
    pub remaining: u32,
    /// `x-ratelimit-used`.
    pub used: u32,
    /// `x-ratelimit-reset`: when the window starts again.
    pub reset_at: crate::clock::Timestamp,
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
    /// A `403` or `429` from a rate limit (ADR-0004 point 4).
    #[error("GitHub's rate limit was reached")]
    RateLimited {
        /// From `retry-after`.
        retry_after_secs: Option<i64>,
        /// From `x-ratelimit-reset`.
        reset_at: Option<crate::clock::Timestamp>,
    },
    /// The request never reached GitHub (no connection, DNS): nothing was done, so it can be
    /// sent again.
    #[error("could not reach GitHub: {0}")]
    Network(String),
    /// A write left, and no answer came back: a client timeout, a connection dropped after the
    /// request was sent, or GitHub's own `502` or `504`. GitHub may or may not have carried it
    /// out (api-proof.md › Issue writes). Only writes give it; a read that fails so is `Network`.
    #[error("GitHub's answer never arrived: {0}")]
    NoAnswer(String),
    /// A read hit GitHub's gateway timeout (502/504). Readers that support adaptive page sizing
    /// retry the same boundary with a smaller page before backing off.
    #[error("GitHub timed out answering the request: {0}")]
    GatewayTimeout(String),
    #[error("GitHub answered something unexpected: {0}")]
    Unexpected(String),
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

/// One page of issues, oldest update first. Pull requests are already left out of `issues`, but
/// still counted in `listed` and `newest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuesPage {
    pub issues: Vec<RemoteIssue>,
    /// The `node_id` of everything GitHub listed on the page, pull requests included. A page
    /// that listed `ISSUES_PER_PAGE` is full, and an id listed again later in the same read was
    /// edited during it (architecture.md › Sync).
    pub listed: Vec<String>,
    /// The newest `updated_at` GitHub listed on the page, pull requests included, so `since`
    /// moves past them too.
    pub newest: Option<String>,
    pub has_next: bool,
    /// The page number of the `Link` header's `rel="last"`: GitHub sends it on every page but
    /// the last. Lets the first read say how many pages it has to go, at no extra cost.
    pub last_page: Option<u32>,
}

/// Comments per page of the REST list, the maximum GitHub allows.
pub const COMMENTS_PER_PAGE: usize = 100;

/// `GET /repos/{owner}/{repo}/issues/comments?sort=updated&direction=asc&since=…&page=…`: every
/// issue comment of the repository, one list for all its issues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentsQuery {
    pub repo: RepoRef,
    /// Only comments updated at or after this time. `None` lists them all.
    pub since: Option<String>,
    /// From 1.
    pub page: u32,
    /// Sent as `If-None-Match`.
    pub etag: Option<String>,
}

/// One page of comments, oldest update first. Comments on pull requests are already left out of
/// `comments`, but still counted in `listed` and `newest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentsPage {
    pub comments: Vec<Comment>,
    /// The `node_id` of every comment GitHub listed on the page, those on pull requests
    /// included. A page that listed `COMMENTS_PER_PAGE` is full, and an id listed again later in
    /// the same read was edited during it (architecture.md › Sync).
    pub listed: Vec<String>,
    /// The newest `updated_at` GitHub listed on the page, those on pull requests included, so
    /// `since` moves past them too.
    pub newest: Option<String>,
    pub has_next: bool,
    /// The page number of the `Link` header's `rel="last"`, as for issues.
    pub last_page: Option<u32>,
}

/// Items per page of a Project read.
pub const PROJECT_ITEMS_PER_PAGE: usize = 100;

/// REST `GET /{users|orgs}/{owner}/projectsV2/{number}/items?q=updated:>=…&fields[]=…&after=…`
/// (API proof, milestone 1 checks). The real adapter finds the owner, the number and the field
/// ids from `project_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectItemsQuery {
    pub project_id: String,
    /// `updated:>=YYYY-MM-DD`. GitHub filters by day only: with a time it returns nothing
    /// (API proof, part 1). `None` reads every item.
    pub updated_since_day: Option<String>,
    /// The `after` cursor of the previous page's `Link: rel="next"`.
    pub after: Option<String>,
    /// Sent as `If-None-Match`. A page's `ETag` follows its items only: a full page keeps its
    /// `ETag` when an item lands on a new page after it (API proof, milestone 1 checks).
    pub etag: Option<String>,
}

/// One page of Project items, oldest item first (there is no order by date).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectItemsPage {
    pub items: Vec<RemoteProjectItem>,
    /// The issues of the page's items, as the items' `content` carries them. They may live in a
    /// repository the user did not choose; the Replica's newer-only upsert keeps the freshest.
    pub issues: Vec<RemoteIssue>,
    /// `Some` when there is another page.
    pub end_cursor: Option<String>,
    /// The Project's title and fields, when the adapter knows them. They come with the call
    /// that finds the Project, so they cost nothing more.
    pub project: Option<RemoteProject>,
}

/// Open issues per page of a links read.
pub const LINKS_PER_PAGE: usize = 100;

/// What a links page costs: 100 issues with two nested connections come to 201 requests, which
/// GitHub rounds to 2 points (measured on 2026-12-10, API proof, milestone 1 checks).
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

/// Open issues per GraphQL point in a batched links read: GitHub charges an aliased query
/// `ceil(sum(first) / 50)` points, at least 1, whatever the number of repositories (API proof,
/// Issue #31 Proof C, measured on 2026-12-13).
pub const LINKS_ISSUES_PER_POINT: u32 = 50;

/// One repository's page in a batched links read: `issues(first, after, states: OPEN)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinksBatchItem {
    pub repo: RepoRef,
    /// Clamped to `1..=LINKS_PER_PAGE` by the adapters.
    pub first: u32,
    pub after: Option<String>,
}

impl LinksBatchItem {
    /// `first` as GitHub accepts it.
    pub fn page_size(&self) -> u32 {
        self.first
            .clamp(1, u32::try_from(LINKS_PER_PAGE).unwrap_or(u32::MAX))
    }
}

/// What a batched links read costs: [`LINKS_ISSUES_PER_POINT`] issues per point over the whole
/// batch, at least 1. An empty batch makes no call.
pub fn links_batch_usage(queries: &[LinksBatchItem]) -> Usage {
    if queries.is_empty() {
        return Usage::NONE;
    }
    let total: u32 = queries.iter().map(LinksBatchItem::page_size).sum();
    Usage::graphql(total.div_ceil(LINKS_ISSUES_PER_POINT).max(1))
}

/// Each repository's answer in a batched links read, in the order asked. A repository that is
/// gone or hidden fails alone: GitHub answers the other aliases of the same query.
pub type LinksBatch = Vec<(RepoRef, Result<LinksPage, GithubError>)>;

/// A repository the signed-in user can read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableRepo {
    pub repo: RepoRef,
    pub private: bool,
    pub archived: bool,
}

/// A Project the signed-in user can read: their own or one of their organizations'.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableProject {
    pub id: String,
    pub title: String,
    /// The user's or the organization's login.
    pub owner: String,
    pub closed: bool,
    /// The first 20 repositories linked to it (`ProjectV2.repositories`): the sources picker
    /// does not create a Project for a repository one of them already links.
    pub repositories: Vec<RepoRef>,
}

/// One page of what the user can sync: up to 100 repositories, most recently pushed first. The
/// first page also carries the Projects.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AvailablePage {
    pub repos: Vec<AvailableRepo>,
    pub projects: Vec<AvailableProject>,
    pub end_cursor: Option<String>,
}

/// Sets or clears a single-select field of a Project item: GraphQL
/// `updateProjectV2ItemFieldValue` with `singleSelectOptionId`, or `clearProjectV2ItemFieldValue`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemFieldChange {
    pub project_id: String,
    pub item_id: String,
    pub field_id: String,
    /// `None` clears the field.
    pub option_id: Option<String>,
}

/// Changes an issue's title, body or both: GraphQL `updateIssue`. `None` leaves a field as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueEdit {
    pub issue_id: String,
    pub title: Option<String>,
    pub body: Option<String>,
}

/// Adds or removes labels on an issue without touching its other labels: GraphQL
/// `addLabelsToLabelable` or `removeLabelsFromLabelable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueLabelChange {
    pub issue_id: String,
    pub repo: RepoRef,
    /// Label names (matched case-insensitively against the repository's labels).
    pub labels: Vec<String>,
}

/// Adds or removes assignees on an issue without touching its other assignees: GraphQL
/// `addAssigneesToAssignable` or `removeAssigneesFromAssignable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueAssigneeChange {
    pub issue_id: String,
    pub repo: RepoRef,
    /// User logins (matched case-insensitively).
    pub assignees: Vec<String>,
}

/// One issue label or assignee mutation in an aliased GraphQL batch
/// ([`Github::batch_issue_writes`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchIssueMutation {
    /// One change of status, priority, effort or milestone.
    SetPlanning(IssuePlanningChange),
    AddLabels(IssueLabelChange),
    RemoveLabels(IssueLabelChange),
    AddAssignees(IssueAssigneeChange),
    RemoveAssignees(IssueAssigneeChange),
}

/// Per-alias outcomes of [`Github::batch_issue_writes`], in input order.
pub type BatchIssueResults = Vec<Result<RemoteIssue, GithubError>>;

/// What one change of an issue's planning sets, by GitHub's ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanningOp {
    /// GraphQL `setIssueStatus`.
    Status { status_id: String },
    /// GraphQL `setIssueFieldValue` with a single-select option, or `delete: true` to clear.
    Field {
        field_id: String,
        option_id: Option<String>,
    },
    /// GraphQL `updateIssue` with `milestoneId`; `None` clears it.
    Milestone { milestone_id: Option<String> },
}

/// Changes an issue's status, a single-select issue field or its milestone, and answers the
/// issue with every field the cache keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuePlanningChange {
    pub issue_id: String,
    pub repo: RepoRef,
    pub op: PlanningOp,
}

/// A single-select issue field value to set when creating an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChoice {
    pub field_id: String,
    pub option_id: String,
}

/// What a new issue sets besides its text, by GitHub's ids; labels by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewIssuePicks {
    /// `None` leaves GitHub's default, Backlog.
    pub status_id: Option<String>,
    pub milestone_id: Option<String>,
    pub fields: Vec<FieldChoice>,
    /// Label names, matched case-insensitively against the repository's labels.
    pub labels: Vec<String>,
}

/// Creates an issue: GraphQL `createIssue`, without `projectV2Ids` (it would add the item after
/// answering, so there would be no item to confirm; api-proof.md › Issue writes). The status,
/// labels, milestone and issue fields go in the same call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewIssue {
    pub repo: RepoRef,
    pub title: String,
    pub body: String,
    pub picks: NewIssuePicks,
}

/// Adds an issue to a Project: GraphQL `addProjectV2ItemById`, which answers the item at once.
/// Adding an issue already in the Project answers its existing item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectAdd {
    pub project_id: String,
    pub content_id: String,
}

/// One Project item mutation in an aliased GraphQL batch ([`Github::batch_project_item_writes`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchItemMutation {
    Add(ProjectAdd),
    SetField(ItemFieldChange),
}

/// Per-alias outcomes of [`Github::batch_project_item_writes`], in input order.
pub type BatchItemResults = Vec<Result<RemoteProjectItem, GithubError>>;

/// Looks for an issue a create may have made although its answer never came: one by the
/// signed-in user, in `repo`, created at or after `created_since`, with exactly this title and
/// body (decision log, 2026-12-11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedIssueQuery {
    pub repo: RepoRef,
    /// GitHub's ISO 8601 UTC text.
    pub created_since: String,
    pub title: String,
    pub body: String,
}

/// What one GraphQL mutation costs of the hourly limit: 1 point, measured on every mutation of
/// the Project proof (api-proof.md › Create and adapt Projects). A mutation cannot ask for
/// `rateLimit { cost }`.
pub const MUTATION_POINTS: u32 = 1;

/// A new comment on an issue: GraphQL `addComment`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewComment {
    /// The issue's `node_id`, the mutation's `subjectId`.
    pub issue_id: String,
    pub repo: RepoRef,
    pub issue_number: u64,
    /// Markdown.
    pub body: String,
}

/// What `addComment` answers: the comment, and its issue's new `updatedAt`, which a comment
/// moves (api-proof.md › Issue writes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostedComment {
    pub comment: Comment,
    pub issue_id: String,
    pub issue_updated_at: String,
}

/// A new body for a comment: GraphQL `updateIssueComment`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentEdit {
    pub comment_id: String,
    /// Where the comment is, as the cache names it; GitHub's answer says it too.
    pub repo: RepoRef,
    pub issue_number: u64,
    pub body: String,
}

/// `GET /repos/{owner}/{repo}/issues/{number}/comments?since=…`: one issue's comments, oldest
/// first. Used only to look up a post whose answer was lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueCommentsQuery {
    pub repo: RepoRef,
    pub issue_number: u64,
    /// Only comments updated at or after this time.
    pub since: Option<String>,
}

/// Creates a Project owned by the signed-in user, linked to `repo`: GraphQL `createProjectV2`
/// with `repositoryId` (ADR-0011 decision 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProject {
    pub title: String,
    pub repo: RepoRef,
}

/// A Project GitHub created, or a lookup found: its title, fields (the built-in `Status` among
/// them) and repositories, and its page on github.com.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedProject {
    pub project: RemoteProject,
    /// `https://github.com/users/<login>/projects/<n>`.
    pub url: String,
}

/// A single-select option to send: with `id`, an option the field already has, kept so item
/// values that use it stay (api-proof.md › Create and adapt Projects); without, a new one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionInput {
    pub id: Option<String>,
    pub name: String,
    /// GitHub's color name: `GRAY`, `BLUE`, `GREEN`, `YELLOW`, `ORANGE`, `RED`, `PINK`, `PURPLE`.
    pub color: String,
    pub description: String,
}

/// Replaces a single-select field's options: GraphQL `updateProjectV2Field`. An existing option
/// left out is deleted, and so are item values that used it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldOptions {
    pub project_id: String,
    pub field_id: String,
    pub options: Vec<OptionInput>,
}

/// What kind of field [`NewField`] creates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewFieldKind {
    SingleSelect(Vec<OptionInput>),
    /// Iterations of `duration` days from `start_date` (`YYYY-MM-DD`), with these titles.
    Iteration {
        start_date: String,
        duration: u32,
        titles: Vec<String>,
    },
    Number,
}

/// Adds a field to a Project: GraphQL `createProjectV2Field`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewField {
    pub project_id: String,
    pub name: String,
    pub kind: NewFieldKind,
}

/// Replaces a Project's readme: GraphQL `updateProjectV2(input: { projectId, readme })`. An
/// empty readme clears it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadmeChange {
    pub project_id: String,
    pub readme: String,
}

/// Links a repository to a Project: GraphQL `linkProjectV2ToRepository`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryLink {
    pub project_id: String,
    pub repo: RepoRef,
}

/// Looks for a Project a create may have made although its answer never came: one of the
/// signed-in user's, created at or after `created_since`, with exactly this title (the rule the
/// owner chose for issues and comments, decision log 2026-12-11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedProjectQuery {
    pub title: String,
    /// GitHub's ISO 8601 UTC text.
    pub created_since: String,
}

/// Each Project's id with its built-in workflows, as [`Github::read_project_workflows`] reads
/// them.
pub type ProjectWorkflowsRead = Vec<(String, Vec<ProjectWorkflow>)>;

/// What GitHub says a repository allows the signed-in user: whether it is private and whether
/// they can write to it. `repo` is spelled as GitHub spells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoAccess {
    pub repo: RepoRef,
    pub private: bool,
    pub can_write: bool,
}

/// `GET /repos/{owner}/{repo}/contents/{path}` on the default branch, sent with `If-None-Match`
/// when `etag` is known (api-proof.md › Projects sync file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileQuery {
    pub repo: RepoRef,
    pub path: String,
    pub etag: Option<String>,
}

/// What reading a file answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileRead {
    /// `304`: the file is what `etag` named. Free.
    NotModified,
    /// `404`: the file is not there (or the repository is not: the adapter cannot tell).
    Missing,
    Found {
        text: String,
        /// The blob `sha`, which a write replaces.
        sha: String,
        etag: Option<String>,
    },
}

/// `PUT /repos/{owner}/{repo}/contents/{path}`: creates the file (`sha` is `None`) or replaces
/// the version `sha` names, as one commit on the default branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileWrite {
    pub repo: RepoRef,
    pub path: String,
    pub message: String,
    pub text: String,
    pub sha: Option<String>,
}

/// What writing a file answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileWritten {
    /// The commit went in; the file now has this blob `sha`.
    Saved { sha: String },
    /// `409` or `422`: nothing was written. Usually the file is not at the `sha` the write named
    /// (or exists although the write meant to create it), but GitHub answers the same when a
    /// rule of the repository refuses the commit (branch protection, a ruleset, a required
    /// signature). `reason` is GitHub's own message, so the step can tell the two apart by
    /// reading again and say it to the person.
    Stale { reason: String },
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

    /// One page of a repository's issue comments. 1 REST request, or nothing on `304`.
    fn list_issue_comments(
        &self,
        query: CommentsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<CommentsPage>>, GithubError>>;

    /// One page of a Project's items with their field values. 1 REST request, or nothing on
    /// `304`.
    fn list_project_items(
        &self,
        query: ProjectItemsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<ProjectItemsPage>>, GithubError>>;

    /// Whether anything in the Project changed since `etag`: REST `GET
    /// /{users|orgs}/{owner}/projectsV2/{number}` with `If-None-Match`. Its `ETag` follows the
    /// Project's `updated_at`, which adding or removing an item, a field change and an edit,
    /// close or reopen of an item's issue all move (api-proof.md › Project probe). 1 REST
    /// request, nothing on `304`, plus finding the Project when its layout is not known.
    fn probe_project(
        &self,
        project_id: String,
        etag: Option<String>,
    ) -> BoxFuture<'_, Result<Metered<Conditional<()>>, GithubError>>;

    /// Whether the Project's fields changed since `etag`: REST `GET
    /// /{users|orgs}/{owner}/projectsV2/{number}/fields` with `If-None-Match`. Adding a field or
    /// changing a single-select field's options moves its `ETag` while the Project's own stays
    /// put; a workflow edit moves neither (api-proof.md › Idle probe proofs, Issue #31). 1 REST
    /// request, nothing on `304`, plus finding the Project when its layout is not known.
    fn probe_project_fields(
        &self,
        project_id: String,
        etag: Option<String>,
    ) -> BoxFuture<'_, Result<Metered<Conditional<()>>, GithubError>>;

    /// The Project's title and fields the adapter already knows, without a call. Lets a `304`
    /// still bring a layout found during the same read. `None` when it knows none.
    fn cached_project(&self, _project_id: &str) -> Option<RemoteProject> {
        None
    }

    /// Forgets what the adapter knows of the Project's title, fields, repositories and
    /// workflows, so its next items read finds them again: 1 GraphQL point then. Lets pard see a
    /// workflow turned on or off, or a field changed, on github.com.
    fn forget_project(&self, _project_id: &str) {}

    /// The built-in workflows of each Project in `project_ids`, in one GraphQL `nodes(ids:)`
    /// query: 1 point whatever the number of Projects (ADR-0004 tier 2). A workflow edit moves
    /// no REST `ETag` (api-proof.md › Idle probe proofs, Issue #31 Proof B), so this is how pard
    /// sees one. A Project GitHub no longer shows is left out of the answer. The adapter keeps
    /// the workflows it answers in the layout it remembers, so a later `304` items read
    /// ([`Github::cached_project`]) never brings back older ones.
    fn read_project_workflows(
        &self,
        project_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<Metered<ProjectWorkflowsRead>, GithubError>>;

    /// What the user can sync, for the sources picker. GraphQL, 1 point per page (measured).
    /// `after` pages through the repositories; Projects come only on the first page.
    fn list_available(
        &self,
        after: Option<String>,
    ) -> BoxFuture<'_, Result<Metered<AvailablePage>, GithubError>>;

    /// The Projects the user can copy planning from: their own and their organizations'. GraphQL,
    /// 1 point. The answer says when the token lacks `project` and `read:project`, as the
    /// `X-OAuth-Scopes` header of the same answer tells (ADR-0012).
    fn list_copyable_projects(
        &self,
    ) -> BoxFuture<'_, Result<Metered<CopyableProjects>, GithubError>>;

    /// One page of a Project's items with their field values, for the planning copy. GraphQL,
    /// [`COPY_PAGE_POINTS`] per page of [`COPY_ITEMS_PER_PAGE`]. The first page (no `after`) also
    /// names the Project and its fields.
    fn read_project_for_copy(
        &self,
        query: CopyQuery,
    ) -> BoxFuture<'_, Result<Metered<CopyAnswer>, GithubError>>;

    /// One page of a repository's open issues with their sub-issues and dependencies.
    fn list_issue_links(
        &self,
        query: LinksQuery,
    ) -> BoxFuture<'_, Result<Metered<LinksPage>, GithubError>>;

    /// One page of open issues with their links for each of several repositories, in one
    /// aliased GraphQL query sized by each `first` ([`links_batch_usage`]). An empty batch makes
    /// no call. A repository that fails alone (gone, hidden) has its own error in the answer; a
    /// failure of the whole query (rate limit, refused token) is the call's error.
    fn list_issue_links_batch(
        &self,
        queries: Vec<LinksBatchItem>,
    ) -> BoxFuture<'_, Result<Metered<LinksBatch>, GithubError>>;

    /// The latest `x-ratelimit-*` reading of each limit, from any answer so far (failed ones
    /// included). Empty until the first answer. Costs nothing: no call is made.
    fn rate_limits(&self) -> Vec<RateReading>;

    /// What calls that answered an error spent, which their error cannot carry (the id lookups
    /// of a label or assignee write): each point is handed out once, for the Budget to count.
    fn take_unreported_usage(&self) -> Usage;

    /// Sets or clears a single-select field of a Project item, and answers the item as it is
    /// now, with every field the cache keeps (ADR-0005 point 3): the Sender writes it to the
    /// cache and never reads the item again. [`MUTATION_POINTS`] GraphQL points.
    fn set_item_field(
        &self,
        change: ItemFieldChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteProjectItem>, GithubError>>;

    /// Changes an issue's title or body and answers the issue with every field the cache keeps.
    /// [`MUTATION_POINTS`] GraphQL points.
    fn edit_issue(
        &self,
        edit: IssueEdit,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>>;

    /// Closes (`closeIssue`, as completed) or reopens (`reopenIssue`) an issue and answers it with
    /// every field the cache keeps. [`MUTATION_POINTS`] GraphQL points.
    fn set_issue_state(
        &self,
        issue_id: String,
        state: IssueState,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>>;

    /// Available labels and assignable users of `repo`. 1 GraphQL point the first time; cached
    /// in memory per run thereafter.
    fn list_repo_options(
        &self,
        repo: RepoRef,
    ) -> BoxFuture<'_, Result<Metered<RepoIssueOptions>, GithubError>>;

    /// Adds labels to an issue without touching its other labels, and answers the issue with
    /// every field the cache keeps (ADR-0005 point 3). [`MUTATION_POINTS`] GraphQL points, plus
    /// resolving repository labels once per run if not cached yet.
    fn add_issue_labels(
        &self,
        change: IssueLabelChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>>;

    /// Removes labels from an issue without touching its other labels, and answers the issue with
    /// every field the cache keeps. [`MUTATION_POINTS`] GraphQL points.
    fn remove_issue_labels(
        &self,
        change: IssueLabelChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>>;

    /// Adds assignees to an issue without touching its other assignees, and answers the issue
    /// with every field the cache keeps. [`MUTATION_POINTS`] GraphQL points, plus resolving user
    /// ids once per run if not cached yet.
    fn add_issue_assignees(
        &self,
        change: IssueAssigneeChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>>;

    /// Removes assignees from an issue without touching its other assignees, and answers the
    /// issue with every field the cache keeps. [`MUTATION_POINTS`] GraphQL points.
    fn remove_issue_assignees(
        &self,
        change: IssueAssigneeChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>>;

    /// Sends several issue label/assignee mutations (`addLabelsToLabelable`,
    /// `removeLabelsFromLabelable`, `addAssigneesToAssignable`, `removeAssigneesFromAssignable`)
    /// as aliases in one GraphQL request. Costs [`MUTATION_POINTS`] (1 primary point and 1
    /// content-generating request) regardless of batch size, plus any one-time id lookups.
    ///
    /// A request-level failure (`Network`, `NoAnswer`, `RateLimited`, `Unauthorized`, HTTP 5xx)
    /// returns `Err`; otherwise each entry in the returned `Vec` matches the input at the same
    /// index (`Ok(issue)` or `Err(per_alias_error)`).
    fn batch_issue_writes(
        &self,
        mutations: Vec<BatchIssueMutation>,
    ) -> BoxFuture<'_, Result<Metered<BatchIssueResults>, GithubError>>;

    /// Sets one thing of an issue's planning and answers the issue with every field the cache
    /// keeps. [`MUTATION_POINTS`] GraphQL points.
    fn set_issue_planning(
        &self,
        change: IssuePlanningChange,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>>;

    /// What each of `repos` offers to plan with: its statuses and its owner's Priority and
    /// Effort fields, in one aliased GraphQL query for 1 point whatever the number of
    /// repositories. A repository GitHub does not show is left out of the answer.
    fn list_planning(
        &self,
        repos: Vec<RepoRef>,
    ) -> BoxFuture<'_, Result<Metered<Vec<RepoPlanning>>, GithubError>>;

    /// Creates an issue and answers it with every field the cache keeps. Not idempotent: GitHub
    /// has no idempotency key. [`MUTATION_POINTS`] GraphQL points, plus what finding the
    /// repository's id costs the first time.
    fn create_issue(
        &self,
        new: NewIssue,
    ) -> BoxFuture<'_, Result<Metered<RemoteIssue>, GithubError>>;

    /// Adds an issue to a Project and answers the item with every field the cache keeps.
    /// [`MUTATION_POINTS`] GraphQL points.
    fn add_to_project(
        &self,
        add: ProjectAdd,
    ) -> BoxFuture<'_, Result<Metered<RemoteProjectItem>, GithubError>>;

    /// Sends several Project item mutations (`addProjectV2ItemById`,
    /// `updateProjectV2ItemFieldValue`, `clearProjectV2ItemFieldValue`) as aliases in one GraphQL
    /// request. Costs [`MUTATION_POINTS`] (1 primary point and 1 content-generating request)
    /// regardless of batch size (api-proof.md › Aliased mutations).
    ///
    /// A request-level failure (`Network`, `NoAnswer`, `RateLimited`, `Unauthorized`, HTTP 5xx)
    /// returns `Err`; otherwise each entry in the returned `Vec` matches the input at the same
    /// index (`Ok(item)` or `Err(per_alias_error)`).
    fn batch_project_item_writes(
        &self,
        mutations: Vec<BatchItemMutation>,
    ) -> BoxFuture<'_, Result<Metered<BatchItemResults>, GithubError>>;

    /// The issue a create left without an answer, if GitHub shows it. 1 REST request (the
    /// newest issues by the signed-in user), plus finding the user's login the first time.
    fn find_created_issue(
        &self,
        query: CreatedIssueQuery,
    ) -> BoxFuture<'_, Result<Metered<Option<RemoteIssue>>, GithubError>>;

    /// Posts a comment and answers it with every column the cache keeps, plus the issue's new
    /// `updatedAt`. [`MUTATION_POINTS`]. Not idempotent: GitHub has no idempotency key, so a
    /// lost answer ([`GithubError::NoAnswer`]) is looked up, never resent blindly.
    fn add_comment(
        &self,
        comment: NewComment,
    ) -> BoxFuture<'_, Result<Metered<PostedComment>, GithubError>>;

    /// Replaces a comment's body and answers the comment as it is now. [`MUTATION_POINTS`].
    fn update_comment(
        &self,
        edit: CommentEdit,
    ) -> BoxFuture<'_, Result<Metered<Comment>, GithubError>>;

    /// Deletes a comment; GitHub answers nothing more. `NotFound` when it is gone already.
    /// [`MUTATION_POINTS`].
    fn delete_comment(&self, comment_id: String)
    -> BoxFuture<'_, Result<Metered<()>, GithubError>>;

    /// One issue's comments since a time. 1 REST request.
    fn list_comments_of_issue(
        &self,
        query: IssueCommentsQuery,
    ) -> BoxFuture<'_, Result<Metered<Vec<Comment>>, GithubError>>;

    /// Creates a Project and answers it with its fields and repositories. Not idempotent: a
    /// second call makes a second Project. [`MUTATION_POINTS`], plus finding the user's and the
    /// repository's ids the first time.
    fn create_project(
        &self,
        new: NewProject,
    ) -> BoxFuture<'_, Result<Metered<CreatedProject>, GithubError>>;

    /// Replaces a single-select field's options and answers the field as it is now.
    /// [`MUTATION_POINTS`].
    fn set_field_options(
        &self,
        change: FieldOptions,
    ) -> BoxFuture<'_, Result<Metered<ProjectField>, GithubError>>;

    /// Adds a field to a Project and answers it. Not idempotent. [`MUTATION_POINTS`].
    fn create_field(
        &self,
        new: NewField,
    ) -> BoxFuture<'_, Result<Metered<ProjectField>, GithubError>>;

    /// Sets a Project's readme and answers it as GitHub holds it (empty when cleared).
    /// [`MUTATION_POINTS`].
    fn set_project_readme(
        &self,
        change: ReadmeChange,
    ) -> BoxFuture<'_, Result<Metered<String>, GithubError>>;

    /// Links a repository to a Project and answers the repository. [`MUTATION_POINTS`], plus
    /// finding the repository's id the first time.
    fn link_repository(
        &self,
        link: RepositoryLink,
    ) -> BoxFuture<'_, Result<Metered<RepoRef>, GithubError>>;

    /// The Project a create left without an answer, if GitHub shows it. 1 GraphQL point.
    fn find_created_project(
        &self,
        query: CreatedProjectQuery,
    ) -> BoxFuture<'_, Result<Metered<Option<CreatedProject>>, GithubError>>;

    /// A Project's title, fields and repositories as they are now, to look up a field whose
    /// create lost its answer. `None` when the Project is gone. 1 GraphQL point.
    fn read_project(
        &self,
        project_id: String,
    ) -> BoxFuture<'_, Result<Metered<Option<RemoteProject>>, GithubError>>;

    /// `GET /notifications?all=true&per_page=50&page=N` with `If-None-Match` (Milestone 8).
    /// Returns `304` at 0 cost when unchanged, and always reports `X-Poll-Interval` when present.
    fn list_notifications(
        &self,
        query: NotificationsQuery,
    ) -> BoxFuture<'_, Result<Metered<NotificationsResponse>, GithubError>>;

    /// `PATCH /notifications/threads/{id}` expecting `205 Reset Content` (1 REST request).
    fn mark_notification_read(
        &self,
        thread_id: &str,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>>;

    /// `DELETE /notifications/threads/{id}` ("Mark a thread as done") expecting `204 No Content`
    /// (1 REST request). The thread leaves GitHub's inbox until new activity brings it back.
    fn mark_notification_done(
        &self,
        thread_id: &str,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>>;

    // --- Milestone 10: Releases, tags, milestones, comparison and notes ---

    /// One page of repository releases (drafts and published), with `If-None-Match` ETag support.
    fn list_releases(
        &self,
        query: ReleasesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<ReleasesPage>>, GithubError>>;

    /// One page of repository tags resolved to commit OIDs, with `If-None-Match` ETag support.
    fn list_tags(
        &self,
        query: TagsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<TagsPage>>, GithubError>>;

    /// One page of repository milestones, with `If-None-Match` ETag support.
    fn list_milestones(
        &self,
        query: MilestonesQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<MilestonesPage>>, GithubError>>;

    /// Compares commits reachable from `target_oid` absent from `base_oid` (or reachable through
    /// `target_oid` when `base_oid` is `None`), resolving merged PRs and linked closed issues
    /// independently of any M7 cache.
    fn compare_release_commits(
        &self,
        query: CompareCommitsQuery,
    ) -> BoxFuture<'_, Result<Metered<CompareCommitsResult>, GithubError>>;

    /// Candidate issues and pull requests belonging to a GitHub milestone.
    fn list_milestone_candidates(
        &self,
        query: MilestoneCandidatesQuery,
    ) -> BoxFuture<'_, Result<Metered<Vec<crate::releases::MilestoneCandidate>>, GithubError>>;

    /// `POST /repos/{owner}/{repo}/releases/generate-notes`.
    fn generate_release_notes(
        &self,
        input: GenerateNotesInput,
    ) -> BoxFuture<'_, Result<Metered<GeneratedNotesResponse>, GithubError>>;

    /// Creates a remote draft release (`draft=true`) and returns the full release object.
    /// Not idempotent: a lost answer (`NoAnswer`) is reconciled against visible releases.
    fn create_release_draft(
        &self,
        draft: NewReleaseDraft,
    ) -> BoxFuture<'_, Result<Metered<crate::releases::RemoteRelease>, GithubError>>;

    /// Patches only the supplied fields of a release (edit or publish with `draft=Some(false)`)
    /// and returns the full release object.
    fn update_release(
        &self,
        patch: ReleasePatch,
    ) -> BoxFuture<'_, Result<Metered<crate::releases::RemoteRelease>, GithubError>>;

    /// Reads a single release by numeric `database_id` to reconcile an uncertain publish.
    fn get_release(
        &self,
        repo: RepoRef,
        database_id: u64,
    ) -> BoxFuture<'_, Result<Metered<Option<crate::releases::RemoteRelease>>, GithubError>>;

    // ---- Actions (milestone 9) ----

    /// `GET /repos/{owner}/{repo}/actions/workflows?per_page=100&page=…` with `If-None-Match`.
    fn list_workflows(
        &self,
        query: WorkflowsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<WorkflowsPage>>, GithubError>>;

    /// `GET /repos/{owner}/{repo}/actions/runs` (optionally scoped to a workflow or active status)
    /// with `If-None-Match`.
    fn list_workflow_runs(
        &self,
        query: WorkflowRunsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<WorkflowRunsPage>>, GithubError>>;

    /// `GET /repos/{owner}/{repo}/actions/runs/{run_id}` to follow a known active run to terminal.
    fn get_workflow_run(
        &self,
        repo: RepoRef,
        run_id: u64,
    ) -> BoxFuture<'_, Result<Metered<WorkflowRun>, GithubError>>;

    /// `GET /repos/{owner}/{repo}/actions/runs/{run_id}/attempts/{attempt}/jobs?per_page=100&page=…`
    /// with `If-None-Match` (a `304` is free).
    fn list_run_jobs(
        &self,
        query: RunJobsQuery,
    ) -> BoxFuture<'_, Result<Metered<Conditional<RunJobsPage>>, GithubError>>;

    /// `GET /repos/{owner}/{repo}/contents/{path}?ref={git_ref}` returning raw workflow YAML text.
    fn get_workflow_file(
        &self,
        repo: RepoRef,
        path: String,
        git_ref: String,
    ) -> BoxFuture<'_, Result<Metered<String>, GithubError>>;

    /// `POST /repos/{owner}/{repo}/actions/workflows/{workflow_id}/dispatches` (expects `204`).
    fn dispatch_workflow(
        &self,
        dispatch: WorkflowDispatchCall,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>>;

    /// `POST /repos/{owner}/{repo}/actions/runs/{run_id}/rerun` or `rerun-failed-jobs` (`201`).
    fn rerun_workflow_run(
        &self,
        rerun: RerunWorkflowCall,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>>;

    /// `POST /repos/{owner}/{repo}/actions/runs/{run_id}/cancel` (`202`).
    fn cancel_workflow_run(
        &self,
        repo: RepoRef,
        run_id: u64,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>>;

    /// Step 1 of bounded job log tail: `GET /repos/{owner}/{repo}/actions/jobs/{job_id}/logs`
    /// without following redirects, returning the transient signed URL from `Location`.
    fn get_job_log_redirect(
        &self,
        repo: RepoRef,
        job_id: u64,
    ) -> BoxFuture<'_, Result<Metered<String>, GithubError>>;

    /// Step 2 of bounded job log tail: `HEAD` on the transient signed URL (no GitHub credentials).
    fn head_signed_url(
        &self,
        signed_url: String,
    ) -> BoxFuture<'_, Result<SignedHeadResponse, GithubError>>;

    /// Step 3 of bounded job log tail: `GET` with explicit `Range: bytes=start-end` on the
    /// transient signed URL (no GitHub credentials), capped at `max_bytes`.
    fn get_signed_url_range(
        &self,
        signed_url: String,
        start: u64,
        end: u64,
        max_bytes: u64,
    ) -> BoxFuture<'_, Result<SignedRangeResponse, GithubError>>;

    /// Whether any pull request of `repo` changed since `etag`: REST `GET
    /// /repos/{owner}/{repo}/pulls?state=all&sort=updated&direction=desc&per_page=1` with
    /// `If-None-Match`. Its `ETag` follows the most recently updated pull request, so every
    /// change that moves a pull request's `updated_at` moves it; check runs do not
    /// (api-proof.md › Part 2). 1 REST request, nothing on `304`.
    fn probe_pull_requests(
        &self,
        repo: RepoRef,
        etag: Option<String>,
    ) -> BoxFuture<'_, Result<Metered<Conditional<()>>, GithubError>>;

    /// One page of pull requests ordered by descending `UPDATED_AT`, with light rollup state.
    fn list_pull_requests(
        &self,
        query: PullRequestsQuery,
    ) -> BoxFuture<'_, Result<Metered<PullRequestsPage>, GithubError>>;

    /// Reads current head OID, light rollup, and check contexts for the given open PR IDs.
    fn read_pr_head_checks(
        &self,
        pr_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<Metered<Vec<PrHeadChecks>>, GithubError>>;

    /// Reads one page of a PR detail collection (reviews, comments, timeline, files, or checks).
    fn read_pr_detail_collection(
        &self,
        query: PrDetailQuery,
    ) -> BoxFuture<'_, Result<Metered<PrDetailCollectionPage>, GithubError>>;

    /// Minimal Actions job lookup for failed step names (`GET /repos/{o}/{r}/actions/jobs/{id}`).
    fn read_actions_job_steps(
        &self,
        job: crate::prs::ActionsJobRef,
    ) -> BoxFuture<'_, Result<Metered<Vec<crate::prs::FailedStep>>, GithubError>>;

    /// Posts a conversation comment on a pull request. Not idempotent.
    fn add_pr_comment(
        &self,
        pr_id: String,
        body: String,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::PrComment>, GithubError>>;

    /// Submits an APPROVE or REQUEST_CHANGES review against a reviewed commit OID.
    fn submit_pr_review(
        &self,
        review: NewPrReview,
    ) -> BoxFuture<'_, Result<Metered<SubmittedPrReview>, GithubError>>;

    /// Converts a PR to draft or marks it ready for review.
    fn set_pr_draft(
        &self,
        pr_id: String,
        is_draft: bool,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::RemotePullRequest>, GithubError>>;

    /// Retries failed jobs of an Actions workflow run (`POST /repos/{o}/{r}/actions/runs/{id}/rerun-failed-jobs`).
    fn rerun_failed_actions_jobs(
        &self,
        repo: RepoRef,
        run_id: u64,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>>;

    /// Requests a re-run of a supported check suite (`POST /repos/{o}/{r}/check-suites/{id}/rerequest`).
    fn rerequest_check_suite(
        &self,
        repo: RepoRef,
        check_suite_id: u64,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>>;

    /// Merges a pull request with `expected_head_oid` precondition and merge method.
    fn merge_pr(
        &self,
        req: MergePrRequest,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::RemotePullRequest>, GithubError>>;

    /// Deletes a merged PR's head branch ref (`deleteRef`).
    fn delete_pr_branch(
        &self,
        req: DeleteRefRequest,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>>;

    /// Requests a review from one user
    /// (`POST /repos/{o}/{r}/pulls/{n}/requested_reviewers`, one REST request). Answers the
    /// reviewer as GitHub lists it, with its avatar when GitHub gives one.
    fn request_pr_reviewer(
        &self,
        repo: RepoRef,
        number: u64,
        reviewer_login: String,
    ) -> BoxFuture<'_, Result<Metered<crate::prs::RequestedReviewer>, GithubError>>;

    // ---- Files in a repository (the projects sync file, ADR-0013) ----

    /// Whether `repo` exists for the user, whether it is private and whether they may write to
    /// it: REST `GET /repos/{owner}/{repo}`, 1 request. `NotFound` when it does not exist or the
    /// token cannot see it.
    fn repository_access(
        &self,
        repo: RepoRef,
    ) -> BoxFuture<'_, Result<Metered<RepoAccess>, GithubError>>;

    /// Creates a private repository named `name` under the signed-in user, with a README: REST
    /// `POST /user/repos`, 1 request. Not idempotent: a lost answer ([`GithubError::NoAnswer`])
    /// is looked up with [`Github::repository_access`], never sent again blindly.
    fn create_private_repository(
        &self,
        name: String,
    ) -> BoxFuture<'_, Result<Metered<RepoRef>, GithubError>>;

    /// Reads a file of the default branch. 1 REST request, nothing on `304`.
    fn read_file(&self, query: FileQuery) -> BoxFuture<'_, Result<Metered<FileRead>, GithubError>>;

    /// Writes a file of the default branch with the `sha` it replaces. 1 REST request; it counts
    /// as a write for the secondary limits.
    fn write_file(
        &self,
        write: FileWrite,
    ) -> BoxFuture<'_, Result<Metered<FileWritten>, GithubError>>;
}

/// Notifications per page of `GET /notifications`.
pub const NOTIFICATIONS_PER_PAGE: usize = 50;

/// `GET /notifications?all=true&per_page=50&page=N`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationsQuery {
    pub all: bool,
    /// From 1.
    pub page: u32,
    /// Sent as `If-None-Match`.
    pub etag: Option<String>,
}

/// One page of GitHub notification threads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationsPage {
    pub threads: Vec<crate::inbox::RemoteNotification>,
    pub has_next: bool,
    pub last_page: Option<u32>,
}

/// Response of [`Github::list_notifications`], including `X-Poll-Interval` on both 200 and 304.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationsResponse {
    pub outcome: Conditional<NotificationsPage>,
    pub poll_interval_secs: Option<u64>,
}

/// Workflows per page for REST Actions listing.
pub const ACTIONS_PER_PAGE: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowsQuery {
    pub repo: RepoRef,
    pub page: u32,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowsPage {
    pub workflows: Vec<Workflow>,
    pub has_next: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRunsQuery {
    pub repo: RepoRef,
    pub workflow_id: Option<u64>,
    /// Optional status filter (`"in_progress"` or `"queued"`).
    pub status: Option<String>,
    pub page: u32,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRunsPage {
    pub runs: Vec<WorkflowRun>,
    pub has_next: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunJobsQuery {
    pub repo: RepoRef,
    pub run_id: u64,
    pub attempt: u32,
    pub page: u32,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunJobsPage {
    pub jobs: Vec<WorkflowJob>,
    pub has_next: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowDispatchCall {
    pub repo: RepoRef,
    pub workflow_id: u64,
    pub git_ref: String,
    pub inputs: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RerunWorkflowCall {
    pub repo: RepoRef,
    pub run_id: u64,
    pub failed_only: bool,
}

/// Answer to `HEAD` on a transient signed log URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignedHeadResponse {
    Ok { content_length: Option<u64> },
    Expired,
    NotFound,
}

/// Answer to `GET` with `Range: bytes=start-end` on a transient signed log URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignedRangeResponse {
    Partial {
        bytes: Vec<u8>,
        content_range: Option<String>,
    },
    /// Server returned `200 OK` (ignored `Range` header); body was not downloaded.
    IgnoredRange,
    Expired,
    NotFound,
}
