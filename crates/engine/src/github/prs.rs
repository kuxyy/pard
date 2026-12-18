//! Request and response types for pull request reads, checks, job steps, and PR writes.

use crate::model::RepoRef;
use crate::prs::{
    CheckContext, CheckRollupState, MergeMethod, PrComment, PrDetailCollection, PrFile, PrReview,
    PrTimelineEvent, RemotePullRequest, ReviewDecision, ReviewEvent,
};

/// Default page size for GraphQL PR list reads. Falls back to `PR_FALLBACK_PER_PAGE` on 502/504.
pub const PR_DEFAULT_PER_PAGE: u32 = 50;

/// The most PR details one batched query reads. Measured against the real GitHub
/// (api-proof.md): 20 PRs cost one GraphQL point and 30 cost two, but a bigger batch answers in
/// seconds, so a batch stays at ten.
pub const PR_DETAILS_PER_BATCH: usize = 10;
pub const PR_FALLBACK_PER_PAGE: u32 = 20;

/// GraphQL `repository { pullRequests(first: per_page, after, orderBy: { field: UPDATED_AT, direction: DESC }) }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestsQuery {
    pub repo: RepoRef,
    pub per_page: u32,
    pub after: Option<String>,
}

/// One page of pull requests, newest `updated_at` first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullRequestsPage {
    pub prs: Vec<RemotePullRequest>,
    pub end_cursor: Option<String>,
}

/// Current head OID, light rollup state, and check contexts for one open PR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrHeadChecks {
    pub pr_id: String,
    pub repo: RepoRef,
    pub head_oid: String,
    pub check_rollup: CheckRollupState,
    pub checks: Vec<CheckContext>,
}

/// On-demand paged query for one collection of a PR's detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrDetailQuery {
    pub pr_id: String,
    pub repo: RepoRef,
    pub pr_number: u64,
    pub collection: PrDetailCollection,
    pub after: Option<String>,
}

/// The first page of every collection of a PR's detail, in one query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrDetailAllQuery {
    pub pr_id: String,
    pub repo: RepoRef,
    pub pr_number: u64,
}

/// What `PrDetailAllQuery` read: one page per collection, in `PrDetailCollection::ALL` order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrDetailAll {
    pub pages: Vec<(PrDetailCollection, PrDetailCollectionPage)>,
}

/// What a batched read answers: each PR's details, by `node_id`.
pub type PrDetailsBatch = Vec<(String, PrDetailAll)>;

/// One page of a PR detail collection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrDetailCollectionPage {
    pub body: Option<String>,
    pub closing_issue_ids: Option<Vec<String>>,
    pub head_oid: String,
    pub reviews: Vec<PrReview>,
    pub comments: Vec<PrComment>,
    pub timeline: Vec<PrTimelineEvent>,
    pub files: Vec<PrFile>,
    pub checks: Vec<CheckContext>,
    pub end_cursor: Option<String>,
}

/// Input for `addPullRequestReview`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPrReview {
    pub pr_id: String,
    pub head_oid: String,
    pub event: ReviewEvent,
    pub body: String,
}

/// Result of `addPullRequestReview`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmittedPrReview {
    pub review: PrReview,
    pub review_decision: Option<ReviewDecision>,
}

/// Input for `mergePullRequest` with head precondition and merge method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePrRequest {
    pub pr_id: String,
    pub expected_head_oid: String,
    pub method: MergeMethod,
}

/// Input for `deleteRef` on a merged PR's source branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteRefRequest {
    pub repo: RepoRef,
    pub ref_id: String,
    pub ref_name: String,
}
