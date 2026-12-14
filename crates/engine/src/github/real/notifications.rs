//! Real GitHub REST calls for Milestone 8 (Inbox):
//! - `GET /notifications?all=true&per_page=50&page=N` with `If-None-Match` and `X-Poll-Interval`
//! - `PATCH /notifications/threads/{id}` expecting `205 Reset Content`
//! - `DELETE /notifications/threads/{id}` ("Mark a thread as done") expecting `204 No Content`

use reqwest::StatusCode;
use reqwest::header::{self, HeaderMap};
use serde::Deserialize;

use super::{
    API, API_VERSION, Answer, RealGithub, USER_AGENT, comment_writes, has_next_page, last_page,
};
use crate::github::{
    Conditional, GithubError, Metered, NOTIFICATIONS_PER_PAGE, NotificationsPage,
    NotificationsQuery, NotificationsResponse, Usage,
};
use crate::inbox::model::{RemoteNotification, parse_subject_number};
use crate::model::RepoRef;

impl RealGithub {
    pub(super) async fn list_notifications_impl(
        &self,
        query: NotificationsQuery,
    ) -> Result<Metered<NotificationsResponse>, GithubError> {
        let path = format!(
            "notifications?all={}&per_page={}&page={}",
            query.all, NOTIFICATIONS_PER_PAGE, query.page
        );
        let answer = self.rest_get(&path, query.etag.as_deref()).await?;
        parse_notifications_answer(&answer)
    }

    pub(super) async fn mark_notification_read_impl(
        &self,
        thread_id: &str,
    ) -> Result<Metered<()>, GithubError> {
        let request = self
            .http
            .patch(format!("{API}/notifications/threads/{thread_id}"))
            .bearer_auth(self.token())
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .header(header::USER_AGENT, USER_AGENT)
            .timeout(std::time::Duration::from_secs(
                comment_writes::WRITE_TIMEOUT_SECS,
            ));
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
        parse_mark_read_answer(&answer, thread_id)
    }

    pub(super) async fn mark_notification_done_impl(
        &self,
        thread_id: &str,
    ) -> Result<Metered<()>, GithubError> {
        let request = self
            .http
            .delete(format!("{API}/notifications/threads/{thread_id}"))
            .bearer_auth(self.token())
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .header(header::USER_AGENT, USER_AGENT)
            .timeout(std::time::Duration::from_secs(
                comment_writes::WRITE_TIMEOUT_SECS,
            ));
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
        parse_mark_done_answer(&answer, thread_id)
    }
}

pub(crate) fn poll_interval_secs(headers: &HeaderMap) -> Option<u64> {
    headers
        .get("x-poll-interval")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

pub(crate) fn parse_notifications_answer(
    answer: &Answer,
) -> Result<Metered<NotificationsResponse>, GithubError> {
    let poll_interval = poll_interval_secs(&answer.headers);
    if answer.status == StatusCode::NOT_MODIFIED {
        return Ok(Metered {
            value: NotificationsResponse {
                outcome: Conditional::NotModified,
                poll_interval_secs: poll_interval,
            },
            usage: Usage::NONE,
        });
    }
    if !answer.status.is_success() {
        return Err(super::error_for(
            answer.status,
            &answer.headers,
            "notifications",
        ));
    }
    let raw: Vec<RawNotification> = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("invalid notifications JSON: {e}")))?;
    let mut threads = Vec::with_capacity(raw.len());
    for item in raw {
        let Some((owner, name)) = item.repository.full_name.split_once('/') else {
            continue;
        };
        let subject_number = parse_subject_number(item.subject.url.as_deref());
        threads.push(RemoteNotification {
            thread_id: item.id,
            repo: RepoRef::new(owner, name),
            repo_id: item
                .repository
                .node_id
                .or_else(|| item.repository.id.map(|id| id.to_string())),
            reason: item.reason,
            subject_type: item.subject.kind,
            subject_title: item.subject.title,
            subject_url: item.subject.url,
            latest_comment_url: item.subject.latest_comment_url,
            subject_id: None,
            subject_number,
            unread: item.unread,
            updated_at: item.updated_at,
            last_read_at: item.last_read_at,
        });
    }
    let etag = answer
        .headers
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let link = answer
        .headers
        .get(header::LINK)
        .and_then(|v| v.to_str().ok());
    Ok(Metered {
        value: NotificationsResponse {
            outcome: Conditional::Modified {
                value: NotificationsPage {
                    threads,
                    has_next: has_next_page(link),
                    last_page: last_page(link),
                },
                etag,
            },
            poll_interval_secs: poll_interval,
        },
        usage: Usage::rest(1),
    })
}

pub(crate) fn parse_mark_read_answer(
    answer: &Answer,
    thread_id: &str,
) -> Result<Metered<()>, GithubError> {
    if answer.status == StatusCode::RESET_CONTENT
        || answer.status == StatusCode::NO_CONTENT
        || answer.status == StatusCode::OK
    {
        return Ok(Metered {
            value: (),
            usage: Usage::rest(1),
        });
    }
    if answer.status == StatusCode::BAD_GATEWAY || answer.status == StatusCode::GATEWAY_TIMEOUT {
        return Err(GithubError::NoAnswer(format!(
            "HTTP {} marking thread {thread_id} read",
            answer.status.as_u16()
        )));
    }
    Err(super::error_for(
        answer.status,
        &answer.headers,
        &format!("notification thread {thread_id}"),
    ))
}

/// GitHub answers "Mark a thread as done" with `204 No Content`; `205` and `200` are taken as
/// done too. A `502`/`504` may have been applied, so it is retried (the DELETE is idempotent).
pub(crate) fn parse_mark_done_answer(
    answer: &Answer,
    thread_id: &str,
) -> Result<Metered<()>, GithubError> {
    if answer.status == StatusCode::NO_CONTENT
        || answer.status == StatusCode::RESET_CONTENT
        || answer.status == StatusCode::OK
    {
        return Ok(Metered {
            value: (),
            usage: Usage::rest(1),
        });
    }
    if answer.status == StatusCode::BAD_GATEWAY || answer.status == StatusCode::GATEWAY_TIMEOUT {
        return Err(GithubError::NoAnswer(format!(
            "HTTP {} marking thread {thread_id} done",
            answer.status.as_u16()
        )));
    }
    Err(super::error_for(
        answer.status,
        &answer.headers,
        &format!("notification thread {thread_id}"),
    ))
}

#[derive(Deserialize)]
struct RawNotification {
    id: String,
    unread: bool,
    reason: String,
    updated_at: String,
    last_read_at: Option<String>,
    subject: RawSubject,
    repository: RawRepository,
}

#[derive(Deserialize)]
struct RawSubject {
    title: String,
    url: Option<String>,
    latest_comment_url: Option<String>,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct RawRepository {
    id: Option<u64>,
    node_id: Option<String>,
    full_name: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn parses_304_with_x_poll_interval_at_zero_cost() {
        let mut headers = HeaderMap::new();
        headers.insert("x-poll-interval", HeaderValue::from_static("120"));
        let answer = Answer {
            status: StatusCode::NOT_MODIFIED,
            headers,
            body: String::new(),
        };
        let parsed = parse_notifications_answer(&answer).unwrap();
        assert_eq!(parsed.usage, Usage::NONE);
        assert_eq!(parsed.value.poll_interval_secs, Some(120));
        assert_eq!(parsed.value.outcome, Conditional::NotModified);
    }

    #[test]
    fn parses_200_including_check_suite_with_null_urls() {
        let mut headers = HeaderMap::new();
        headers.insert("x-poll-interval", HeaderValue::from_static("60"));
        headers.insert(header::ETAG, HeaderValue::from_static("\"etag-1\""));
        let body = r#"[
            {
                "id": "1001",
                "unread": true,
                "reason": "ci_activity",
                "updated_at": "2026-12-12T10:00:00Z",
                "last_read_at": null,
                "subject": {
                    "title": "CI workflow failed for main",
                    "url": null,
                    "latest_comment_url": null,
                    "type": "CheckSuite"
                },
                "repository": {
                    "id": 42,
                    "node_id": "R_42",
                    "full_name": "kuxyy/pard"
                }
            },
            {
                "id": "1002",
                "unread": false,
                "reason": "mention",
                "updated_at": "2026-12-12T09:00:00Z",
                "last_read_at": "2026-12-12T09:05:00Z",
                "subject": {
                    "title": "Fix focus race",
                    "url": "https://api.github.com/repos/kuxyy/pard/issues/25",
                    "latest_comment_url": "https://api.github.com/repos/kuxyy/pard/issues/comments/9",
                    "type": "Issue"
                },
                "repository": {
                    "id": 42,
                    "node_id": "R_42",
                    "full_name": "kuxyy/pard"
                }
            }
        ]"#;
        let answer = Answer {
            status: StatusCode::OK,
            headers,
            body: body.to_string(),
        };
        let parsed = parse_notifications_answer(&answer).unwrap();
        assert_eq!(parsed.usage, Usage::rest(1));
        assert_eq!(parsed.value.poll_interval_secs, Some(60));
        match parsed.value.outcome {
            Conditional::Modified { value, etag } => {
                assert_eq!(etag.as_deref(), Some("\"etag-1\""));
                assert_eq!(value.threads.len(), 2);
                assert_eq!(value.threads[0].subject_type, "CheckSuite");
                assert_eq!(value.threads[0].subject_url, None);
                assert_eq!(value.threads[0].subject_number, None);
                assert_eq!(value.threads[1].subject_number, Some(25));
                assert!(!value.threads[1].unread);
            }
            Conditional::NotModified => panic!("expected Modified"),
        }
    }

    #[test]
    fn accepts_205_reset_content_without_body() {
        let answer = Answer {
            status: StatusCode::RESET_CONTENT,
            headers: HeaderMap::new(),
            body: String::new(),
        };
        let parsed = parse_mark_read_answer(&answer, "1001").unwrap();
        assert_eq!(parsed.usage, Usage::rest(1));
    }

    fn answer(status: StatusCode) -> Answer {
        Answer {
            status,
            headers: HeaderMap::new(),
            body: String::new(),
        }
    }

    #[test]
    fn mark_done_accepts_204_no_content_at_one_request() {
        for status in [
            StatusCode::NO_CONTENT,
            StatusCode::RESET_CONTENT,
            StatusCode::OK,
        ] {
            let parsed = parse_mark_done_answer(&answer(status), "1001").unwrap();
            assert_eq!(parsed.usage, Usage::rest(1), "{status}");
        }
    }

    #[test]
    fn mark_done_retries_a_502_as_no_answer() {
        let err = parse_mark_done_answer(&answer(StatusCode::BAD_GATEWAY), "1001").unwrap_err();
        assert!(matches!(err, GithubError::NoAnswer(_)), "{err:?}");
    }

    #[test]
    fn mark_done_rejects_a_403() {
        let err = parse_mark_done_answer(&answer(StatusCode::FORBIDDEN), "1001").unwrap_err();
        assert!(matches!(err, GithubError::Unexpected(_)), "{err:?}");
    }
}
