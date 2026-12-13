//! Real GitHub REST/GraphQL calls for Milestone 10 (Releases, Tags, Milestones, Comparisons and Notes).

use std::collections::BTreeSet;

use reqwest::StatusCode;
use serde::Deserialize;

use super::super::releases::{
    CompareCommitsQuery, CompareCommitsResult, GenerateNotesInput, GeneratedNotesResponse,
    MILESTONES_PER_PAGE, MilestoneCandidatesQuery, MilestonesPage, MilestonesQuery,
    NewReleaseDraft, RELEASES_PER_PAGE, ReleasePatch, ReleasesPage, ReleasesQuery, TAGS_PER_PAGE,
    TagsPage, TagsQuery,
};
use super::super::{Conditional, GithubError, Metered, Usage};
use super::{API, Answer, RealGithub, error_for, has_next_page, header_text};
use crate::model::RepoRef;
use crate::releases::{
    CandidateKind, ComparisonCoverage, IncludedIssue, IncludedPr, MilestoneCandidate,
    ReleaseCommit, RemoteRelease, RepoMilestone, Tag, dedup_issues, dedup_prs,
};

#[derive(Deserialize)]
struct RestUser {
    login: String,
    #[serde(default)]
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct RestRelease {
    id: u64,
    node_id: String,
    /// `null` for a draft whose tag does not exist yet (an untagged draft).
    #[serde(default)]
    tag_name: Option<String>,
    #[serde(default)]
    target_commitish: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    author: Option<RestUser>,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    html_url: String,
}

impl RestRelease {
    fn into_model(self, repo: RepoRef) -> RemoteRelease {
        let updated_at = self
            .updated_at
            .or_else(|| self.published_at.clone())
            .unwrap_or_else(|| self.created_at.clone());
        let (author_login, author_avatar_url) = self
            .author
            .map(|a| (a.login, a.avatar_url.unwrap_or_default()))
            .unwrap_or_else(|| ("ghost".to_string(), String::new()));
        RemoteRelease {
            node_id: self.node_id,
            database_id: self.id,
            repo,
            tag_name: self.tag_name.unwrap_or_default(),
            target_commitish: self.target_commitish,
            name: self.name.unwrap_or_default(),
            body: self.body.unwrap_or_default(),
            draft: self.draft,
            prerelease: self.prerelease,
            author_login,
            author_avatar_url,
            created_at: self.created_at,
            published_at: self.published_at,
            updated_at,
            html_url: self.html_url,
        }
    }
}

#[derive(Deserialize)]
struct RestTag {
    name: String,
    commit: RestTagCommit,
}

#[derive(Deserialize)]
struct RestTagCommit {
    sha: String,
}

#[derive(Deserialize)]
struct RestMilestone {
    node_id: String,
    number: u64,
    title: String,
    #[serde(default)]
    description: Option<String>,
    state: String,
    #[serde(default)]
    due_on: Option<String>,
    #[serde(default)]
    open_issues: u32,
    #[serde(default)]
    closed_issues: u32,
    updated_at: String,
}

#[derive(Deserialize)]
struct RestCompare {
    #[serde(default)]
    commits: Vec<RestCommitEntry>,
}

#[derive(Deserialize)]
struct RestCommitEntry {
    sha: String,
    commit: RestCommitDetails,
    #[serde(default)]
    author: Option<RestUser>,
}

#[derive(Deserialize)]
struct RestCommitDetails {
    message: String,
    #[serde(default)]
    committer: Option<RestCommitDate>,
}

#[derive(Deserialize)]
struct RestCommitDate {
    #[serde(default)]
    date: String,
}

#[derive(Deserialize)]
struct RestCommitPull {
    node_id: String,
    number: u64,
    title: String,
    #[serde(default)]
    user: Option<RestUser>,
    #[serde(default)]
    merged_at: Option<String>,
    #[serde(default)]
    html_url: String,
}

#[derive(Deserialize)]
struct RestMilestoneItem {
    node_id: String,
    number: u64,
    title: String,
    state: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    pull_request: Option<RestPrStub>,
}

#[derive(Deserialize)]
struct RestPrStub {
    #[serde(default)]
    merged_at: Option<String>,
}

#[derive(Deserialize)]
struct RestGenerateNotes {
    name: String,
    body: String,
}

#[derive(Deserialize)]
struct GqlClosingResponse {
    data: Option<GqlClosingData>,
    #[serde(default)]
    errors: Option<Vec<GqlError>>,
}

#[derive(Deserialize)]
struct GqlError {
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlClosingData {
    #[serde(default)]
    nodes: Vec<Option<GqlClosingPr>>,
    #[serde(default)]
    rate_limit: Option<GqlCost>,
}

#[derive(Deserialize)]
struct GqlCost {
    cost: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlClosingPr {
    #[serde(default)]
    closing_issues_references: Option<GqlClosingIssuesConn>,
}

#[derive(Deserialize)]
struct GqlClosingIssuesConn {
    #[serde(default)]
    nodes: Vec<Option<GqlClosingIssue>>,
}

#[derive(Deserialize)]
struct GqlClosingIssue {
    id: String,
    number: u64,
    title: String,
    state: String,
    url: String,
}

const CLOSING_ISSUES_QUERY: &str = "query($ids: [ID!]!) {
  nodes(ids: $ids) {
    ... on PullRequest {
      closingIssuesReferences(first: 25) {
        nodes { id number title state url }
      }
    }
  }
  rateLimit { cost }
}";

fn parse_last_page(link: Option<&str>) -> Option<u32> {
    let link = link?;
    for part in link.split(',') {
        if part.contains("rel=\"last\"") {
            let start = part.find("page=")? + 5;
            let digits: String = part[start..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            return digits.parse::<u32>().ok();
        }
    }
    None
}

/// Percent-encodes one path segment or query value: only RFC 3986 unreserved characters stay,
/// so a ref holding `/`, `+`, `#`, `?` or a space cannot change the URL's shape.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `repos/{owner}/{name}`, encoded. Paths here leave out the API host: `rest_get` adds it.
pub(super) fn repo_path(repo: &RepoRef) -> String {
    format!("repos/{}/{}", encode(&repo.owner), encode(&repo.name))
}

fn releases_path(repo: &RepoRef, page: u32) -> String {
    format!(
        "{}/releases?per_page={RELEASES_PER_PAGE}&page={page}",
        repo_path(repo)
    )
}

fn tags_path(repo: &RepoRef, page: u32) -> String {
    format!(
        "{}/tags?per_page={TAGS_PER_PAGE}&page={page}",
        repo_path(repo)
    )
}

fn milestones_path(repo: &RepoRef, page: u32) -> String {
    format!(
        "{}/milestones?state=all&per_page={MILESTONES_PER_PAGE}&page={page}",
        repo_path(repo)
    )
}

fn compare_path(repo: &RepoRef, base: &str, target: &str, page: u32) -> String {
    format!(
        "{}/compare/{}...{}?per_page=100&page={page}",
        repo_path(repo),
        encode(base),
        encode(target)
    )
}

fn commits_path(repo: &RepoRef, target: &str, page: u32) -> String {
    format!(
        "{}/commits?sha={}&per_page=100&page={page}",
        repo_path(repo),
        encode(target)
    )
}

fn commit_pulls_path(repo: &RepoRef, sha: &str) -> String {
    format!("{}/commits/{}/pulls", repo_path(repo), encode(sha))
}

fn milestone_items_path(repo: &RepoRef, milestone_number: u64, page: u32) -> String {
    format!(
        "{}/issues?milestone={milestone_number}&state=all&per_page=100&page={page}",
        repo_path(repo)
    )
}

fn release_path(repo: &RepoRef, database_id: u64) -> String {
    format!("{}/releases/{database_id}", repo_path(repo))
}

/// The most pages of a milestone's issues and PRs read for one comparison (100 a page).
const MAX_CANDIDATE_PAGES: u32 = 20;

/// Reads pages `1..` of a REST list while its `Link` header has a `rel="next"`, up to `max_pages`,
/// and sums what they spent. `fetch` asks for one page.
async fn collect_pages<T, F, Fut>(
    mut fetch: F,
    max_pages: u32,
    what: &str,
) -> Result<Metered<Vec<T>>, GithubError>
where
    T: serde::de::DeserializeOwned,
    F: FnMut(u32) -> Fut,
    Fut: std::future::Future<Output = Result<Answer, GithubError>>,
{
    let mut items = Vec::new();
    let mut usage = Usage::NONE;
    let mut page = 1;
    loop {
        let answer = fetch(page).await?;
        usage = usage.plus(Usage::rest(1));
        if !answer.status.is_success() {
            return Err(error_for(answer.status, &answer.headers, what));
        }
        let parsed: Vec<T> = serde_json::from_str(&answer.body)
            .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
        items.extend(parsed);
        if !has_next_page(header_text(&answer.headers, "link")) || page >= max_pages {
            break;
        }
        page += 1;
    }
    Ok(Metered {
        value: items,
        usage,
    })
}

/// What a write's status means: `None` for success. A `502`, `503` or `504` is a gateway that
/// may have passed the write on, so it is `NoAnswer`, never a refusal.
fn write_failure(
    status: StatusCode,
    headers: &reqwest::header::HeaderMap,
    what: &str,
) -> Option<GithubError> {
    if matches!(
        status,
        StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
    ) {
        return Some(GithubError::NoAnswer(format!(
            "{what}: HTTP {}",
            status.as_u16()
        )));
    }
    (!status.is_success()).then(|| error_for(status, headers, what))
}

/// The closed issues that merged PRs close, what the query cost, and why the list may be short.
#[derive(Debug, Default, PartialEq, Eq)]
struct ClosingIssues {
    issues: Vec<IncludedIssue>,
    usage: Usage,
    reasons: Vec<String>,
}

/// Reads the `closingIssuesReferences` answer. GraphQL errors next to data keep that data and
/// become reasons the coverage is incomplete; errors with no data are an error.
fn read_closing_issues(body: &str) -> Result<ClosingIssues, GithubError> {
    let parsed: GqlClosingResponse = serde_json::from_str(body)
        .map_err(|e| GithubError::Unexpected(format!("linked closed issues: {e}")))?;
    let messages: Vec<String> = parsed
        .errors
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.message)
        .collect();
    let Some(data) = parsed.data else {
        let why = if messages.is_empty() {
            "GitHub answered no data".to_string()
        } else {
            messages.join("; ")
        };
        return Err(GithubError::Unexpected(format!(
            "linked closed issues: {why}"
        )));
    };
    let mut out = ClosingIssues {
        reasons: messages
            .into_iter()
            .map(|m| format!("Some linked closed issues could not be read: {m}"))
            .collect(),
        ..ClosingIssues::default()
    };
    if let Some(cost) = data.rate_limit {
        out.usage = Usage::graphql(cost.cost);
    }
    let mut seen = BTreeSet::new();
    for node in data.nodes.into_iter().flatten() {
        if let Some(conn) = node.closing_issues_references {
            for issue in conn.nodes.into_iter().flatten() {
                if issue.state.eq_ignore_ascii_case("closed") && seen.insert(issue.id.clone()) {
                    out.issues.push(IncludedIssue {
                        node_id: issue.id,
                        number: issue.number,
                        title: issue.title,
                        state: "closed".to_string(),
                        html_url: issue.url,
                    });
                }
            }
        }
    }
    Ok(out)
}

async fn rest_write(
    client: &RealGithub,
    method: reqwest::Method,
    url: &str,
    body: &serde_json::Value,
    what: &str,
) -> Result<Answer, GithubError> {
    let token = client
        .token
        .read()
        .map_err(|_| GithubError::Unexpected("token lock poisoned".into()))?
        .clone();
    let request = client
        .http
        .request(method, url)
        .header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"))
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header("X-GitHub-Api-Version", super::API_VERSION)
        .header(reqwest::header::USER_AGENT, super::USER_AGENT)
        .json(body);
    let response = request.send().await.map_err(|e| {
        if e.is_connect() {
            GithubError::Network(e.to_string())
        } else {
            GithubError::NoAnswer(e.to_string())
        }
    })?;
    let status = response.status();
    let headers = response.headers().clone();
    let text = response
        .text()
        .await
        .map_err(|e| GithubError::NoAnswer(e.to_string()))?;
    let answer = Answer {
        status,
        headers,
        body: text,
    };
    client.observe(&answer);
    match write_failure(status, &answer.headers, what) {
        Some(error) => Err(error),
        None => Ok(answer),
    }
}

pub(super) async fn list_releases(
    client: &RealGithub,
    query: ReleasesQuery,
) -> Result<Metered<Conditional<ReleasesPage>>, GithubError> {
    let path = releases_path(&query.repo, query.page);
    let what = format!("releases of {}", query.repo.full_name());
    let answer = client.rest_get(&path, query.etag.as_deref()).await?;
    if answer.status == StatusCode::NOT_MODIFIED {
        return Ok(Metered {
            value: Conditional::NotModified,
            usage: Usage::NONE,
        });
    }
    if !answer.status.is_success() {
        return Err(error_for(answer.status, &answer.headers, &what));
    }
    let items: Vec<RestRelease> = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
    let link = header_text(&answer.headers, "link");
    let etag = header_text(&answer.headers, "etag").map(str::to_string);
    let releases = items
        .into_iter()
        .map(|r| r.into_model(query.repo.clone()))
        .collect();
    Ok(Metered {
        value: Conditional::Modified {
            value: ReleasesPage {
                releases,
                has_next: has_next_page(link),
                last_page: parse_last_page(link),
            },
            etag,
        },
        usage: Usage::rest(1),
    })
}

pub(super) async fn list_tags(
    client: &RealGithub,
    query: TagsQuery,
) -> Result<Metered<Conditional<TagsPage>>, GithubError> {
    let path = tags_path(&query.repo, query.page);
    let what = format!("tags of {}", query.repo.full_name());
    let answer = client.rest_get(&path, query.etag.as_deref()).await?;
    if answer.status == StatusCode::NOT_MODIFIED {
        return Ok(Metered {
            value: Conditional::NotModified,
            usage: Usage::NONE,
        });
    }
    if !answer.status.is_success() {
        return Err(error_for(answer.status, &answer.headers, &what));
    }
    let items: Vec<RestTag> = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
    let link = header_text(&answer.headers, "link");
    let etag = header_text(&answer.headers, "etag").map(str::to_string);
    // GitHub's `/repos/{o}/{r}/tags` already resolves annotated tags to their commit SHA.
    let tags = items
        .into_iter()
        .map(|t| Tag {
            repo: query.repo.clone(),
            name: t.name,
            commit_oid: t.commit.sha,
        })
        .collect();
    Ok(Metered {
        value: Conditional::Modified {
            value: TagsPage {
                tags,
                has_next: has_next_page(link),
                last_page: parse_last_page(link),
            },
            etag,
        },
        usage: Usage::rest(1),
    })
}

pub(super) async fn list_milestones(
    client: &RealGithub,
    query: MilestonesQuery,
) -> Result<Metered<Conditional<MilestonesPage>>, GithubError> {
    let path = milestones_path(&query.repo, query.page);
    let what = format!("milestones of {}", query.repo.full_name());
    let answer = client.rest_get(&path, query.etag.as_deref()).await?;
    if answer.status == StatusCode::NOT_MODIFIED {
        return Ok(Metered {
            value: Conditional::NotModified,
            usage: Usage::NONE,
        });
    }
    if !answer.status.is_success() {
        return Err(error_for(answer.status, &answer.headers, &what));
    }
    let items: Vec<RestMilestone> = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
    let link = header_text(&answer.headers, "link");
    let etag = header_text(&answer.headers, "etag").map(str::to_string);
    let milestones = items
        .into_iter()
        .map(|m| RepoMilestone {
            node_id: m.node_id,
            repo: query.repo.clone(),
            number: m.number,
            title: m.title,
            description: m.description.unwrap_or_default(),
            state: m.state,
            due_on: m.due_on,
            open_issues: m.open_issues,
            closed_issues: m.closed_issues,
            updated_at: m.updated_at,
        })
        .collect();
    Ok(Metered {
        value: Conditional::Modified {
            value: MilestonesPage {
                milestones,
                has_next: has_next_page(link),
                last_page: parse_last_page(link),
            },
            etag,
        },
        usage: Usage::rest(1),
    })
}

pub(super) async fn compare_release_commits(
    client: &RealGithub,
    query: CompareCommitsQuery,
) -> Result<Metered<CompareCommitsResult>, GithubError> {
    let mut usage = Usage::NONE;
    let mut incomplete_reasons = Vec::new();
    let page = query
        .page_cursor
        .as_deref()
        .and_then(|c| c.parse::<u32>().ok())
        .unwrap_or(1);

    let (entries, next_cursor) = if let Some(base) = &query.base_oid {
        let path = compare_path(&query.repo, base, &query.target_oid, page);
        let what = format!("compare {base}...{}", query.target_oid);
        let answer = client.rest_get(&path, None).await?;
        usage = usage.plus(Usage::rest(1));
        if !answer.status.is_success() {
            return Err(error_for(answer.status, &answer.headers, &what));
        }
        let parsed: RestCompare = serde_json::from_str(&answer.body)
            .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
        let next =
            has_next_page(header_text(&answer.headers, "link")).then(|| (page + 1).to_string());
        (parsed.commits, next)
    } else {
        let path = commits_path(&query.repo, &query.target_oid, page);
        let what = format!("commits of {}", query.target_oid);
        let answer = client.rest_get(&path, None).await?;
        usage = usage.plus(Usage::rest(1));
        if !answer.status.is_success() {
            return Err(error_for(answer.status, &answer.headers, &what));
        }
        let parsed: Vec<RestCommitEntry> = serde_json::from_str(&answer.body)
            .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
        let next =
            has_next_page(header_text(&answer.headers, "link")).then(|| (page + 1).to_string());
        (parsed, next)
    };

    let mut commits = Vec::with_capacity(entries.len());
    let mut raw_prs = Vec::new();
    // Cap per-commit PR association lookups to protect rate limits; surface incomplete coverage if
    // more commits exist.
    const MAX_COMMIT_PR_LOOKUPS: usize = 30;
    if entries.len() > MAX_COMMIT_PR_LOOKUPS {
        incomplete_reasons.push(format!(
            "Checked PR associations for the first {MAX_COMMIT_PR_LOOKUPS} of {} commits.",
            entries.len()
        ));
    }

    for (idx, entry) in entries.into_iter().enumerate() {
        let headline = entry
            .commit
            .message
            .lines()
            .next()
            .unwrap_or_default()
            .to_string();
        let committed_at = entry.commit.committer.map(|c| c.date).unwrap_or_default();
        let author_login = entry
            .author
            .map(|a| a.login)
            .unwrap_or_else(|| "unknown".to_string());
        let sha = entry.sha;
        commits.push(ReleaseCommit {
            oid: sha.clone(),
            headline,
            author_login,
            committed_at,
        });
        if idx < MAX_COMMIT_PR_LOOKUPS {
            let pr_path = commit_pulls_path(&query.repo, &sha);
            match client.rest_get(&pr_path, None).await {
                Ok(ans) if ans.status.is_success() => {
                    usage = usage.plus(Usage::rest(1));
                    if let Ok(pulls) = serde_json::from_str::<Vec<RestCommitPull>>(&ans.body) {
                        for pr in pulls {
                            if let Some(merged_at) = pr.merged_at {
                                raw_prs.push(IncludedPr {
                                    node_id: pr.node_id,
                                    number: pr.number,
                                    title: pr.title,
                                    author_login: pr
                                        .user
                                        .map(|u| u.login)
                                        .unwrap_or_else(|| "ghost".to_string()),
                                    merged_at,
                                    html_url: pr.html_url,
                                });
                            }
                        }
                    }
                }
                _ => {
                    incomplete_reasons.push(format!(
                        "Could not resolve PR associations for commit {sha}."
                    ));
                }
            }
        }
    }

    let merged_prs = dedup_prs(raw_prs);
    let mut raw_issues = Vec::new();
    if !merged_prs.is_empty() {
        let pr_ids: Vec<String> = merged_prs.iter().map(|p| p.node_id.clone()).collect();
        match client
            .graphql(CLOSING_ISSUES_QUERY, serde_json::json!({ "ids": pr_ids }))
            .await
        {
            Ok(ans) if ans.status.is_success() => match read_closing_issues(&ans.body) {
                Ok(closing) => {
                    usage = usage.plus(closing.usage);
                    raw_issues.extend(closing.issues);
                    incomplete_reasons.extend(closing.reasons);
                }
                Err(err) => incomplete_reasons.push(format!(
                    "Could not resolve linked closed issues for merged PRs: {err}"
                )),
            },
            _ => {
                incomplete_reasons
                    .push("Could not resolve linked closed issues for merged PRs.".to_string());
            }
        }
    }

    let closed_issues = dedup_issues(raw_issues);
    let coverage = if incomplete_reasons.is_empty() {
        ComparisonCoverage::Complete
    } else {
        ComparisonCoverage::Incomplete {
            reasons: incomplete_reasons,
        }
    };

    Ok(Metered {
        value: CompareCommitsResult {
            commits,
            merged_prs,
            closed_issues,
            coverage,
            next_cursor,
        },
        usage,
    })
}

pub(super) async fn list_milestone_candidates(
    client: &RealGithub,
    query: MilestoneCandidatesQuery,
) -> Result<Metered<Vec<MilestoneCandidate>>, GithubError> {
    let what = format!(
        "milestone {} items of {}",
        query.milestone_number,
        query.repo.full_name()
    );
    let items: Metered<Vec<RestMilestoneItem>> = collect_pages(
        |page| {
            let path = milestone_items_path(&query.repo, query.milestone_number, page);
            async move { client.rest_get(&path, None).await }
        },
        MAX_CANDIDATE_PAGES,
        &what,
    )
    .await?;
    Ok(Metered {
        value: items.value.into_iter().map(candidate_from).collect(),
        usage: items.usage,
    })
}

fn candidate_from(item: RestMilestoneItem) -> MilestoneCandidate {
    let (kind, merged) = match item.pull_request {
        Some(pr) => (CandidateKind::PullRequest, pr.merged_at.is_some()),
        None => (CandidateKind::Issue, false),
    };
    MilestoneCandidate {
        node_id: item.node_id,
        number: item.number,
        title: item.title,
        kind,
        state: item.state,
        merged,
        html_url: item.html_url,
    }
}

pub(super) async fn generate_release_notes(
    client: &RealGithub,
    input: GenerateNotesInput,
) -> Result<Metered<GeneratedNotesResponse>, GithubError> {
    let url = format!("{API}/{}/releases/generate-notes", repo_path(&input.repo));
    let what = format!("generate notes for {}", input.tag_name);
    let mut payload = serde_json::json!({
        "tag_name": input.tag_name,
        "target_commitish": input.target_commitish,
    });
    if let Some(prev) = input.previous_tag_name
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert("previous_tag_name".into(), serde_json::Value::String(prev));
    }
    let answer = rest_write(client, reqwest::Method::POST, &url, &payload, &what).await?;
    let parsed: RestGenerateNotes = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
    Ok(Metered {
        value: GeneratedNotesResponse {
            name: parsed.name,
            body: parsed.body,
        },
        usage: Usage::rest(1),
    })
}

pub(super) async fn create_release_draft(
    client: &RealGithub,
    draft: NewReleaseDraft,
) -> Result<Metered<RemoteRelease>, GithubError> {
    let url = format!("{API}/{}/releases", repo_path(&draft.repo));
    let what = format!("create release draft {}", draft.tag_name);
    let payload = serde_json::json!({
        "tag_name": draft.tag_name,
        "target_commitish": draft.target_commitish,
        "name": draft.name,
        "body": draft.body,
        "draft": true,
        "prerelease": draft.prerelease,
    });
    let answer = rest_write(client, reqwest::Method::POST, &url, &payload, &what).await?;
    let parsed: RestRelease = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
    Ok(Metered {
        value: parsed.into_model(draft.repo),
        usage: Usage::rest(1),
    })
}

pub(super) async fn update_release(
    client: &RealGithub,
    patch: ReleasePatch,
) -> Result<Metered<RemoteRelease>, GithubError> {
    let url = format!("{API}/{}", release_path(&patch.repo, patch.database_id));
    let what = format!("update release {}", patch.database_id);
    let mut map = serde_json::Map::new();
    if let Some(tag_name) = patch.tag_name {
        map.insert("tag_name".into(), serde_json::Value::String(tag_name));
    }
    if let Some(target_commitish) = patch.target_commitish {
        map.insert(
            "target_commitish".into(),
            serde_json::Value::String(target_commitish),
        );
    }
    if let Some(name) = patch.name {
        map.insert("name".into(), serde_json::Value::String(name));
    }
    if let Some(body) = patch.body {
        map.insert("body".into(), serde_json::Value::String(body));
    }
    if let Some(draft) = patch.draft {
        map.insert("draft".into(), serde_json::Value::Bool(draft));
    }
    if let Some(prerelease) = patch.prerelease {
        map.insert("prerelease".into(), serde_json::Value::Bool(prerelease));
    }
    let payload = serde_json::Value::Object(map);
    let answer = rest_write(client, reqwest::Method::PATCH, &url, &payload, &what).await?;
    let parsed: RestRelease = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
    Ok(Metered {
        value: parsed.into_model(patch.repo),
        usage: Usage::rest(1),
    })
}

pub(super) async fn get_release(
    client: &RealGithub,
    repo: RepoRef,
    database_id: u64,
) -> Result<Metered<Option<RemoteRelease>>, GithubError> {
    let path = release_path(&repo, database_id);
    let what = format!("release {database_id}");
    let answer = client.rest_get(&path, None).await?;
    if answer.status == StatusCode::NOT_FOUND {
        return Ok(Metered {
            value: None,
            usage: Usage::rest(1),
        });
    }
    if !answer.status.is_success() {
        return Err(error_for(answer.status, &answer.headers, &what));
    }
    let parsed: RestRelease = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
    Ok(Metered {
        value: Some(parsed.into_model(repo)),
        usage: Usage::rest(1),
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use reqwest::header::{HeaderMap, HeaderValue};

    use super::*;

    fn repo() -> RepoRef {
        RepoRef::new("kuxyy", "pard")
    }

    #[test]
    fn an_untagged_draft_with_a_null_tag_name_is_kept_with_an_empty_tag() {
        let body = r#"[{"id":7,"node_id":"RE_7","tag_name":null,"target_commitish":"main",
            "name":"Next","body":null,"draft":true,"prerelease":false,"author":null,
            "created_at":"2026-12-10T10:00:00Z","published_at":null,
            "updated_at":"2026-12-10T10:00:00Z","html_url":"https://github.com/kuxyy/pard/releases/7"}]"#;
        let items: Vec<RestRelease> = serde_json::from_str(body).unwrap();
        let release = items.into_iter().next().unwrap().into_model(repo());
        assert_eq!(
            (release.node_id.as_str(), release.tag_name.as_str()),
            ("RE_7", "")
        );
        assert!(release.draft);
    }

    #[test]
    fn graphql_errors_next_to_closing_issues_make_the_coverage_incomplete() {
        let body = r#"{"data":{"nodes":[
            {"closingIssuesReferences":{"nodes":[
              {"id":"I_1","number":1,"title":"Fixed","state":"CLOSED","url":"u1"}]}},
            null],
            "rateLimit":{"cost":1}},
          "errors":[{"type":"FORBIDDEN","message":"Resource not accessible by integration"}]}"#;
        let closing = read_closing_issues(body).unwrap();
        assert_eq!(
            closing.issues.len(),
            1,
            "the data GitHub did answer is kept"
        );
        assert_eq!(closing.usage, Usage::graphql(1));
        assert_eq!(closing.reasons.len(), 1);
        assert!(closing.reasons[0].contains("Resource not accessible"));

        let clean = r#"{"data":{"nodes":[],"rateLimit":{"cost":1}}}"#;
        assert!(read_closing_issues(clean).unwrap().reasons.is_empty());
    }

    #[test]
    fn graphql_errors_with_no_closing_issues_data_are_an_error() {
        let body = r#"{"data":null,"errors":[{"type":"FORBIDDEN","message":"Nope"}]}"#;
        assert_eq!(
            read_closing_issues(body).unwrap_err(),
            GithubError::Unexpected("linked closed issues: Nope".into())
        );
    }

    #[test]
    fn a_503_on_a_release_write_is_no_answer_like_502_and_504() {
        let headers = HeaderMap::new();
        for status in [
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::GATEWAY_TIMEOUT,
        ] {
            assert!(
                matches!(
                    write_failure(status, &headers, "update release 1"),
                    Some(GithubError::NoAnswer(_))
                ),
                "{status}"
            );
        }
        assert_eq!(write_failure(StatusCode::OK, &headers, "x"), None);
        assert!(matches!(
            write_failure(StatusCode::UNPROCESSABLE_ENTITY, &headers, "x"),
            Some(GithubError::Unexpected(_))
        ));
    }

    #[test]
    fn refs_are_percent_encoded_and_paths_leave_the_host_to_rest_get() {
        assert_eq!(
            compare_path(&repo(), "release/1.0", "feat+x#1 y", 2),
            "repos/kuxyy/pard/compare/release%2F1.0...feat%2Bx%231%20y?per_page=100&page=2"
        );
        assert_eq!(
            commits_path(&repo(), "a b&c", 1),
            "repos/kuxyy/pard/commits?sha=a%20b%26c&per_page=100&page=1"
        );
        assert_eq!(
            commit_pulls_path(&repo(), "abc123"),
            "repos/kuxyy/pard/commits/abc123/pulls"
        );
        for path in [
            releases_path(&repo(), 1),
            tags_path(&repo(), 1),
            milestones_path(&repo(), 1),
            milestone_items_path(&repo(), 3, 1),
            release_path(&repo(), 9),
        ] {
            assert!(path.starts_with("repos/kuxyy/pard/"), "{path}");
        }
    }

    fn page(body: &str, next: Option<u32>) -> Answer {
        let mut headers = HeaderMap::new();
        if let Some(next) = next {
            let link = format!(
                "<https://api.github.com/repositories/1/issues?milestone=3&page={next}>; rel=\"next\""
            );
            headers.insert("link", HeaderValue::from_str(&link).unwrap());
        }
        Answer {
            status: StatusCode::OK,
            headers,
            body: body.to_string(),
        }
    }

    fn item(number: u64) -> String {
        format!(
            r#"{{"node_id":"I_{number}","number":{number},"title":"t","state":"open","html_url":"u"}}"#
        )
    }

    #[tokio::test]
    async fn milestone_candidates_follow_every_next_page_and_sum_their_usage() {
        let asked = RefCell::new(Vec::new());
        let pages = RefCell::new(std::collections::VecDeque::from([
            page(&format!("[{},{}]", item(1), item(2)), Some(2)),
            page(&format!("[{}]", item(3)), Some(3)),
            page(&format!("[{}]", item(4)), None),
        ]));
        let read: Metered<Vec<RestMilestoneItem>> = collect_pages(
            |n| {
                asked.borrow_mut().push(n);
                let answer = pages.borrow_mut().pop_front().unwrap();
                async move { Ok(answer) }
            },
            MAX_CANDIDATE_PAGES,
            "milestone 3",
        )
        .await
        .unwrap();
        assert_eq!(
            read.value.iter().map(|i| i.number).collect::<Vec<_>>(),
            [1, 2, 3, 4]
        );
        assert_eq!(read.usage, Usage::rest(3));
        assert_eq!(*asked.borrow(), [1, 2, 3]);
    }

    #[tokio::test]
    async fn milestone_candidates_stop_at_the_page_cap() {
        let read: Metered<Vec<RestMilestoneItem>> = collect_pages(
            |n| {
                let answer = page(&format!("[{}]", item(u64::from(n))), Some(n + 1));
                async move { Ok(answer) }
            },
            2,
            "milestone 3",
        )
        .await
        .unwrap();
        assert_eq!(read.value.len(), 2);
        assert_eq!(read.usage, Usage::rest(2));
    }
}
