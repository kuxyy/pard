//! Bounded job log tail reader (milestone 9, M6 API proof part 2).
//!
//! Sequence:
//! 1. Request `GET /repos/{o}/{r}/actions/jobs/{job_id}/logs` without following redirects.
//!    Keep GitHub credentials strictly on the GitHub origin and keep the signed URL transient.
//! 2. `HEAD` on the signed URL to read `Content-Length` (`L`).
//!    - Missing length → `Unavailable(MissingLength)`.
//!    - `L == 0` → `Empty`.
//! 3. `GET` on the signed URL with explicit `Range: bytes=max(0, L-N)-(L-1)`.
//!    - Require matching `206 Partial Content` and cap the read at `N` bytes.
//!    - Stop on ignored range (`200 OK`), expired URL (`403`/`410`), or mismatched `Content-Range`.
//! 4. Label text as `FailedStep` only when step boundaries are known in the tail; otherwise `JobTail`.

use super::model::{LogTailScope, LogTailState, LogTailUnavailableReason, WorkflowJob};
use crate::github::{Github, GithubError, SignedHeadResponse, SignedRangeResponse, Usage};
use crate::model::RepoRef;

/// Default bounded tail size (16 KiB) when the caller doesn't specify one.
pub const DEFAULT_LOG_TAIL_BYTES: u64 = 16 * 1024;

/// Computes the inclusive byte range `[start, end]` for a log of length `total_len` and positive
/// byte limit `byte_limit`. Returns `None` when `total_len == 0` or `byte_limit == 0`.
pub fn compute_tail_range(total_len: u64, byte_limit: u64) -> Option<(u64, u64)> {
    if total_len == 0 || byte_limit == 0 {
        return None;
    }
    let start = total_len.saturating_sub(byte_limit);
    let end = total_len - 1;
    Some((start, end))
}

/// Validates that a `Content-Range` header matches the requested `bytes {start}-{end}/{total}`.
pub fn matches_content_range(
    header: Option<&str>,
    expected_start: u64,
    expected_end: u64,
    expected_total: u64,
) -> bool {
    let Some(raw) = header else {
        return false;
    };
    let expected = format!("bytes {expected_start}-{expected_end}/{expected_total}");
    raw.trim() == expected
}

/// Fetches the bounded plain-text tail of a job's log without ever downloading the run archive.
pub(crate) async fn fetch_job_log_tail(
    github: &dyn Github,
    repo: RepoRef,
    job_id: u64,
    byte_limit: u64,
    job: Option<&WorkflowJob>,
) -> (LogTailState, Usage) {
    if byte_limit == 0 {
        return (
            LogTailState::Unavailable {
                reason: LogTailUnavailableReason::InvalidLimit,
                message: "Byte limit must be positive.".into(),
            },
            Usage::NONE,
        );
    }

    let redirect = match github.get_job_log_redirect(repo, job_id).await {
        Ok(metered) => metered,
        Err(GithubError::NotFound(msg)) => {
            return (
                LogTailState::Unavailable {
                    reason: LogTailUnavailableReason::NotFound,
                    message: msg,
                },
                Usage::rest(1),
            );
        }
        Err(err) => {
            return (
                LogTailState::Unavailable {
                    reason: LogTailUnavailableReason::Network,
                    message: err.to_string(),
                },
                Usage::NONE,
            );
        }
    };
    let usage = redirect.usage;
    // Keep the signed URL transient: never persisted to SQLite.
    let signed_url = redirect.value;

    let total_bytes = match github.head_signed_url(signed_url.clone()).await {
        Ok(SignedHeadResponse::Ok {
            content_length: Some(0),
        }) => return (LogTailState::Empty, usage),
        Ok(SignedHeadResponse::Ok {
            content_length: Some(len),
        }) => len,
        Ok(SignedHeadResponse::Ok {
            content_length: None,
        }) => {
            return (
                LogTailState::Unavailable {
                    reason: LogTailUnavailableReason::MissingLength,
                    message: "Log server did not provide Content-Length.".into(),
                },
                usage,
            );
        }
        Ok(SignedHeadResponse::Expired) => {
            return (
                LogTailState::Unavailable {
                    reason: LogTailUnavailableReason::ExpiredUrl,
                    message: "Signed log URL expired before reading length.".into(),
                },
                usage,
            );
        }
        Ok(SignedHeadResponse::NotFound) => {
            return (
                LogTailState::Unavailable {
                    reason: LogTailUnavailableReason::NotFound,
                    message: "Job log was not found on storage.".into(),
                },
                usage,
            );
        }
        Err(err) => {
            return (
                LogTailState::Unavailable {
                    reason: LogTailUnavailableReason::Network,
                    message: err.to_string(),
                },
                usage,
            );
        }
    };

    let Some((start, end)) = compute_tail_range(total_bytes, byte_limit) else {
        return (LogTailState::Empty, usage);
    };

    match github
        .get_signed_url_range(signed_url, start, end, byte_limit)
        .await
    {
        Ok(SignedRangeResponse::Partial {
            mut bytes,
            content_range,
        }) => {
            if !matches_content_range(content_range.as_deref(), start, end, total_bytes) {
                return (
                    LogTailState::Unavailable {
                        reason: LogTailUnavailableReason::IgnoredRange,
                        message: "Log server returned a mismatched Content-Range.".into(),
                    },
                    usage,
                );
            }
            let cap = usize::try_from(byte_limit).unwrap_or(usize::MAX);
            if bytes.len() > cap {
                bytes.truncate(cap);
            }
            let raw_text = String::from_utf8_lossy(&bytes).into_owned();
            let (text, scope) = extract_failed_step_or_job_tail(&raw_text, job);
            let actual_end =
                start.saturating_add(u64::try_from(bytes.len()).unwrap_or(0).saturating_sub(1));
            (
                LogTailState::Ready {
                    text,
                    scope,
                    byte_start: start,
                    byte_end: actual_end,
                    total_bytes,
                    truncated: start > 0,
                },
                usage,
            )
        }
        Ok(SignedRangeResponse::IgnoredRange) => (
            LogTailState::Unavailable {
                reason: LogTailUnavailableReason::IgnoredRange,
                message: "Log server ignored the byte Range request.".into(),
            },
            usage,
        ),
        Ok(SignedRangeResponse::Expired) => (
            LogTailState::Unavailable {
                reason: LogTailUnavailableReason::ExpiredUrl,
                message: "Signed log URL expired before fetching the tail.".into(),
            },
            usage,
        ),
        Ok(SignedRangeResponse::NotFound) => (
            LogTailState::Unavailable {
                reason: LogTailUnavailableReason::NotFound,
                message: "Job log was not found.".into(),
            },
            usage,
        ),
        Err(err) => (
            LogTailState::Unavailable {
                reason: LogTailUnavailableReason::Network,
                message: err.to_string(),
            },
            usage,
        ),
    }
}

/// Labels text as a failed step ONLY when step boundaries are known in the tail; otherwise
/// returns the text as a general `JobTail`.
///
/// GitHub Actions plain-text job logs emit `##[group]Run <step>` / `##[endgroup]` markers when
/// step boundaries are present. If a failed step's boundary marker is present in the tail, we
/// extract from that step's start marker up to the next step's start marker (or end of tail) and
/// label it `FailedStep`. Otherwise we return the raw tail labeled `JobTail`.
pub(crate) fn extract_failed_step_or_job_tail(
    raw_text: &str,
    job: Option<&WorkflowJob>,
) -> (String, LogTailScope) {
    let Some(job) = job else {
        return (raw_text.to_string(), LogTailScope::JobTail);
    };
    let failed_steps = job.failed_step_names();
    if failed_steps.len() != 1 {
        return (raw_text.to_string(), LogTailScope::JobTail);
    }
    let failed_name = &failed_steps[0];
    let marker = format!("##[group]{failed_name}");
    let run_marker = format!("##[group]Run {failed_name}");

    let start_pos = raw_text
        .find(&marker)
        .or_else(|| raw_text.find(&run_marker));
    let Some(start_idx) = start_pos else {
        return (raw_text.to_string(), LogTailScope::JobTail);
    };

    let after_start = &raw_text[start_idx..];
    // Find an explicit end boundary: either `##[endgroup]` or the next `##[group]` after line 1.
    let first_newline = after_start.find('\n').map_or(after_start.len(), |n| n + 1);
    let rest = &after_start[first_newline..];
    if let Some(end_rel) = rest.find("##[endgroup]") {
        let end_line_end = rest[end_rel..]
            .find('\n')
            .map_or(rest.len(), |n| end_rel + n + 1);
        let slice = &after_start[..first_newline + end_line_end];
        return (
            slice.to_string(),
            LogTailScope::FailedStep {
                step_name: failed_name.clone(),
            },
        );
    }

    (raw_text.to_string(), LogTailScope::JobTail)
}
