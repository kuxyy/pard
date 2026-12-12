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
    #[serde(default)]
    tag_name: String,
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
            tag_name: self.tag_name,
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
    if status == StatusCode::BAD_GATEWAY || status == StatusCode::GATEWAY_TIMEOUT {
        return Err(GithubError::NoAnswer(format!(
            "{what}: HTTP {}",
            status.as_u16()
        )));
    }
    if !status.is_success() {
        return Err(error_for(status, &answer.headers, what));
    }
    Ok(answer)
}

pub(super) async fn list_releases(
    client: &RealGithub,
    query: ReleasesQuery,
) -> Result<Metered<Conditional<ReleasesPage>>, GithubError> {
    let url = format!(
        "{API}/repos/{}/releases?per_page={RELEASES_PER_PAGE}&page={}",
        query.repo.full_name(),
        query.page
    );
    let what = format!("releases of {}", query.repo.full_name());
    let answer = client.rest_get(&url, query.etag.as_deref()).await?;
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
    let url = format!(
        "{API}/repos/{}/tags?per_page={TAGS_PER_PAGE}&page={}",
        query.repo.full_name(),
        query.page
    );
    let what = format!("tags of {}", query.repo.full_name());
    let answer = client.rest_get(&url, query.etag.as_deref()).await?;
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
    let url = format!(
        "{API}/repos/{}/milestones?state=all&per_page={MILESTONES_PER_PAGE}&page={}",
        query.repo.full_name(),
        query.page
    );
    let what = format!("milestones of {}", query.repo.full_name());
    let answer = client.rest_get(&url, query.etag.as_deref()).await?;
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
        let url = format!(
            "{API}/repos/{}/compare/{base}...{}?per_page=100&page={page}",
            query.repo.full_name(),
            query.target_oid
        );
        let what = format!("compare {base}...{}", query.target_oid);
        let answer = client.rest_get(&url, None).await?;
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
        let url = format!(
            "{API}/repos/{}/commits?sha={}&per_page=100&page={page}",
            query.repo.full_name(),
            query.target_oid
        );
        let what = format!("commits of {}", query.target_oid);
        let answer = client.rest_get(&url, None).await?;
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
            let pr_url = format!("{API}/repos/{}/commits/{sha}/pulls", query.repo.full_name());
            match client.rest_get(&pr_url, None).await {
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
            Ok(ans) if ans.status.is_success() => {
                if let Ok(parsed) = serde_json::from_str::<GqlClosingResponse>(&ans.body)
                    && let Some(data) = parsed.data
                {
                    if let Some(cost) = data.rate_limit {
                        usage = usage.plus(Usage::graphql(cost.cost));
                    }
                    let mut seen = BTreeSet::new();
                    for node in data.nodes.into_iter().flatten() {
                        if let Some(conn) = node.closing_issues_references {
                            for issue in conn.nodes.into_iter().flatten() {
                                if issue.state.eq_ignore_ascii_case("closed")
                                    && seen.insert(issue.id.clone())
                                {
                                    raw_issues.push(IncludedIssue {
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
                } else {
                    incomplete_reasons
                        .push("Could not parse linked closed issues for merged PRs.".to_string());
                }
            }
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
    let url = format!(
        "{API}/repos/{}/issues?milestone={}&state=all&per_page=100",
        query.repo.full_name(),
        query.milestone_number
    );
    let what = format!(
        "milestone {} items of {}",
        query.milestone_number,
        query.repo.full_name()
    );
    let answer = client.rest_get(&url, None).await?;
    if !answer.status.is_success() {
        return Err(error_for(answer.status, &answer.headers, &what));
    }
    let items: Vec<RestMilestoneItem> = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("{what}: {e}")))?;
    let candidates = items
        .into_iter()
        .map(|item| {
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
        })
        .collect();
    Ok(Metered {
        value: candidates,
        usage: Usage::rest(1),
    })
}

pub(super) async fn generate_release_notes(
    client: &RealGithub,
    input: GenerateNotesInput,
) -> Result<Metered<GeneratedNotesResponse>, GithubError> {
    let url = format!(
        "{API}/repos/{}/releases/generate-notes",
        input.repo.full_name()
    );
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
    let url = format!("{API}/repos/{}/releases", draft.repo.full_name());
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
    let url = format!(
        "{API}/repos/{}/releases/{}",
        patch.repo.full_name(),
        patch.database_id
    );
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
    let url = format!("{API}/repos/{}/releases/{database_id}", repo.full_name());
    let what = format!("release {database_id}");
    let answer = client.rest_get(&url, None).await?;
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
