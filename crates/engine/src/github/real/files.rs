//! Real GitHub REST calls for the projects sync file (ADR-0013, api-proof.md › Projects sync
//! file): repository access, creating a private repository, and reading and writing one file of
//! the default branch with its `ETag` and its blob `sha`.
//!
//! Reading what GitHub answered is done by the pure `parse_*` functions below, tested offline
//! with fixed answers; the HTTP calls are a thin layer on top.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::StatusCode;
use reqwest::header::{self, HeaderMap};
use serde::Deserialize;

use super::{API, API_VERSION, Answer, RealGithub, USER_AGENT, comment_writes, error_for, send};
use crate::github::{
    FileQuery, FileRead, FileWrite, FileWritten, GithubError, Metered, RepoAccess, Usage,
};
use crate::model::RepoRef;

impl RealGithub {
    pub(super) async fn repository_access_impl(
        &self,
        repo: RepoRef,
    ) -> Result<Metered<RepoAccess>, GithubError> {
        let path = format!("repos/{}/{}", repo.owner, repo.name);
        let answer = self.rest_get(&path, None).await?;
        parse_repository_access(&answer, &repo)
    }

    pub(super) async fn create_private_repository_impl(
        &self,
        name: String,
    ) -> Result<Metered<RepoRef>, GithubError> {
        let body = create_repository_body(&name);
        let answer = self
            .rest_write(self.http.post(format!("{API}/user/repos")), &body)
            .await?;
        parse_created_repository(&answer, &name)
    }

    pub(super) async fn read_file_impl(
        &self,
        query: FileQuery,
    ) -> Result<Metered<FileRead>, GithubError> {
        let path = format!(
            "repos/{}/{}/contents/{}",
            query.repo.owner, query.repo.name, query.path
        );
        let answer = self.rest_get(&path, query.etag.as_deref()).await?;
        parse_file_read(&answer, &query.path)
    }

    pub(super) async fn write_file_impl(
        &self,
        write: FileWrite,
    ) -> Result<Metered<FileWritten>, GithubError> {
        let url = format!(
            "{API}/repos/{}/{}/contents/{}",
            write.repo.owner, write.repo.name, write.path
        );
        let body = file_write_body(&write);
        let answer = self.rest_write(self.http.put(url), &body).await?;
        parse_file_write(&answer, &write.path)
    }

    /// A REST write: waits at most `WRITE_TIMEOUT_SECS` for the answer, and tells a request
    /// that never left (`Network`) from one whose answer was lost (`NoAnswer`).
    async fn rest_write(
        &self,
        request: reqwest::RequestBuilder,
        body: &serde_json::Value,
    ) -> Result<Answer, GithubError> {
        let request = request
            .bearer_auth(self.token())
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .header(header::USER_AGENT, USER_AGENT)
            .timeout(std::time::Duration::from_secs(
                comment_writes::WRITE_TIMEOUT_SECS,
            ))
            .json(body);
        let answer = send(request).await.map_err(|error| match error {
            GithubError::Network(text) => comment_writes::unanswered(false, text),
            other => other,
        })?;
        self.observe(&answer);
        Ok(answer)
    }
}

pub(crate) fn create_repository_body(name: &str) -> serde_json::Value {
    serde_json::json!({
        "name": name,
        "description": "Your pard projects. pard keeps them here, in a private repository.",
        "private": true,
        "auto_init": true,
    })
}

pub(crate) fn file_write_body(write: &FileWrite) -> serde_json::Value {
    let mut body = serde_json::json!({
        "message": write.message,
        "content": STANDARD.encode(write.text.as_bytes()),
    });
    if let (Some(sha), Some(object)) = (&write.sha, body.as_object_mut()) {
        object.insert("sha".into(), serde_json::Value::String(sha.clone()));
    }
    body
}

#[derive(Deserialize)]
struct RestRepository {
    full_name: String,
    private: bool,
    #[serde(default)]
    permissions: RestPermissions,
}

#[derive(Deserialize, Default)]
struct RestPermissions {
    #[serde(default)]
    push: bool,
    #[serde(default)]
    admin: bool,
}

fn repo_of(full_name: &str) -> Result<RepoRef, GithubError> {
    full_name
        .split_once('/')
        .map(|(owner, name)| RepoRef::new(owner, name))
        .ok_or_else(|| GithubError::Unexpected(format!("a repository named {full_name:?}")))
}

pub(crate) fn parse_repository_access(
    answer: &Answer,
    asked: &RepoRef,
) -> Result<Metered<RepoAccess>, GithubError> {
    if !answer.status.is_success() {
        return Err(error_for(
            answer.status,
            &answer.headers,
            &asked.full_name(),
        ));
    }
    let raw: RestRepository = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("invalid repository JSON: {e}")))?;
    Ok(Metered {
        value: RepoAccess {
            repo: repo_of(&raw.full_name)?,
            private: raw.private,
            can_write: raw.permissions.push || raw.permissions.admin,
        },
        usage: Usage::rest(1),
    })
}

pub(crate) fn parse_created_repository(
    answer: &Answer,
    name: &str,
) -> Result<Metered<RepoRef>, GithubError> {
    if answer.status != StatusCode::CREATED {
        return Err(unwritten(answer, name));
    }
    let raw: RestRepository = serde_json::from_str(&answer.body)
        .map_err(|e| GithubError::Unexpected(format!("invalid repository JSON: {e}")))?;
    Ok(Metered {
        value: repo_of(&raw.full_name)?,
        usage: Usage::rest(1),
    })
}

#[derive(Deserialize)]
struct RestFile {
    sha: String,
    content: String,
    encoding: String,
}

pub(crate) fn parse_file_read(
    answer: &Answer,
    path: &str,
) -> Result<Metered<FileRead>, GithubError> {
    match answer.status {
        StatusCode::NOT_MODIFIED => Ok(Metered {
            value: FileRead::NotModified,
            usage: Usage::NONE,
        }),
        StatusCode::NOT_FOUND => Ok(Metered {
            value: FileRead::Missing,
            usage: Usage::rest(1),
        }),
        status if status.is_success() => {
            let raw: RestFile = serde_json::from_str(&answer.body).map_err(|e| {
                GithubError::Unexpected(format!("{path} is not a file GitHub can show: {e}"))
            })?;
            if raw.encoding != "base64" {
                return Err(GithubError::Unexpected(format!(
                    "{path} came with the encoding {:?}",
                    raw.encoding
                )));
            }
            // GitHub breaks the base64 text into lines.
            let packed: String = raw.content.split_whitespace().collect();
            let bytes = STANDARD
                .decode(packed)
                .map_err(|e| GithubError::Unexpected(format!("{path} is not base64: {e}")))?;
            let text = String::from_utf8(bytes)
                .map_err(|_| GithubError::Unexpected(format!("{path} is not UTF-8 text")))?;
            Ok(Metered {
                value: FileRead::Found {
                    text,
                    sha: raw.sha,
                    etag: etag_of(&answer.headers),
                },
                usage: Usage::rest(1),
            })
        }
        _ => Err(error_for(answer.status, &answer.headers, path)),
    }
}

#[derive(Deserialize)]
struct RestFileWritten {
    content: RestWrittenContent,
}

#[derive(Deserialize)]
struct RestWrittenContent {
    sha: String,
}

pub(crate) fn parse_file_write(
    answer: &Answer,
    path: &str,
) -> Result<Metered<FileWritten>, GithubError> {
    match answer.status {
        StatusCode::OK | StatusCode::CREATED => {
            let raw: RestFileWritten = serde_json::from_str(&answer.body)
                .map_err(|e| GithubError::Unexpected(format!("invalid commit JSON: {e}")))?;
            Ok(Metered {
                value: FileWritten::Saved {
                    sha: raw.content.sha,
                },
                usage: Usage::rest(1),
            })
        }
        // api-proof.md › Projects sync file: an old `sha` answers 409, and a create of a file
        // that exists answers 422.
        // The same codes come when a rule of the repository refuses the commit, so GitHub's
        // message is kept.
        StatusCode::CONFLICT | StatusCode::UNPROCESSABLE_ENTITY => Ok(Metered {
            value: FileWritten::Stale {
                reason: refusal_reason(answer),
            },
            usage: Usage::rest(1),
        }),
        _ => Err(unwritten(answer, path)),
    }
}

/// What GitHub said about a refused write: its `message`, or the status when it said none.
fn refusal_reason(answer: &Answer) -> String {
    #[derive(Deserialize)]
    struct Message {
        message: String,
    }
    serde_json::from_str::<Message>(&answer.body)
        .map(|m| m.message.trim().to_string())
        .ok()
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| format!("HTTP {}", answer.status.as_u16()))
}

/// A write that failed: GitHub's own `502` and `504` say only that it gave up waiting, not
/// whether the write was carried out.
fn unwritten(answer: &Answer, what: &str) -> GithubError {
    if matches!(
        answer.status,
        StatusCode::BAD_GATEWAY | StatusCode::GATEWAY_TIMEOUT
    ) {
        return GithubError::NoAnswer(format!("HTTP {} writing {what}", answer.status.as_u16()));
    }
    error_for(answer.status, &answer.headers, what)
}

fn etag_of(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    fn answer(status: StatusCode, body: &str) -> Answer {
        Answer {
            status,
            headers: HeaderMap::new(),
            body: body.to_string(),
        }
    }

    #[test]
    fn a_refusal_by_a_rule_keeps_githubs_message() {
        let body = r#"{"message":"Repository rule violations found\n\nChanges must be made through a pull request.\n","documentation_url":"https://docs.github.com/rest/repos/contents"}"#;
        let refused =
            parse_file_write(&answer(StatusCode::CONFLICT, body), "projects.json").unwrap();
        assert_eq!(
            refused.value,
            FileWritten::Stale {
                reason: "Repository rule violations found\n\nChanges must be made through a pull request."
                    .into()
            }
        );
        let blank = parse_file_write(
            &answer(StatusCode::UNPROCESSABLE_ENTITY, r#"{"message":"  "}"#),
            "projects.json",
        )
        .unwrap();
        assert_eq!(
            blank.value,
            FileWritten::Stale {
                reason: "HTTP 422".into()
            }
        );
    }

    #[test]
    fn a_created_repository_whose_answer_is_not_json_is_an_unexpected_answer() {
        let error = parse_created_repository(&answer(StatusCode::CREATED, "<html>"), "pard-data")
            .unwrap_err();
        assert!(
            matches!(&error, GithubError::Unexpected(m) if m.contains("invalid repository JSON")),
            "{error:?}"
        );
    }

    fn repo() -> RepoRef {
        RepoRef::new("kuxyy", "pard-data")
    }

    #[test]
    fn a_private_repository_with_push_rights_can_be_written() {
        let body = r#"{"full_name":"Kuxyy/pard-data","private":true,
            "permissions":{"admin":false,"push":true,"pull":true}}"#;
        let parsed = parse_repository_access(&answer(StatusCode::OK, body), &repo()).unwrap();
        assert_eq!(parsed.usage, Usage::rest(1));
        assert_eq!(
            parsed.value,
            RepoAccess {
                repo: RepoRef::new("Kuxyy", "pard-data"),
                private: true,
                can_write: true,
            }
        );
    }

    #[test]
    fn a_repository_the_user_only_reads_is_not_writable() {
        let body = r#"{"full_name":"acme/data","private":true,"permissions":{"pull":true}}"#;
        let parsed = parse_repository_access(&answer(StatusCode::OK, body), &repo()).unwrap();
        assert!(!parsed.value.can_write);
        let admin = r#"{"full_name":"acme/data","private":false,"permissions":{"admin":true}}"#;
        let parsed = parse_repository_access(&answer(StatusCode::OK, admin), &repo()).unwrap();
        assert!(parsed.value.can_write && !parsed.value.private);
    }

    #[test]
    fn a_repository_that_does_not_exist_is_not_found() {
        let error =
            parse_repository_access(&answer(StatusCode::NOT_FOUND, "{}"), &repo()).unwrap_err();
        assert_eq!(error, GithubError::NotFound("kuxyy/pard-data".to_string()));
    }

    #[test]
    fn a_repository_answer_that_is_not_json_is_unexpected() {
        let error = parse_repository_access(&answer(StatusCode::OK, "nope"), &repo()).unwrap_err();
        assert!(matches!(error, GithubError::Unexpected(_)));
        let nameless = r#"{"full_name":"nameless","private":true}"#;
        let error =
            parse_repository_access(&answer(StatusCode::OK, nameless), &repo()).unwrap_err();
        assert!(matches!(error, GithubError::Unexpected(_)));
    }

    #[test]
    fn a_created_repository_is_the_one_github_names() {
        let body = r#"{"full_name":"kuxyy/pard-data","private":true}"#;
        let parsed =
            parse_created_repository(&answer(StatusCode::CREATED, body), "pard-data").unwrap();
        assert_eq!(parsed.value, repo());
        assert_eq!(parsed.usage, Usage::rest(1));
        let error =
            parse_created_repository(&answer(StatusCode::UNPROCESSABLE_ENTITY, "{}"), "pard-data")
                .unwrap_err();
        assert!(matches!(error, GithubError::Unexpected(_)));
        let lost = parse_created_repository(&answer(StatusCode::BAD_GATEWAY, ""), "pard-data")
            .unwrap_err();
        assert!(matches!(lost, GithubError::NoAnswer(_)));
    }

    #[test]
    fn the_new_repository_is_private_and_has_a_readme() {
        let body = create_repository_body("pard-data");
        assert_eq!(body["name"], "pard-data");
        assert_eq!(body["private"], true);
        assert_eq!(body["auto_init"], true);
    }

    #[test]
    fn a_file_comes_decoded_with_its_sha_and_etag() {
        let mut found = answer(
            StatusCode::OK,
            r#"{"sha":"abc123","encoding":"base64","content":"eyJ2ZXJz\naW9uIjox\nfQo="}"#,
        );
        found
            .headers
            .insert(header::ETAG, HeaderValue::from_static("W/\"e1\""));
        let parsed = parse_file_read(&found, "projects.json").unwrap();
        assert_eq!(parsed.usage, Usage::rest(1));
        assert_eq!(
            parsed.value,
            FileRead::Found {
                text: "{\"version\":1}\n".to_string(),
                sha: "abc123".to_string(),
                etag: Some("W/\"e1\"".to_string()),
            }
        );
    }

    #[test]
    fn an_unchanged_file_costs_nothing_and_a_missing_one_is_missing() {
        let same = parse_file_read(&answer(StatusCode::NOT_MODIFIED, ""), "projects.json").unwrap();
        assert_eq!(
            (same.value, same.usage),
            (FileRead::NotModified, Usage::NONE)
        );
        let gone = parse_file_read(&answer(StatusCode::NOT_FOUND, "{}"), "projects.json").unwrap();
        assert_eq!(
            (gone.value, gone.usage),
            (FileRead::Missing, Usage::rest(1))
        );
    }

    #[test]
    fn a_file_github_cannot_show_as_text_is_unexpected() {
        for body in [
            "[]",
            r#"{"sha":"a","encoding":"none","content":""}"#,
            r#"{"sha":"a","encoding":"base64","content":"!!!"}"#,
            r#"{"sha":"a","encoding":"base64","content":"/w=="}"#,
        ] {
            let error =
                parse_file_read(&answer(StatusCode::OK, body), "projects.json").unwrap_err();
            assert!(matches!(error, GithubError::Unexpected(_)), "{body}");
        }
        let limited = parse_file_read(&answer(StatusCode::UNAUTHORIZED, ""), "projects.json");
        assert_eq!(limited.unwrap_err(), GithubError::Unauthorized);
    }

    #[test]
    fn a_write_sends_the_text_and_the_sha_it_replaces() {
        let mut write = FileWrite {
            repo: repo(),
            path: "projects.json".to_string(),
            message: "Update pard projects".to_string(),
            text: "{}\n".to_string(),
            sha: None,
        };
        let created = file_write_body(&write);
        assert_eq!(created["message"], "Update pard projects");
        assert_eq!(created["content"], "e30K");
        assert!(created.get("sha").is_none());
        write.sha = Some("abc".to_string());
        assert_eq!(file_write_body(&write)["sha"], "abc");
    }

    #[test]
    fn a_write_answers_its_new_sha_or_that_the_file_moved() {
        let saved = parse_file_write(
            &answer(StatusCode::OK, r#"{"content":{"sha":"new"},"commit":{}}"#),
            "projects.json",
        )
        .unwrap();
        assert_eq!(saved.value, FileWritten::Saved { sha: "new".into() });
        assert_eq!(saved.usage, Usage::rest(1));
        let created = parse_file_write(
            &answer(StatusCode::CREATED, r#"{"content":{"sha":"first"}}"#),
            "projects.json",
        )
        .unwrap();
        assert_eq!(
            created.value,
            FileWritten::Saved {
                sha: "first".into()
            }
        );
        for status in [StatusCode::CONFLICT, StatusCode::UNPROCESSABLE_ENTITY] {
            let stale = parse_file_write(&answer(status, "{}"), "projects.json").unwrap();
            assert_eq!(
                stale.value,
                FileWritten::Stale {
                    reason: format!("HTTP {}", status.as_u16())
                },
                "no message: the status says it"
            );
            assert_eq!(stale.usage, Usage::rest(1));
        }
        let broken = parse_file_write(&answer(StatusCode::OK, "{}"), "projects.json");
        assert!(matches!(broken, Err(GithubError::Unexpected(_))));
        let lost = parse_file_write(&answer(StatusCode::GATEWAY_TIMEOUT, ""), "projects.json");
        assert!(matches!(lost, Err(GithubError::NoAnswer(_))));
        let refused = parse_file_write(&answer(StatusCode::NOT_FOUND, ""), "projects.json");
        assert!(matches!(refused, Err(GithubError::NotFound(_))));
    }
}
