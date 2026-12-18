//! Real GitHub GraphQL and REST calls and pure parsers for Milestone 7 (PRs and checks).

use reqwest::{StatusCode, header};
use serde::Deserialize;

use super::{
    API, API_VERSION, Answer, RealGithub, USER_AGENT, comment_writes, error_for, header_text,
    read_graphql, releases::repo_path, send,
};
use crate::github::{
    Conditional, DeleteRefRequest, GithubError, MUTATION_POINTS, MergePrRequest, Metered,
    NewPrReview, PrDetailAll, PrDetailAllQuery, PrDetailCollectionPage, PrDetailQuery,
    PrDetailsBatch, PrEdit, PrHeadChecks, PullRequestsPage, PullRequestsQuery, SubmittedPrReview,
    Usage,
};
use crate::model::{Label, RepoRef};
use crate::prs::{
    ActionsJobRef, CheckContext, CheckKind, CheckRetryCapability, CheckRollupState, CheckStepInfo,
    EditedPullRequest, FailedStep, MergeEligibility, MergeMethod, PrAuthor, PrComment,
    PrDetailCollection, PrFile, PrReview, PrState, PrTimelineEvent, RemotePullRequest,
    RequestedReviewer, ReviewDecision, ReviewState, check_run_context_key, status_context_key,
};

const PR_SUMMARY_FIELDS: &str = "
  id number title body state isDraft url createdAt updatedAt mergedAt closedAt
  headRefOid headRefName baseRefName
  headRef { id }
  headRepository { id nameWithOwner defaultBranchRef { name } }
  author { __typename login avatarUrl }
  labels(first: 20) { nodes { name color } }
  reviewDecision mergeable mergeStateStatus
  reviewRequests(first: 10) {
    nodes {
      requestedReviewer {
        __typename
        ... on User { login avatarUrl }
        ... on Team { slug avatarUrl }
      }
    }
  }
  closingIssuesReferences(first: 10) { nodes { id } }
  commits(last: 1) {
    nodes {
      commit {
        oid
        statusCheckRollup { state }
      }
    }
  }
";

const LIST_PRS_QUERY: &str =
    "query($owner: String!, $name: String!, $first: Int!, $after: String) {
  rateLimit { cost }
  repository(owner: $owner, name: $name) {
    id
    mergeCommitAllowed
    squashMergeAllowed
    rebaseMergeAllowed
    pullRequests(first: $first, after: $after, orderBy: { field: UPDATED_AT, direction: DESC }) {
      pageInfo { hasNextPage endCursor }
      nodes { PR_SUMMARY_FIELDS }
    }
  }
}";

const CHECK_CONTEXTS_FRAGMENT: &str = "
  ... on CheckRun {
    __typename
    id
    databaseId
    name
    status
    conclusion
    detailsUrl
    completedAt
    startedAt
    checkSuite {
      databaseId
      app { name slug }
      workflowRun { databaseId }
    }
  }
  ... on StatusContext {
    __typename
    id
    context
    state
    targetUrl
    createdAt
    creator { login }
  }
";

const PR_HEAD_CHECKS_QUERY: &str = "query($ids: [ID!]!) {
  rateLimit { cost }
  nodes(ids: $ids) {
    ... on PullRequest {
      id
      repository { nameWithOwner }
      headRefOid
      commits(last: 1) {
        nodes {
          commit {
            oid
            statusCheckRollup {
              state
              contexts(first: 50) {
                nodes { CHECK_CONTEXTS_FRAGMENT }
              }
            }
          }
        }
      }
    }
  }
}";

const CONVERT_TO_DRAFT_MUTATION: &str = "mutation($id: ID!) {
  answer: convertPullRequestToDraft(input: { pullRequestId: $id }) {
    pullRequest { PR_SUMMARY_FIELDS repository { id nameWithOwner mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed } }
  }
}";

const MARK_READY_MUTATION: &str = "mutation($id: ID!) {
  answer: markPullRequestReadyForReview(input: { pullRequestId: $id }) {
    pullRequest { PR_SUMMARY_FIELDS repository { id nameWithOwner mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed } }
  }
}";

const MERGE_PR_MUTATION: &str = "mutation($id: ID!, $oid: GitObjectID!, $method: PullRequestMergeMethod!) {
  answer: mergePullRequest(input: { pullRequestId: $id, expectedHeadOid: $oid, mergeMethod: $method }) {
    pullRequest { PR_SUMMARY_FIELDS repository { id nameWithOwner mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed } }
  }
}";

/// `updatePullRequest`: the two texts and `updatedAt` come back, whichever was sent.
const UPDATE_PR_MUTATION: &str = "mutation($input: UpdatePullRequestInput!) {
  answer: updatePullRequest(input: $input) { pullRequest { id title body updatedAt } }
}";

const ADD_REVIEW_MUTATION: &str = "mutation($id: ID!, $oid: GitObjectID!, $event: PullRequestReviewEvent!, $body: String) {
  answer: addPullRequestReview(input: { pullRequestId: $id, commitOID: $oid, event: $event, body: $body }) {
    pullRequestReview {
      id state body submittedAt
      commit { oid }
      author { __typename login avatarUrl }
      pullRequest { reviewDecision }
    }
  }
}";

const ADD_PR_COMMENT_MUTATION: &str = "mutation($subject: ID!, $body: String!) {
  answer: addComment(input: { subjectId: $subject, body: $body }) {
    commentEdge {
      node {
        id databaseId body createdAt updatedAt
        author { login avatarUrl }
      }
    }
    subject {
      ... on PullRequest { id number repository { nameWithOwner } }
    }
  }
}";

const DELETE_REF_MUTATION: &str = "mutation($refId: ID!) {
  answer: deleteRef(input: { refId: $refId }) { clientMutationId }
}";

/// The REST list a pull request probe asks for: only the most recently updated pull request,
/// so the answer is small and its `ETag` moves with any pull request's `updated_at`.
fn pulls_probe_path(repo: &RepoRef) -> String {
    format!(
        "{}/pulls?state=all&sort=updated&direction=desc&per_page=1",
        repo_path(repo)
    )
}

/// Reads a pull request probe's answer: `304` is free, a success costs 1 REST request and
/// brings the new `ETag`, anything else is [`error_for`].
fn probe_answer(answer: &Answer, what: &str) -> Result<Metered<Conditional<()>>, GithubError> {
    if answer.status == StatusCode::NOT_MODIFIED {
        return Ok(Metered {
            value: Conditional::NotModified,
            usage: Usage::NONE,
        });
    }
    if !answer.status.is_success() {
        return Err(error_for(answer.status, &answer.headers, what));
    }
    Ok(Metered {
        value: Conditional::Modified {
            value: (),
            etag: header_text(&answer.headers, "etag").map(str::to_string),
        },
        usage: Usage::rest(1),
    })
}

impl RealGithub {
    pub(super) async fn probe_pull_requests_impl(
        &self,
        repo: RepoRef,
        etag: Option<String>,
    ) -> Result<Metered<Conditional<()>>, GithubError> {
        let answer = self
            .rest_get(&pulls_probe_path(&repo), etag.as_deref())
            .await?;
        probe_answer(&answer, &format!("pull requests of {}", repo.full_name()))
    }

    pub(super) async fn list_pull_requests_impl(
        &self,
        query: PullRequestsQuery,
    ) -> Result<Metered<PullRequestsPage>, GithubError> {
        let gql = LIST_PRS_QUERY.replace("PR_SUMMARY_FIELDS", PR_SUMMARY_FIELDS);
        let vars = serde_json::json!({
            "owner": query.repo.owner,
            "name": query.repo.name,
            "first": query.per_page,
            "after": query.after,
        });
        let answer = self.graphql(&gql, vars).await?;
        if matches!(
            answer.status,
            StatusCode::BAD_GATEWAY | StatusCode::GATEWAY_TIMEOUT
        ) {
            return Err(GithubError::GatewayTimeout(format!(
                "HTTP {} listing PRs of {}",
                answer.status.as_u16(),
                query.repo.full_name()
            )));
        }
        read_graphql(&answer, &query.repo.full_name(), |body| {
            parse_pr_list_page(body, &query.repo)
        })
    }

    pub(super) async fn read_pr_head_checks_impl(
        &self,
        pr_ids: Vec<String>,
    ) -> Result<Metered<Vec<PrHeadChecks>>, GithubError> {
        if pr_ids.is_empty() {
            return Ok(Metered {
                value: Vec::new(),
                usage: Usage::NONE,
            });
        }
        let gql = PR_HEAD_CHECKS_QUERY.replace("CHECK_CONTEXTS_FRAGMENT", CHECK_CONTEXTS_FRAGMENT);
        let vars = serde_json::json!({ "ids": pr_ids });
        let answer = self.graphql(&gql, vars).await?;
        read_graphql(&answer, "pr_head_checks", parse_head_checks_response)
    }

    pub(super) async fn read_pr_detail_collection_impl(
        &self,
        query: PrDetailQuery,
    ) -> Result<Metered<PrDetailCollectionPage>, GithubError> {
        let gql = detail_query_for(query.collection);
        let vars = serde_json::json!({
            "id": query.pr_id,
            "after": query.after,
        });
        let answer = self.graphql(&gql, vars).await?;
        read_graphql(&answer, &query.pr_id, |body| {
            parse_detail_collection_page(body, &query)
        })
    }

    pub(super) async fn read_pr_detail_all_impl(
        &self,
        query: PrDetailAllQuery,
    ) -> Result<Metered<PrDetailAll>, GithubError> {
        let vars = serde_json::json!({ "id": query.pr_id });
        let answer = self.graphql(&detail_query_all(), vars).await?;
        read_graphql(&answer, &query.pr_id, |body| {
            let mut pages = Vec::new();
            let mut usage = Usage::NONE;
            for collection in PrDetailCollection::ALL {
                let one = PrDetailQuery {
                    pr_id: query.pr_id.clone(),
                    repo: query.repo.clone(),
                    pr_number: query.pr_number,
                    collection,
                    after: None,
                };
                let metered = parse_detail_collection_page(body, &one)?;
                // The one query was billed once.
                if pages.is_empty() {
                    usage = metered.usage;
                }
                pages.push((collection, metered.value));
            }
            Ok(Metered {
                value: PrDetailAll { pages },
                usage,
            })
        })
    }

    pub(super) async fn read_pr_details_batch_impl(
        &self,
        queries: Vec<PrDetailAllQuery>,
    ) -> Result<Metered<PrDetailsBatch>, GithubError> {
        if queries.is_empty() {
            return Ok(Metered {
                value: Vec::new(),
                usage: Usage::NONE,
            });
        }
        let vars =
            serde_json::json!({ "ids": queries.iter().map(|q| &q.pr_id).collect::<Vec<_>>() });
        let answer = self.graphql(&detail_batch_query(), vars).await?;
        read_graphql(&answer, "pr_details_batch", |body| {
            parse_details_batch(body, &queries)
        })
    }

    pub(super) async fn read_actions_job_steps_impl(
        &self,
        job: ActionsJobRef,
    ) -> Result<Metered<Vec<FailedStep>>, GithubError> {
        let url = format!(
            "{API}/repos/{}/{}/actions/jobs/{}",
            job.repo.owner, job.repo.name, job.job_id
        );
        let request = self
            .http
            .get(&url)
            .bearer_auth(self.token())
            .header(header::USER_AGENT, USER_AGENT)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION);
        let answer = send(request).await?;
        self.observe(&answer);
        check_rest_status(&answer, &url)?;
        let steps = parse_job_failed_steps(&answer.body)?;
        Ok(Metered {
            value: steps,
            usage: Usage::rest(1),
        })
    }

    pub(super) async fn add_pr_comment_impl(
        &self,
        pr_id: String,
        body: String,
    ) -> Result<Metered<PrComment>, GithubError> {
        let vars = serde_json::json!({ "subject": pr_id, "body": body });
        let answer = self.graphql_write(ADD_PR_COMMENT_MUTATION, vars).await?;
        comment_writes::read_write(&answer, "addComment", |text| {
            parse_add_pr_comment(text, &pr_id)
        })
    }

    pub(super) async fn submit_pr_review_impl(
        &self,
        review: NewPrReview,
    ) -> Result<Metered<SubmittedPrReview>, GithubError> {
        let vars = serde_json::json!({
            "id": review.pr_id,
            "oid": review.head_oid,
            "event": review.event.graphql_str(),
            "body": review.body,
        });
        let answer = self.graphql_write(ADD_REVIEW_MUTATION, vars).await?;
        comment_writes::read_write(&answer, "addPullRequestReview", |text| {
            parse_submitted_review(text, &review.pr_id)
        })
    }

    pub(super) async fn edit_pr_impl(
        &self,
        edit: PrEdit,
    ) -> Result<Metered<EditedPullRequest>, GithubError> {
        let (query, variables) = edit_pr_mutation(&edit);
        let answer = self.graphql_write(&query, variables).await?;
        comment_writes::read_write(&answer, &edit.pr_id, |body| {
            parse_edited_pr(body, &edit.pr_id)
        })
    }

    pub(super) async fn set_pr_draft_impl(
        &self,
        pr_id: String,
        is_draft: bool,
    ) -> Result<Metered<RemotePullRequest>, GithubError> {
        let template = if is_draft {
            CONVERT_TO_DRAFT_MUTATION
        } else {
            MARK_READY_MUTATION
        };
        let gql = template.replace("PR_SUMMARY_FIELDS", PR_SUMMARY_FIELDS);
        let vars = serde_json::json!({ "id": pr_id });
        let answer = self.graphql_write(&gql, vars).await?;
        comment_writes::read_write(&answer, "set_pr_draft", parse_single_pr_mutation)
    }

    pub(super) async fn rerequest_check_suite_impl(
        &self,
        repo: RepoRef,
        check_suite_id: u64,
    ) -> Result<Metered<()>, GithubError> {
        let url = format!(
            "{API}/repos/{}/{}/check-suites/{check_suite_id}/rerequest",
            repo.owner, repo.name
        );
        self.rest_post_empty(&url).await
    }

    pub(super) async fn merge_pr_impl(
        &self,
        req: MergePrRequest,
    ) -> Result<Metered<RemotePullRequest>, GithubError> {
        let gql = MERGE_PR_MUTATION.replace("PR_SUMMARY_FIELDS", PR_SUMMARY_FIELDS);
        let vars = serde_json::json!({
            "id": req.pr_id,
            "oid": req.expected_head_oid,
            "method": req.method.graphql_str(),
        });
        let answer = self.graphql_write(&gql, vars).await?;
        comment_writes::read_write(&answer, "mergePullRequest", parse_single_pr_mutation)
    }

    pub(super) async fn delete_pr_branch_impl(
        &self,
        req: DeleteRefRequest,
    ) -> Result<Metered<()>, GithubError> {
        let vars = serde_json::json!({ "refId": req.ref_id });
        let answer = self.graphql_write(DELETE_REF_MUTATION, vars).await?;
        comment_writes::read_write(&answer, "deleteRef", |_text| {
            Ok(Metered {
                value: (),
                usage: Usage::graphql(MUTATION_POINTS),
            })
        })
    }

    async fn rest_post_empty(&self, url: &str) -> Result<Metered<()>, GithubError> {
        self.rest_post(url, None).await?;
        Ok(Metered {
            value: (),
            usage: Usage::rest(1),
        })
    }

    /// `POST /repos/{o}/{r}/pulls/{n}/requested_reviewers` with one user login: one REST
    /// request. GitHub answers the pull request, whose requested reviewers give the avatar.
    pub(super) async fn request_pr_reviewer_impl(
        &self,
        repo: RepoRef,
        number: u64,
        reviewer_login: String,
    ) -> Result<Metered<RequestedReviewer>, GithubError> {
        let url = format!(
            "{API}/repos/{}/{}/pulls/{number}/requested_reviewers",
            repo.owner, repo.name
        );
        let body = serde_json::json!({ "reviewers": [reviewer_login] });
        let answer = self.rest_post(&url, Some(&body)).await?;
        Ok(Metered {
            value: parse_requested_reviewer(&answer.body, &reviewer_login),
            usage: Usage::rest(1),
        })
    }

    /// A REST `POST` (with a JSON body when given) whose answer is a success: a lost answer or a
    /// gateway error is `NoAnswer`, other failures are classified by [`check_rest_status`].
    async fn rest_post(
        &self,
        url: &str,
        json: Option<&serde_json::Value>,
    ) -> Result<Answer, GithubError> {
        let mut request = self
            .http
            .post(url)
            .bearer_auth(self.token())
            .header(header::USER_AGENT, USER_AGENT)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .timeout(std::time::Duration::from_secs(
                comment_writes::WRITE_TIMEOUT_SECS,
            ));
        if let Some(json) = json {
            request = request.json(json);
        }
        let response = request
            .send()
            .await
            .map_err(|e| comment_writes::unanswered(e.is_connect(), e.to_string()))?;
        let status = response.status();
        let headers = response.headers().clone();
        let body = response
            .text()
            .await
            .map_err(|e| GithubError::NoAnswer(e.to_string()))?;
        let answer = Answer {
            status,
            headers,
            body,
        };
        self.observe(&answer);
        if matches!(
            answer.status,
            StatusCode::BAD_GATEWAY | StatusCode::GATEWAY_TIMEOUT
        ) {
            return Err(GithubError::NoAnswer(format!(
                "HTTP {} for {url}",
                answer.status.as_u16()
            )));
        }
        check_rest_status(&answer, url)?;
        Ok(answer)
    }
}

/// The requested reviewer `login` as GitHub's answer to `POST .../requested_reviewers` lists it
/// (the pull request, with `requested_reviewers`). An answer that does not list it still means
/// the request was taken: the login stands alone, without an avatar.
pub(crate) fn parse_requested_reviewer(body: &str, login: &str) -> RequestedReviewer {
    #[derive(Deserialize)]
    struct Pull {
        #[serde(default)]
        requested_reviewers: Vec<User>,
    }
    #[derive(Deserialize)]
    struct User {
        login: String,
        #[serde(default)]
        avatar_url: String,
    }
    serde_json::from_str::<Pull>(body)
        .ok()
        .and_then(|p| {
            p.requested_reviewers
                .into_iter()
                .find(|u| u.login.eq_ignore_ascii_case(login))
        })
        .map_or_else(
            || RequestedReviewer {
                login: login.to_string(),
                avatar_url: String::new(),
                is_team: false,
            },
            |u| RequestedReviewer {
                login: u.login,
                avatar_url: u.avatar_url,
                is_team: false,
            },
        )
}

fn check_rest_status(answer: &Answer, what: &str) -> Result<(), GithubError> {
    if answer.status.is_success() {
        return Ok(());
    }
    match answer.status {
        StatusCode::UNAUTHORIZED => Err(GithubError::Unauthorized),
        StatusCode::NOT_FOUND => Err(GithubError::NotFound(what.to_string())),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            if answer.headers.contains_key("retry-after")
                || answer
                    .headers
                    .get("x-ratelimit-remaining")
                    .and_then(|v| v.to_str().ok())
                    == Some("0")
            {
                let retry_after_secs = answer
                    .headers
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<i64>().ok());
                Err(GithubError::RateLimited {
                    retry_after_secs,
                    reset_at: None,
                })
            } else {
                Err(GithubError::Unexpected(format!(
                    "HTTP {}: {}",
                    answer.status.as_u16(),
                    answer.body
                )))
            }
        }
        StatusCode::UNPROCESSABLE_ENTITY => Err(GithubError::Unexpected(
            rest_refusal_message(&answer.body)
                .unwrap_or_else(|| format!("HTTP 422: {}", answer.body)),
        )),
        _ => Err(GithubError::Unexpected(format!(
            "HTTP {}: {}",
            answer.status.as_u16(),
            answer.body
        ))),
    }
}

/// GitHub's reason for a `422`: its `message`, then each error's `message` when there is one
/// (`Reviews may only be requested from collaborators...`).
fn rest_refusal_message(body: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Refusal {
        message: String,
        #[serde(default)]
        errors: Vec<serde_json::Value>,
    }
    let refusal: Refusal = serde_json::from_str(body).ok()?;
    let details: Vec<String> = refusal
        .errors
        .iter()
        .filter_map(|e| match e {
            serde_json::Value::String(s) => Some(s.clone()),
            other => other
                .get("message")
                .and_then(|m| m.as_str())
                .map(str::to_string),
        })
        .collect();
    if details.is_empty() {
        Some(refusal.message)
    } else {
        Some(format!("{}: {}", refusal.message, details.join("; ")))
    }
}

/// The fields of one collection inside `... on PullRequest`. `after` is the argument list's
/// tail: `, after: $after` for a page read on demand, empty for the first page of a combined
/// read.
fn detail_fields(collection: PrDetailCollection, after: &str) -> String {
    match collection {
        PrDetailCollection::Reviews => format!(
            "body headRefOid
              closingIssuesReferences(first: 20) {{ nodes {{ id }} }}
              reviews(first: 50{after}) {{
                pageInfo {{ hasNextPage endCursor }}
                nodes {{ id state body submittedAt commit {{ oid }} author {{ __typename login avatarUrl }} }}
              }}"
        ),
        PrDetailCollection::Comments => format!(
            "body headRefOid
              comments(first: 50{after}) {{
                pageInfo {{ hasNextPage endCursor }}
                nodes {{ id databaseId body createdAt updatedAt author {{ login avatarUrl }} }}
              }}"
        ),
        PrDetailCollection::Timeline => format!(
            "headRefOid
              timelineItems(first: 50{after}) {{
                pageInfo {{ hasNextPage endCursor }}
                nodes {{
                  __typename
                  ... on ReadyForReviewEvent {{ id createdAt actor {{ login }} }}
                  ... on ConvertToDraftEvent {{ id createdAt actor {{ login }} }}
                  ... on MergedEvent {{ id createdAt actor {{ login }} commit {{ oid }} }}
                  ... on ClosedEvent {{ id createdAt actor {{ login }} }}
                  ... on ReopenedEvent {{ id createdAt actor {{ login }} }}
                  ... on ReviewRequestedEvent {{ id createdAt actor {{ login }} }}
                  ... on HeadRefForcePushedEvent {{ id createdAt actor {{ login }} }}
                }}
              }}"
        ),
        PrDetailCollection::Files => format!(
            "headRefOid
              files(first: 100{after}) {{
                pageInfo {{ hasNextPage endCursor }}
                nodes {{ path additions deletions changeType }}
              }}"
        ),
        PrDetailCollection::Checks => format!(
            "headRefOid
              commits(last: 1) {{
                nodes {{
                  commit {{
                    oid
                    statusCheckRollup {{
                      state
                      contexts(first: 50{after}) {{
                        pageInfo {{ hasNextPage endCursor }}
                        nodes {{ {CHECK_CONTEXTS_FRAGMENT} }}
                      }}
                    }}
                  }}
                }}
              }}"
        ),
    }
}

fn detail_query_for(collection: PrDetailCollection) -> String {
    format!(
        "query($id: ID!, $after: String) {{
          rateLimit {{ cost }}
          node(id: $id) {{
            ... on PullRequest {{
              {}
            }}
          }}
        }}",
        detail_fields(collection, ", after: $after")
    )
}

/// Every collection's first page in one query: one round trip instead of five.
fn detail_query_all() -> String {
    let fields: Vec<String> = PrDetailCollection::ALL
        .iter()
        .map(|c| detail_fields(*c, ""))
        .collect();
    format!(
        "query($id: ID!) {{
          rateLimit {{ cost }}
          node(id: $id) {{
            ... on PullRequest {{
              {}
            }}
          }}
        }}",
        fields.join("\n")
    )
}

/// Every collection's first page of each PR in `$ids`, with the PR's `id` to tell them apart.
fn detail_batch_query() -> String {
    let fields: Vec<String> = PrDetailCollection::ALL
        .iter()
        .map(|c| detail_fields(*c, ""))
        .collect();
    format!(
        "query($ids: [ID!]!) {{
          rateLimit {{ cost }}
          nodes(ids: $ids) {{
            ... on PullRequest {{
              id
              {}
            }}
          }}
        }}",
        fields.join("\n")
    )
}

/// Splits a batched answer into one detail per PR asked about, by `id`: each node is parsed
/// as the answer of a single-PR query, so one parser reads both. A PR GitHub did not find
/// (`null`) is left out.
fn parse_details_batch(
    body: &str,
    queries: &[PrDetailAllQuery],
) -> Result<Metered<PrDetailsBatch>, GithubError> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| GithubError::Unexpected(e.to_string()))?;
    let data = value
        .get("data")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let cost = data
        .pointer("/rateLimit/cost")
        .and_then(serde_json::Value::as_u64)
        .map_or(1, |c| u32::try_from(c).unwrap_or(u32::MAX).max(1));
    let nodes = data
        .get("nodes")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| GithubError::Unexpected("no nodes in the answer".into()))?;
    let mut out = Vec::new();
    for node in nodes.iter().filter(|n| !n.is_null()) {
        let Some(id) = node.get("id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(asked) = queries.iter().find(|q| q.pr_id == id) else {
            continue;
        };
        let single = serde_json::json!({ "data": { "node": node } }).to_string();
        let mut pages = Vec::new();
        for collection in PrDetailCollection::ALL {
            let one = PrDetailQuery {
                pr_id: asked.pr_id.clone(),
                repo: asked.repo.clone(),
                pr_number: asked.pr_number,
                collection,
                after: None,
            };
            pages.push((
                collection,
                parse_detail_collection_page(&single, &one)?.value,
            ));
        }
        out.push((asked.pr_id.clone(), PrDetailAll { pages }));
    }
    Ok(Metered {
        value: out,
        usage: Usage::graphql(cost),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlEnvelope<T> {
    data: Option<T>,
    errors: Option<Vec<GqlError>>,
}

#[derive(Deserialize)]
struct GqlError {
    message: String,
    #[serde(rename = "type")]
    kind: Option<String>,
}

fn unwrap_gql<T: for<'de> Deserialize<'de>>(body: &str) -> Result<T, GithubError> {
    let env: GqlEnvelope<T> =
        serde_json::from_str(body).map_err(|e| GithubError::Unexpected(e.to_string()))?;
    if let Some(errors) = env.errors
        && let Some(first) = errors.into_iter().next()
    {
        if first.kind.as_deref() == Some("NOT_FOUND") {
            return Err(GithubError::NotFound(first.message));
        }
        // The hourly points ran out: GitHub answers `200` with this error. `read_graphql` takes
        // the reset from the headers.
        if first.kind.as_deref() == Some("RATE_LIMITED") {
            return Err(GithubError::RateLimited {
                retry_after_secs: None,
                reset_at: None,
            });
        }
        return Err(GithubError::Unexpected(first.message));
    }
    env.data
        .ok_or_else(|| GithubError::Unexpected("GraphQL response had no data".into()))
}

fn parse_repo_str(full: &str) -> RepoRef {
    match full.split_once('/') {
        Some((o, n)) => RepoRef::new(o, n),
        None => RepoRef::new(full, ""),
    }
}

fn default_merge_method(merge: bool, squash: bool, rebase: bool) -> MergeMethod {
    if squash && !merge {
        MergeMethod::Squash
    } else if rebase && !merge && !squash {
        MergeMethod::Rebase
    } else {
        MergeMethod::Merge
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlPrNode {
    id: String,
    number: u64,
    title: String,
    #[serde(default)]
    body: String,
    state: String,
    is_draft: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    created_at: String,
    updated_at: String,
    merged_at: Option<String>,
    closed_at: Option<String>,
    #[serde(default)]
    head_ref_oid: String,
    #[serde(default)]
    head_ref_name: String,
    #[serde(default)]
    base_ref_name: String,
    head_ref: Option<GqlId>,
    head_repository: Option<GqlHeadRepo>,
    author: Option<GqlPrAuthor>,
    labels: Option<GqlNodes<GqlLabel>>,
    review_decision: Option<String>,
    mergeable: Option<String>,
    merge_state_status: Option<String>,
    review_requests: Option<GqlNodes<GqlReviewRequest>>,
    closing_issues_references: Option<GqlNodes<GqlId>>,
    commits: Option<GqlNodes<GqlCommitNode>>,
    repository: Option<GqlPrRepoMeta>,
}

#[derive(Deserialize)]
struct GqlId {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlHeadRepo {
    id: String,
    name_with_owner: String,
    default_branch_ref: Option<GqlBranchName>,
}

#[derive(Deserialize)]
struct GqlBranchName {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlPrAuthor {
    #[serde(rename = "__typename", default)]
    typename: String,
    login: String,
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct GqlLabel {
    name: String,
    color: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlReviewRequest {
    requested_reviewer: Option<GqlRequestedReviewer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlRequestedReviewer {
    #[serde(rename = "__typename", default)]
    typename: String,
    login: Option<String>,
    slug: Option<String>,
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct GqlCommitNode {
    commit: GqlCommit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlCommit {
    oid: String,
    status_check_rollup: Option<GqlRollup>,
}

#[derive(Deserialize)]
struct GqlRollup {
    state: Option<String>,
    contexts: Option<GqlPagedNodes<GqlCheckNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlPrRepoMeta {
    id: String,
    #[serde(default)]
    name_with_owner: String,
    #[serde(default)]
    merge_commit_allowed: bool,
    #[serde(default)]
    squash_merge_allowed: bool,
    #[serde(default)]
    rebase_merge_allowed: bool,
}

#[derive(Deserialize)]
struct GqlNodes<T> {
    nodes: Vec<Option<T>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlPageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlPagedNodes<T> {
    page_info: Option<GqlPageInfo>,
    nodes: Vec<Option<T>>,
}

#[derive(Deserialize)]
struct GqlRateLimit {
    cost: u32,
}

/// Ready to merge needs GitHub to confirm it: `MERGEABLE` with a clean (or hooks-only) merge
/// state. Unknown mergeability never counts as mergeable, whatever the merge state says.
fn merge_eligibility(mergeable: Option<&str>, merge_state: Option<&str>) -> MergeEligibility {
    match (mergeable, merge_state) {
        (Some("CONFLICTING"), _) => MergeEligibility::Conflicting,
        (Some("MERGEABLE"), None) => MergeEligibility::Mergeable,
        (Some("MERGEABLE"), Some(status)) => MergeEligibility::parse(status),
        (_, Some(status)) => match MergeEligibility::parse(status) {
            MergeEligibility::Mergeable => MergeEligibility::Unknown,
            other => other,
        },
        _ => MergeEligibility::Unknown,
    }
}

fn convert_pr_node(
    node: GqlPrNode,
    repo: &RepoRef,
    repo_id: &str,
    merge_method: MergeMethod,
) -> RemotePullRequest {
    let head_repo = node
        .head_repository
        .as_ref()
        .map(|r| parse_repo_str(&r.name_with_owner));
    let head_repo_id = node.head_repository.as_ref().map(|r| r.id.clone());
    let is_head_default_branch = node
        .head_repository
        .as_ref()
        .and_then(|r| r.default_branch_ref.as_ref())
        .is_some_and(|b| b.name == node.head_ref_name);

    let rollup = node
        .commits
        .as_ref()
        .and_then(|c| c.nodes.first())
        .and_then(|n| n.as_ref())
        .and_then(|c| c.commit.status_check_rollup.as_ref())
        .and_then(|r| r.state.as_deref())
        .map(CheckRollupState::parse)
        .unwrap_or(CheckRollupState::None);

    let merge_eligibility = merge_eligibility(
        node.mergeable.as_deref(),
        node.merge_state_status.as_deref(),
    );

    let author = match node.author {
        Some(a) => PrAuthor {
            login: a.login,
            avatar_url: a.avatar_url.unwrap_or_default(),
            is_bot: a.typename == "Bot",
        },
        None => PrAuthor {
            login: "ghost".into(),
            avatar_url: String::new(),
            is_bot: false,
        },
    };

    let labels = node
        .labels
        .map(|l| {
            l.nodes
                .into_iter()
                .flatten()
                .map(|x| Label {
                    name: x.name,
                    color: x.color,
                })
                .collect()
        })
        .unwrap_or_default();

    let requested_reviewers = node
        .review_requests
        .map(|r| {
            r.nodes
                .into_iter()
                .flatten()
                .filter_map(|req| req.requested_reviewer)
                .filter_map(|rr| {
                    let is_team = rr.typename == "Team";
                    let login = if is_team { rr.slug } else { rr.login }?;
                    Some(RequestedReviewer {
                        login,
                        avatar_url: rr.avatar_url.unwrap_or_default(),
                        is_team,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let closing_issue_ids = node
        .closing_issues_references
        .map(|c| c.nodes.into_iter().flatten().map(|n| n.id).collect())
        .unwrap_or_default();

    RemotePullRequest {
        node_id: node.id,
        repo: repo.clone(),
        repo_id: repo_id.to_string(),
        number: node.number,
        title: node.title,
        body: node.body,
        author,
        labels,
        state: PrState::parse(&node.state).unwrap_or(PrState::Open),
        is_draft: node.is_draft,
        head_oid: node.head_ref_oid,
        head_ref_name: node.head_ref_name,
        head_ref_id: node.head_ref.map(|r| r.id),
        head_repo,
        head_repo_id,
        base_ref_name: node.base_ref_name,
        is_head_default_branch,
        head_branch_deleted: false,
        default_merge_method: merge_method,
        review_decision: node
            .review_decision
            .as_deref()
            .map(ReviewDecision::parse)
            .unwrap_or(ReviewDecision::None),
        requested_reviewers,
        check_rollup: rollup,
        merge_eligibility,
        closing_issue_ids,
        url: node.url,
        created_at: node.created_at,
        updated_at: node.updated_at,
        merged_at: node.merged_at,
        closed_at: node.closed_at,
    }
}

pub(crate) fn parse_pr_list_page(
    body: &str,
    repo: &RepoRef,
) -> Result<Metered<PullRequestsPage>, GithubError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Data {
        rate_limit: Option<GqlRateLimit>,
        repository: Option<RepoData>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RepoData {
        id: String,
        #[serde(default)]
        merge_commit_allowed: bool,
        #[serde(default)]
        squash_merge_allowed: bool,
        #[serde(default)]
        rebase_merge_allowed: bool,
        pull_requests: GqlPagedNodes<GqlPrNode>,
    }

    let data: Data = unwrap_gql(body)?;
    let cost = data.rate_limit.map_or(1, |r| r.cost.max(1));
    let Some(repo_data) = data.repository else {
        return Err(GithubError::NotFound(repo.full_name()));
    };
    let merge_method = default_merge_method(
        repo_data.merge_commit_allowed,
        repo_data.squash_merge_allowed,
        repo_data.rebase_merge_allowed,
    );
    let end_cursor = repo_data
        .pull_requests
        .page_info
        .filter(|p| p.has_next_page)
        .and_then(|p| p.end_cursor);
    let prs = repo_data
        .pull_requests
        .nodes
        .into_iter()
        .flatten()
        .map(|n| convert_pr_node(n, repo, &repo_data.id, merge_method))
        .collect();

    Ok(Metered {
        value: PullRequestsPage { prs, end_cursor },
        usage: Usage::graphql(cost),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlCheckNode {
    #[serde(rename = "__typename", default)]
    typename: String,
    #[serde(default)]
    id: String,
    database_id: Option<u64>,
    name: Option<String>,
    context: Option<String>,
    status: Option<String>,
    conclusion: Option<String>,
    state: Option<String>,
    details_url: Option<String>,
    target_url: Option<String>,
    completed_at: Option<String>,
    started_at: Option<String>,
    created_at: Option<String>,
    creator: Option<GqlLogin>,
    check_suite: Option<GqlCheckSuite>,
}

#[derive(Deserialize)]
struct GqlLogin {
    login: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlCheckSuite {
    database_id: Option<u64>,
    app: Option<GqlApp>,
    workflow_run: Option<GqlDbId>,
}

#[derive(Deserialize)]
struct GqlApp {
    name: Option<String>,
    slug: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlDbId {
    database_id: Option<u64>,
}

fn convert_check_node(node: GqlCheckNode, repo: &RepoRef, head_oid: &str) -> Option<CheckContext> {
    if node.typename == "StatusContext" {
        let name = node.context.unwrap_or_else(|| "status".into());
        let provider = node
            .creator
            .map(|c| c.login)
            .unwrap_or_else(|| "external".into());
        let state = node
            .state
            .unwrap_or_else(|| "PENDING".into())
            .to_ascii_lowercase();
        return Some(CheckContext {
            repo: repo.clone(),
            head_oid: head_oid.to_string(),
            context_key: status_context_key(&name, &provider),
            kind: CheckKind::StatusContext,
            name,
            status: state.clone(),
            conclusion: state,
            details_url: node.target_url,
            provider,
            check_run_id: None,
            check_suite_id: None,
            actions_job: None,
            step_info: CheckStepInfo::NotApplicableExternal,
            retry_capability: CheckRetryCapability::Unsupported,
            updated_at: node.created_at.unwrap_or_default(),
            started_at: None,
            completed_at: None,
        });
    }

    let name = node.name?;
    let id_key = node
        .database_id
        .map(|d| d.to_string())
        .unwrap_or_else(|| node.id.clone());
    let status = node
        .status
        .unwrap_or_else(|| "QUEUED".into())
        .to_ascii_lowercase();
    let conclusion = node
        .conclusion
        .unwrap_or_else(|| status.clone())
        .to_ascii_lowercase();

    let suite_id = node.check_suite.as_ref().and_then(|s| s.database_id);
    let run_id = node
        .check_suite
        .as_ref()
        .and_then(|s| s.workflow_run.as_ref())
        .and_then(|w| w.database_id);
    let provider = node
        .check_suite
        .as_ref()
        .and_then(|s| s.app.as_ref())
        .and_then(|a| a.name.clone().or_else(|| a.slug.clone()))
        .unwrap_or_else(|| "External".into());
    let is_actions = run_id.is_some()
        || node
            .check_suite
            .as_ref()
            .and_then(|s| s.app.as_ref())
            .and_then(|a| a.slug.as_deref())
            == Some("github-actions");

    let actions_job = match (run_id, node.database_id) {
        (Some(run_id), Some(job_id)) => Some(ActionsJobRef {
            repo: repo.clone(),
            run_id,
            job_id,
            check_suite_id: suite_id,
        }),
        _ => None,
    };

    let retry_capability = if let Some(run_id) = run_id {
        CheckRetryCapability::ActionsRun { run_id }
    } else if let Some(check_suite_id) = suite_id {
        CheckRetryCapability::CheckSuite { check_suite_id }
    } else {
        CheckRetryCapability::Unsupported
    };

    let is_failed = matches!(
        conclusion.as_str(),
        "failure" | "error" | "timed_out" | "startup_failure" | "action_required"
    );
    let step_info = if is_actions && actions_job.is_some() && is_failed {
        CheckStepInfo::Pending
    } else if is_actions {
        CheckStepInfo::MissingSteps
    } else {
        CheckStepInfo::NotApplicableExternal
    };

    Some(CheckContext {
        repo: repo.clone(),
        head_oid: head_oid.to_string(),
        context_key: check_run_context_key(&id_key),
        kind: CheckKind::CheckRun,
        name,
        status,
        conclusion,
        details_url: node.details_url,
        provider,
        check_run_id: node.database_id,
        check_suite_id: suite_id,
        actions_job,
        step_info,
        retry_capability,
        updated_at: node
            .completed_at
            .clone()
            .or_else(|| node.started_at.clone())
            .unwrap_or_default(),
        started_at: node.started_at,
        completed_at: node.completed_at,
    })
}

pub(crate) fn parse_head_checks_response(
    body: &str,
) -> Result<Metered<Vec<PrHeadChecks>>, GithubError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Data {
        rate_limit: Option<GqlRateLimit>,
        nodes: Vec<Option<PrHeadNode>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PrHeadNode {
        id: String,
        repository: GqlRepoName,
        head_ref_oid: String,
        commits: Option<GqlNodes<GqlCommitNode>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GqlRepoName {
        name_with_owner: String,
    }

    let data: Data = unwrap_gql(body)?;
    let cost = data.rate_limit.map_or(1, |r| r.cost.max(1));
    let mut out = Vec::new();
    for node in data.nodes.into_iter().flatten() {
        let repo = parse_repo_str(&node.repository.name_with_owner);
        let commit = node
            .commits
            .and_then(|c| c.nodes.into_iter().flatten().next())
            .map(|c| c.commit);
        let head_oid = commit
            .as_ref()
            .map(|c| c.oid.clone())
            .unwrap_or(node.head_ref_oid);
        let (check_rollup, checks) = match commit.and_then(|c| c.status_check_rollup) {
            Some(rollup) => {
                let state = rollup
                    .state
                    .as_deref()
                    .map(CheckRollupState::parse)
                    .unwrap_or(CheckRollupState::None);
                let checks = rollup
                    .contexts
                    .map(|c| {
                        c.nodes
                            .into_iter()
                            .flatten()
                            .filter_map(|cn| convert_check_node(cn, &repo, &head_oid))
                            .collect()
                    })
                    .unwrap_or_default();
                (state, checks)
            }
            None => (CheckRollupState::None, Vec::new()),
        };
        out.push(PrHeadChecks {
            pr_id: node.id,
            repo,
            head_oid,
            check_rollup,
            checks,
        });
    }
    Ok(Metered {
        value: out,
        usage: Usage::graphql(cost),
    })
}

pub(crate) fn parse_detail_collection_page(
    body: &str,
    query: &PrDetailQuery,
) -> Result<Metered<PrDetailCollectionPage>, GithubError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Data {
        rate_limit: Option<GqlRateLimit>,
        node: Option<DetailNode>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct DetailNode {
        body: Option<String>,
        #[serde(default)]
        head_ref_oid: String,
        closing_issues_references: Option<GqlNodes<GqlId>>,
        reviews: Option<GqlPagedNodes<GqlReviewNode>>,
        comments: Option<GqlPagedNodes<GqlPrCommentNode>>,
        timeline_items: Option<GqlPagedNodes<GqlTimelineNode>>,
        files: Option<GqlPagedNodes<GqlFileNode>>,
        commits: Option<GqlNodes<GqlCommitNode>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GqlReviewNode {
        id: String,
        state: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        submitted_at: String,
        commit: Option<GqlOid>,
        author: Option<GqlPrAuthor>,
    }
    #[derive(Deserialize)]
    struct GqlOid {
        oid: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GqlPrCommentNode {
        id: String,
        #[serde(default)]
        database_id: u64,
        body: String,
        created_at: String,
        updated_at: String,
        author: Option<GqlPrAuthor>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GqlTimelineNode {
        #[serde(rename = "__typename", default)]
        typename: String,
        id: Option<String>,
        created_at: Option<String>,
        actor: Option<GqlLogin>,
        commit: Option<GqlOid>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GqlFileNode {
        path: String,
        #[serde(default)]
        additions: u32,
        #[serde(default)]
        deletions: u32,
        change_type: Option<String>,
    }

    let data: Data = unwrap_gql(body)?;
    let cost = data.rate_limit.map_or(1, |r| r.cost.max(1));
    let Some(node) = data.node else {
        return Err(GithubError::NotFound(query.pr_id.clone()));
    };

    let mut page = PrDetailCollectionPage {
        body: node.body,
        closing_issue_ids: node
            .closing_issues_references
            .map(|c| c.nodes.into_iter().flatten().map(|n| n.id).collect()),
        head_oid: node.head_ref_oid.clone(),
        ..PrDetailCollectionPage::default()
    };

    match query.collection {
        PrDetailCollection::Reviews => {
            if let Some(revs) = node.reviews {
                page.end_cursor = revs
                    .page_info
                    .filter(|p| p.has_next_page)
                    .and_then(|p| p.end_cursor);
                page.reviews = revs
                    .nodes
                    .into_iter()
                    .flatten()
                    .map(|r| PrReview {
                        node_id: r.id,
                        pr_id: query.pr_id.clone(),
                        author: r.author.map_or_else(
                            || PrAuthor {
                                login: "ghost".into(),
                                avatar_url: String::new(),
                                is_bot: false,
                            },
                            |a| PrAuthor {
                                login: a.login,
                                avatar_url: a.avatar_url.unwrap_or_default(),
                                is_bot: a.typename == "Bot",
                            },
                        ),
                        state: ReviewState::parse(&r.state),
                        body: r.body,
                        commit_oid: r.commit.map(|c| c.oid).unwrap_or_default(),
                        submitted_at: r.submitted_at,
                        write: None,
                    })
                    .collect();
            }
        }
        PrDetailCollection::Comments => {
            if let Some(comments) = node.comments {
                page.end_cursor = comments
                    .page_info
                    .filter(|p| p.has_next_page)
                    .and_then(|p| p.end_cursor);
                page.comments = comments
                    .nodes
                    .into_iter()
                    .flatten()
                    .map(|c| PrComment {
                        node_id: c.id,
                        database_id: c.database_id,
                        pr_id: query.pr_id.clone(),
                        repo: query.repo.clone(),
                        pr_number: query.pr_number,
                        author_login: c
                            .author
                            .as_ref()
                            .map_or_else(|| "ghost".into(), |a| a.login.clone()),
                        author_avatar_url: c.author.and_then(|a| a.avatar_url).unwrap_or_default(),
                        body: c.body,
                        created_at: c.created_at,
                        updated_at: c.updated_at,
                        write: None,
                    })
                    .collect();
            }
        }
        PrDetailCollection::Timeline => {
            if let Some(items) = node.timeline_items {
                page.end_cursor = items
                    .page_info
                    .filter(|p| p.has_next_page)
                    .and_then(|p| p.end_cursor);
                page.timeline = items
                    .nodes
                    .into_iter()
                    .flatten()
                    .filter_map(|t| {
                        let id = t.id?;
                        Some(PrTimelineEvent {
                            node_id: id,
                            pr_id: query.pr_id.clone(),
                            kind: t.typename,
                            actor_login: t.actor.map(|a| a.login).unwrap_or_default(),
                            detail: t.commit.map(|c| c.oid).unwrap_or_default(),
                            created_at: t.created_at.unwrap_or_default(),
                        })
                    })
                    .collect();
            }
        }
        PrDetailCollection::Files => {
            if let Some(files) = node.files {
                page.end_cursor = files
                    .page_info
                    .filter(|p| p.has_next_page)
                    .and_then(|p| p.end_cursor);
                page.files = files
                    .nodes
                    .into_iter()
                    .flatten()
                    .map(|f| PrFile {
                        pr_id: query.pr_id.clone(),
                        path: f.path,
                        additions: f.additions,
                        deletions: f.deletions,
                        status: f
                            .change_type
                            .unwrap_or_else(|| "MODIFIED".into())
                            .to_ascii_lowercase(),
                    })
                    .collect();
            }
        }
        PrDetailCollection::Checks => {
            if let Some(commit) = node
                .commits
                .and_then(|c| c.nodes.into_iter().flatten().next())
                .map(|c| c.commit)
            {
                page.head_oid = commit.oid.clone();
                if let Some(contexts) = commit.status_check_rollup.and_then(|r| r.contexts) {
                    page.end_cursor = contexts
                        .page_info
                        .filter(|p| p.has_next_page)
                        .and_then(|p| p.end_cursor);
                    page.checks = contexts
                        .nodes
                        .into_iter()
                        .flatten()
                        .filter_map(|cn| convert_check_node(cn, &query.repo, &commit.oid))
                        .collect();
                }
            }
        }
    }

    Ok(Metered {
        value: page,
        usage: Usage::graphql(cost),
    })
}

/// Parses failed step names from `GET /repos/{owner}/{repo}/actions/jobs/{job_id}`.
pub(crate) fn parse_job_failed_steps(body: &str) -> Result<Vec<FailedStep>, GithubError> {
    #[derive(Deserialize)]
    struct Job {
        #[serde(default)]
        steps: Vec<JobStep>,
    }
    #[derive(Deserialize)]
    struct JobStep {
        name: String,
        #[serde(default)]
        number: u32,
        conclusion: Option<String>,
    }

    let job: Job =
        serde_json::from_str(body).map_err(|e| GithubError::Unexpected(e.to_string()))?;
    Ok(job
        .steps
        .into_iter()
        .filter_map(|s| {
            let conclusion = s.conclusion?;
            let lower = conclusion.to_ascii_lowercase();
            if matches!(lower.as_str(), "failure" | "timed_out" | "cancelled") {
                Some(FailedStep {
                    name: s.name,
                    number: s.number,
                    conclusion: lower,
                })
            } else {
                None
            }
        })
        .collect())
}

/// The mutation and variables of an edit of a pull request's title or body: only the texts given
/// are sent, so one left out keeps its value, and each is sent byte for byte as typed.
pub(crate) fn edit_pr_mutation(edit: &PrEdit) -> (String, serde_json::Value) {
    let mut input = serde_json::json!({ "pullRequestId": edit.pr_id });
    if let Some(title) = &edit.title {
        input["title"] = serde_json::Value::String(title.clone());
    }
    if let Some(body) = &edit.body {
        input["body"] = serde_json::Value::String(body.clone());
    }
    (
        UPDATE_PR_MUTATION.to_string(),
        serde_json::json!({ "input": input }),
    )
}

/// Reads the answer of [`edit_pr_mutation`].
pub(crate) fn parse_edited_pr(
    body: &str,
    pr_id: &str,
) -> Result<Metered<EditedPullRequest>, GithubError> {
    #[derive(Deserialize)]
    struct Data {
        answer: Option<Payload>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Payload {
        pull_request: Option<Node>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Node {
        id: String,
        title: String,
        body: String,
        updated_at: String,
    }
    let data: Data = unwrap_gql(body)?;
    let node = data
        .answer
        .and_then(|a| a.pull_request)
        .ok_or_else(|| GithubError::Unexpected(format!("editing {pr_id} came back empty")))?;
    Ok(Metered {
        value: EditedPullRequest {
            edited_pr_id: node.id,
            title: node.title,
            body: node.body,
            updated_at: node.updated_at,
        },
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

fn parse_single_pr_mutation(body: &str) -> Result<Metered<RemotePullRequest>, GithubError> {
    #[derive(Deserialize)]
    struct Data {
        answer: Option<PrPayload>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PrPayload {
        pull_request: Option<GqlPrNode>,
    }
    let data: Data = unwrap_gql(body)?;
    let node = data
        .answer
        .and_then(|a| a.pull_request)
        .ok_or_else(|| GithubError::Unexpected("mutation returned no pullRequest".into()))?;
    let (repo, repo_id, merge_method) = match &node.repository {
        Some(r) => (
            parse_repo_str(&r.name_with_owner),
            r.id.clone(),
            default_merge_method(
                r.merge_commit_allowed,
                r.squash_merge_allowed,
                r.rebase_merge_allowed,
            ),
        ),
        None => (RepoRef::new("", ""), String::new(), MergeMethod::Merge),
    };
    Ok(Metered {
        value: convert_pr_node(node, &repo, &repo_id, merge_method),
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

fn parse_submitted_review(
    body: &str,
    pr_id: &str,
) -> Result<Metered<SubmittedPrReview>, GithubError> {
    #[derive(Deserialize)]
    struct Data {
        answer: Option<ReviewPayload>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ReviewPayload {
        pull_request_review: Option<GqlSubmittedReview>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GqlSubmittedReview {
        id: String,
        state: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        submitted_at: String,
        commit: Option<GqlOid>,
        author: Option<GqlPrAuthor>,
        pull_request: Option<GqlDecision>,
    }
    #[derive(Deserialize)]
    struct GqlOid {
        oid: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GqlDecision {
        review_decision: Option<String>,
    }

    let data: Data = unwrap_gql(body)?;
    let r = data
        .answer
        .and_then(|a| a.pull_request_review)
        .ok_or_else(|| GithubError::Unexpected("mutation returned no pullRequestReview".into()))?;
    let decision = r
        .pull_request
        .and_then(|p| p.review_decision)
        .map(|d| ReviewDecision::parse(&d));
    let review = PrReview {
        node_id: r.id,
        pr_id: pr_id.to_string(),
        author: r.author.map_or_else(
            || PrAuthor {
                login: "ghost".into(),
                avatar_url: String::new(),
                is_bot: false,
            },
            |a| PrAuthor {
                login: a.login,
                avatar_url: a.avatar_url.unwrap_or_default(),
                is_bot: a.typename == "Bot",
            },
        ),
        state: ReviewState::parse(&r.state),
        body: r.body,
        commit_oid: r.commit.map(|c| c.oid).unwrap_or_default(),
        submitted_at: r.submitted_at,
        write: None,
    };
    Ok(Metered {
        value: SubmittedPrReview {
            review,
            review_decision: decision,
        },
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

fn parse_add_pr_comment(body: &str, pr_id: &str) -> Result<Metered<PrComment>, GithubError> {
    #[derive(Deserialize)]
    struct Data {
        answer: Option<CommentPayload>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct CommentPayload {
        comment_edge: Option<CommentEdge>,
        subject: Option<PrSubject>,
    }
    #[derive(Deserialize)]
    struct CommentEdge {
        node: Option<GqlComment>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GqlComment {
        id: String,
        #[serde(default)]
        database_id: u64,
        body: String,
        created_at: String,
        updated_at: String,
        author: Option<GqlPrAuthor>,
    }
    #[derive(Deserialize)]
    struct PrSubject {
        number: Option<u64>,
        repository: Option<GqlRepoName>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GqlRepoName {
        name_with_owner: String,
    }

    let data: Data = unwrap_gql(body)?;
    let payload = data
        .answer
        .ok_or_else(|| GithubError::Unexpected("mutation returned no answer".into()))?;
    let node = payload
        .comment_edge
        .and_then(|e| e.node)
        .ok_or_else(|| GithubError::Unexpected("mutation returned no comment".into()))?;
    let repo = payload
        .subject
        .as_ref()
        .and_then(|s| s.repository.as_ref())
        .map(|r| parse_repo_str(&r.name_with_owner))
        .unwrap_or_else(|| RepoRef::new("", ""));
    let pr_number = payload.subject.and_then(|s| s.number).unwrap_or(0);

    Ok(Metered {
        value: PrComment {
            node_id: node.id,
            database_id: node.database_id,
            pr_id: pr_id.to_string(),
            repo,
            pr_number,
            author_login: node
                .author
                .as_ref()
                .map_or_else(|| "ghost".into(), |a| a.login.clone()),
            author_avatar_url: node.author.and_then(|a| a.avatar_url).unwrap_or_default(),
            body: node.body,
            created_at: node.created_at,
            updated_at: node.updated_at,
            write: None,
        },
        usage: Usage::graphql(MUTATION_POINTS),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_pr_edit_sends_only_the_texts_it_changes_byte_for_byte() {
        let (query, vars) = edit_pr_mutation(&PrEdit {
            pr_id: "PR_1".into(),
            title: Some("New".into()),
            body: None,
        });
        assert!(query.contains("updatePullRequest"));
        assert_eq!(
            vars,
            serde_json::json!({ "input": { "pullRequestId": "PR_1", "title": "New" } })
        );
        let typed = "a  \r\nb\t\r\n";
        let (_, vars) = edit_pr_mutation(&PrEdit {
            pr_id: "PR_1".into(),
            title: None,
            body: Some(typed.into()),
        });
        assert_eq!(vars["input"]["body"], typed);
        assert!(vars["input"].get("title").is_none());
    }

    #[test]
    fn a_pr_edit_answer_gives_both_texts_and_the_date() {
        let answer = r#"{"data":{"answer":{"pullRequest":{"id":"PR_1","title":"T","body":"","updatedAt":"2026-12-17T10:00:00Z"}}}}"#;
        let edited = parse_edited_pr(answer, "PR_1").unwrap().value;
        assert_eq!(edited.edited_pr_id, "PR_1");
        assert_eq!(edited.body, "");
        assert_eq!(edited.updated_at, "2026-12-17T10:00:00Z");
        assert!(parse_edited_pr(r#"{"data":{"answer":null}}"#, "PR_1").is_err());
    }

    use super::*;

    fn probe(status: StatusCode, headers: &[(&'static str, &str)]) -> Answer {
        let mut map = header::HeaderMap::new();
        for (name, value) in headers {
            map.insert(*name, header::HeaderValue::from_str(value).unwrap());
        }
        Answer {
            status,
            headers: map,
            body: "[]".into(),
        }
    }

    #[test]
    fn the_pull_request_probe_asks_for_the_newest_updated_pull_request_only() {
        assert_eq!(
            pulls_probe_path(&RepoRef::new("kuxyy", "pard")),
            "repos/kuxyy/pard/pulls?state=all&sort=updated&direction=desc&per_page=1"
        );
    }

    #[test]
    fn a_pull_request_probe_304_is_free_and_a_200_costs_one_rest_request() {
        let unchanged = probe_answer(&probe(StatusCode::NOT_MODIFIED, &[]), "prs").unwrap();
        assert_eq!(unchanged.value, Conditional::NotModified);
        assert_eq!(unchanged.usage, Usage::NONE);

        let changed =
            probe_answer(&probe(StatusCode::OK, &[("etag", "W/\"abc\"")]), "prs").unwrap();
        assert_eq!(
            changed.value,
            Conditional::Modified {
                value: (),
                etag: Some("W/\"abc\"".into()),
            }
        );
        assert_eq!(changed.usage, Usage::rest(1));
    }

    #[test]
    fn a_failed_pull_request_probe_maps_like_any_rest_read() {
        assert_eq!(
            probe_answer(&probe(StatusCode::NOT_FOUND, &[]), "prs of x/y").unwrap_err(),
            GithubError::NotFound("prs of x/y".into())
        );
        assert!(matches!(
            probe_answer(
                &probe(
                    StatusCode::FORBIDDEN,
                    &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "100")]
                ),
                "prs"
            )
            .unwrap_err(),
            GithubError::RateLimited { .. }
        ));
    }

    #[test]
    fn only_a_confirmed_clean_merge_state_is_mergeable() {
        use MergeEligibility::{Blocked, Conflicting, Mergeable, Unknown};
        let cases = [
            ((Some("MERGEABLE"), Some("CLEAN")), Mergeable),
            ((Some("MERGEABLE"), Some("HAS_HOOKS")), Mergeable),
            ((Some("MERGEABLE"), None), Mergeable),
            // Failing or pending non-required checks: GitHub allows it, pard does not call it ready.
            ((Some("MERGEABLE"), Some("UNSTABLE")), Blocked),
            ((Some("UNKNOWN"), Some("CLEAN")), Unknown),
            ((Some("UNKNOWN"), Some("UNSTABLE")), Blocked),
            ((Some("UNKNOWN"), Some("UNKNOWN")), Unknown),
            ((None, Some("CLEAN")), Unknown),
            ((Some("UNKNOWN"), None), Unknown),
            ((Some("CONFLICTING"), Some("CLEAN")), Conflicting),
            ((Some("MERGEABLE"), Some("BLOCKED")), Blocked),
        ];
        for ((mergeable, state), want) in cases {
            assert_eq!(
                merge_eligibility(mergeable, state),
                want,
                "{mergeable:?} / {state:?}"
            );
        }
    }

    #[test]
    fn a_graphql_rate_limited_error_is_a_rate_limit_with_the_reset_from_the_headers() {
        let body = r#"{"data":null,"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#;
        assert_eq!(
            unwrap_gql::<serde_json::Value>(body).unwrap_err(),
            GithubError::RateLimited {
                retry_after_secs: None,
                reset_at: None,
            }
        );
        let mut headers = header::HeaderMap::new();
        headers.insert(
            "x-ratelimit-remaining",
            header::HeaderValue::from_static("0"),
        );
        headers.insert(
            "x-ratelimit-reset",
            header::HeaderValue::from_static("1796778000"),
        );
        let answer = Answer {
            status: StatusCode::OK,
            headers,
            body: body.into(),
        };
        let repo = RepoRef::new("kuxyy", "pard");
        assert_eq!(
            read_graphql(&answer, "kuxyy/pard", |b| parse_pr_list_page(b, &repo)).unwrap_err(),
            GithubError::RateLimited {
                retry_after_secs: None,
                reset_at: Some(crate::clock::Timestamp(1_796_778_000_000)),
            }
        );
    }

    #[test]
    fn parses_actions_job_failed_steps_and_ignores_passing_steps() {
        let json = r#"{
            "id": 9901,
            "steps": [
                { "name": "Checkout", "number": 1, "conclusion": "success" },
                { "name": "Run cargo test", "number": 2, "conclusion": "failure" },
                { "name": "Upload artifacts", "number": 3, "conclusion": "skipped" }
            ]
        }"#;
        let steps = parse_job_failed_steps(json).unwrap();
        assert_eq!(
            steps,
            vec![FailedStep {
                name: "Run cargo test".into(),
                number: 2,
                conclusion: "failure".into(),
            }]
        );
    }

    #[test]
    fn parses_pr_list_and_head_checks_with_actions_and_external_status() {
        let head_json = r#"{
            "data": {
                "rateLimit": { "cost": 1 },
                "nodes": [
                    {
                        "id": "PR_1",
                        "repository": { "nameWithOwner": "kuxyy/pard" },
                        "headRefOid": "sha123",
                        "commits": {
                            "nodes": [{
                                "commit": {
                                    "oid": "sha123",
                                    "statusCheckRollup": {
                                        "state": "FAILURE",
                                        "contexts": {
                                            "nodes": [
                                                {
                                                    "__typename": "CheckRun",
                                                    "id": "CR_1",
                                                    "databaseId": 555,
                                                    "name": "CI / test",
                                                    "status": "COMPLETED",
                                                    "conclusion": "FAILURE",
                                                    "detailsUrl": "https://github.com/kuxyy/pard/actions/runs/777/job/555",
                                                    "startedAt": "2026-12-12T09:51:35Z",
                                                    "completedAt": "2026-12-12T10:00:00Z",
                                                    "checkSuite": {
                                                        "databaseId": 888,
                                                        "app": { "name": "GitHub Actions", "slug": "github-actions" },
                                                        "workflowRun": { "databaseId": 777 }
                                                    }
                                                },
                                                {
                                                    "__typename": "StatusContext",
                                                    "id": "SC_1",
                                                    "context": "vercel/preview",
                                                    "state": "FAILURE",
                                                    "targetUrl": "https://vercel.com/preview",
                                                    "createdAt": "2026-12-12T10:00:01Z",
                                                    "creator": { "login": "vercel" }
                                                }
                                            ]
                                        }
                                    }
                                }
                            }]
                        }
                    }
                ]
            }
        }"#;
        let parsed = parse_head_checks_response(head_json).unwrap();
        assert_eq!(parsed.usage, Usage::graphql(1));
        assert_eq!(parsed.value.len(), 1);
        let head = &parsed.value[0];
        assert_eq!(head.check_rollup, CheckRollupState::Failure);
        assert_eq!(head.checks.len(), 2);
        assert_eq!(
            head.checks[0].actions_job,
            Some(ActionsJobRef {
                repo: RepoRef::new("kuxyy", "pard"),
                run_id: 777,
                job_id: 555,
                check_suite_id: Some(888),
            })
        );
        assert_eq!(
            head.checks[0].retry_capability,
            CheckRetryCapability::ActionsRun { run_id: 777 }
        );
        assert_eq!(head.checks[0].step_info, CheckStepInfo::Pending);
        assert_eq!(
            head.checks[0].started_at.as_deref(),
            Some("2026-12-12T09:51:35Z")
        );
        assert_eq!(
            head.checks[0].completed_at.as_deref(),
            Some("2026-12-12T10:00:00Z")
        );
        assert_eq!(head.checks[0].updated_at, "2026-12-12T10:00:00Z");
        assert_eq!(head.checks[1].kind, CheckKind::StatusContext);
        assert_eq!(head.checks[1].started_at, None);
        assert_eq!(
            head.checks[1].step_info,
            CheckStepInfo::NotApplicableExternal
        );
        assert_eq!(
            head.checks[1].retry_capability,
            CheckRetryCapability::Unsupported
        );
    }

    #[test]
    fn a_batched_answer_gives_each_pull_request_its_own_detail_and_leaves_out_a_missing_one() {
        let repo = RepoRef::new("kuxyy", "pard");
        let asked = |id: &str, number: u64| PrDetailAllQuery {
            pr_id: id.into(),
            repo: repo.clone(),
            pr_number: number,
        };
        let body = r#"{"data":{"rateLimit":{"cost":1},"nodes":[
            {"id":"PR_1","body":"First","headRefOid":"aaa",
             "closingIssuesReferences":{"nodes":[{"id":"I_9"}]},
             "reviews":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]},
             "comments":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[
               {"id":"C_1","databaseId":5,"body":"hi","createdAt":"t","updatedAt":"t","author":{"login":"ana"}}]},
             "timelineItems":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]},
             "files":{"pageInfo":{"hasNextPage":true,"endCursor":"c1"},"nodes":[]},
             "commits":{"nodes":[]}},
            null,
            {"id":"PR_3","body":"Third","headRefOid":"ccc"}]}}"#;
        let parsed = parse_details_batch(
            body,
            &[asked("PR_1", 1), asked("PR_2", 2), asked("PR_3", 3)],
        )
        .unwrap();
        assert_eq!(parsed.usage, Usage::graphql(1));
        let ids: Vec<&str> = parsed.value.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            ids,
            ["PR_1", "PR_3"],
            "the one GitHub did not find is left out"
        );
        let first = &parsed.value[0].1;
        assert_eq!(first.pages.len(), PrDetailCollection::ALL.len());
        let page = |c: PrDetailCollection| &first.pages.iter().find(|(k, _)| *k == c).unwrap().1;
        assert_eq!(page(PrDetailCollection::Comments).comments.len(), 1);
        assert_eq!(
            page(PrDetailCollection::Comments).body.as_deref(),
            Some("First")
        );
        assert_eq!(
            page(PrDetailCollection::Reviews).closing_issue_ids,
            Some(vec!["I_9".to_string()])
        );
        assert_eq!(
            page(PrDetailCollection::Files).end_cursor.as_deref(),
            Some("c1"),
            "a collection with more keeps its cursor"
        );
        assert!(detail_query_all().contains("reviews(first: 50)"));
    }

    #[test]
    fn a_review_request_answer_gives_the_reviewer_with_its_avatar() {
        let body = r#"{
            "number": 7,
            "requested_reviewers": [
                { "login": "bob", "avatar_url": "https://avatars.example/bob" },
                { "login": "Alice", "avatar_url": "https://avatars.example/alice" }
            ],
            "requested_teams": [{ "slug": "core" }]
        }"#;
        assert_eq!(
            parse_requested_reviewer(body, "alice"),
            RequestedReviewer {
                login: "Alice".into(),
                avatar_url: "https://avatars.example/alice".into(),
                is_team: false,
            }
        );
        // Not listed (or not JSON): the request still went through, without an avatar.
        assert_eq!(
            parse_requested_reviewer("{}", "carol"),
            RequestedReviewer {
                login: "carol".into(),
                avatar_url: String::new(),
                is_team: false,
            }
        );
    }

    #[test]
    fn a_refused_review_request_says_github_s_reason() {
        let answer = Answer {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            headers: header::HeaderMap::new(),
            body: r#"{"message":"Reviews may only be requested from collaborators. One or more of the users or teams you specified is not a collaborator of the kuxyy/pard repository.","documentation_url":"https://docs.github.com"}"#.into(),
        };
        match check_rest_status(&answer, "requested_reviewers") {
            Err(GithubError::Unexpected(reason)) => {
                assert!(
                    reason.starts_with("Reviews may only be requested"),
                    "{reason}"
                );
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
        let with_errors = Answer {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            headers: header::HeaderMap::new(),
            body: r#"{"message":"Validation Failed","errors":["Review cannot be requested from pull request author."]}"#.into(),
        };
        assert!(matches!(
            check_rest_status(&with_errors, "requested_reviewers"),
            Err(GithubError::Unexpected(reason))
                if reason == "Validation Failed: Review cannot be requested from pull request author."
        ));
    }
}
