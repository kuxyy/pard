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

use super::model::{
    LogTailScope, LogTailState, LogTailUnavailableReason, RunConclusion, RunStatus, WorkflowJob,
};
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
/// A GitHub Actions plain-text job log prefixes each line with an ISO-8601 time
/// (`2026-12-12T10:00:01.1234567Z ##[group]Run cargo test`). A step starts with its
/// `##[group]` header; the `##[endgroup]` after it closes only the runner's preamble (the
/// command and its environment), and the step's output and failure come after it, up to the
/// next step's header. So the failed step runs from the start of its header line up to:
///
/// - the header of a later step of the job that ran, or a cleanup header (`##[group]Post `,
///   `##[group]Complete job`, `Post job cleanup.`, `Cleaning up orphan processes`), or
/// - the end of the tail, when no later step of the job ran (the failed step was the last).
///
/// Without its header, or with later steps that ran but no boundary in the tail, the whole tail
/// is returned as a `JobTail`: the failure text is never cut off.
pub(crate) fn extract_failed_step_or_job_tail(
    raw_text: &str,
    job: Option<&WorkflowJob>,
) -> (String, LogTailScope) {
    let job_tail = || (raw_text.to_string(), LogTailScope::JobTail);
    let Some(job) = job else {
        return job_tail();
    };
    let failed: Vec<_> = job
        .steps
        .iter()
        .filter(|s| s.conclusion.is_some_and(RunConclusion::is_failure))
        .collect();
    let [failed] = failed.as_slice() else {
        return job_tail();
    };
    // Steps after the failed one that ran (a skipped or never started step writes nothing).
    let later: Vec<&str> = job
        .steps
        .iter()
        .filter(|s| s.number > failed.number)
        .filter(|s| s.conclusion != Some(RunConclusion::Skipped))
        .filter(|s| s.conclusion.is_some() || s.status != RunStatus::Queued)
        .map(|s| s.name.as_str())
        .collect();

    let mut offset = 0;
    let mut start = None;
    let mut end = None;
    for line in raw_text.split_inclusive('\n') {
        let body = log_line_body(line);
        match start {
            None if is_step_header(body, &failed.name) => start = Some(offset),
            Some(_)
                if is_cleanup_boundary(body)
                    || later.iter().any(|name| is_step_header(body, name)) =>
            {
                end = Some(offset);
                break;
            }
            _ => {}
        }
        offset += line.len();
    }
    let Some(start) = start else {
        return job_tail();
    };
    let end = match end {
        Some(end) => end,
        None if later.is_empty() => raw_text.len(),
        None => return job_tail(),
    };
    (
        raw_text[start..end].to_string(),
        LogTailScope::FailedStep {
            step_name: failed.name.clone(),
        },
    )
}

/// A log line without its line ending and its leading ISO-8601 time, if any.
fn log_line_body(line: &str) -> &str {
    let line = line.trim_end_matches(['\n', '\r']);
    match line.split_once(' ') {
        Some((first, rest)) if is_log_timestamp(first) => rest,
        _ => line,
    }
}

/// `2026-12-12T10:00:01.1234567Z`: a date, a `T` and a `Z`.
fn is_log_timestamp(token: &str) -> bool {
    let bytes = token.as_bytes();
    bytes.len() >= 20
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[10] == b'T'
        && token.ends_with('Z')
}

/// Whether a line body is the `##[group]` header of the step `name`: GitHub writes a step's
/// name, or `Run ` and the name for a step whose name is its command.
fn is_step_header(body: &str, name: &str) -> bool {
    body.strip_prefix("##[group]").is_some_and(|header| {
        let header = header.trim_end();
        header == name || header.strip_prefix("Run ") == Some(name)
    })
}

/// Whether a line body starts the job's cleanup, after its last step.
fn is_cleanup_boundary(body: &str) -> bool {
    body.starts_with("##[group]Post ")
        || body.trim_end() == "##[group]Complete job"
        || body.trim_end() == "Post job cleanup."
        || body.starts_with("Cleaning up orphan processes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::model::JobStep;
    use crate::model::RepoRef;

    fn step(number: u32, name: &str, conclusion: Option<RunConclusion>) -> JobStep {
        JobStep {
            number,
            name: name.into(),
            status: if conclusion.is_some() {
                RunStatus::Completed
            } else {
                RunStatus::Queued
            },
            conclusion,
            started_at: None,
            completed_at: None,
        }
    }

    fn job(steps: Vec<JobStep>) -> WorkflowJob {
        WorkflowJob {
            id: 1,
            run_id: 1,
            run_attempt: 1,
            repo: RepoRef::new("kuxyy", "pard"),
            name: "test".into(),
            status: RunStatus::Completed,
            conclusion: Some(RunConclusion::Failure),
            started_at: None,
            completed_at: None,
            html_url: String::new(),
            steps,
        }
    }

    const REAL_LOG: &str = "\
2026-12-12T10:00:00.1000000Z ##[group]Run actions/checkout@v4
2026-12-12T10:00:00.1100000Z with:
2026-12-12T10:00:00.1200000Z ##[endgroup]
2026-12-12T10:00:01.0000000Z Checked out.
2026-12-12T10:00:01.1234567Z ##[group]Run cargo test
2026-12-12T10:00:01.1300000Z cargo test --all
2026-12-12T10:00:01.1400000Z shell: /usr/bin/bash -e {0}
2026-12-12T10:00:01.1500000Z ##[endgroup]
2026-12-12T10:00:05.0000000Z running 3 tests
2026-12-12T10:00:06.0000000Z test parses ... FAILED
2026-12-12T10:00:06.1000000Z thread 'parses' panicked at src/lib.rs:10: assertion failed
2026-12-12T10:00:06.2000000Z ##[error]Process completed with exit code 101.
2026-12-12T10:00:07.0000000Z Post job cleanup.
2026-12-12T10:00:07.1000000Z [command]/usr/bin/git version
2026-12-12T10:00:07.2000000Z Cleaning up orphan processes
";

    #[test]
    fn a_failed_step_keeps_its_output_after_the_preamble_endgroup_and_stops_at_cleanup() {
        let job = job(vec![
            step(1, "Set up job", Some(RunConclusion::Success)),
            step(2, "Run actions/checkout@v4", Some(RunConclusion::Success)),
            step(3, "Run cargo test", Some(RunConclusion::Failure)),
            step(4, "Run cargo clippy", Some(RunConclusion::Skipped)),
            step(
                5,
                "Post Run actions/checkout@v4",
                Some(RunConclusion::Success),
            ),
            step(6, "Complete job", Some(RunConclusion::Success)),
        ]);
        let (text, scope) = extract_failed_step_or_job_tail(REAL_LOG, Some(&job));
        assert_eq!(
            scope,
            LogTailScope::FailedStep {
                step_name: "Run cargo test".into()
            }
        );
        assert!(
            text.starts_with("2026-12-12T10:00:01.1234567Z ##[group]Run cargo test\n"),
            "starts at the beginning of the header line: {text:?}"
        );
        assert!(
            text.contains("assertion failed"),
            "keeps the failure: {text:?}"
        );
        assert!(text.contains("exit code 101"));
        assert!(!text.contains("Post job cleanup."), "stops before cleanup");
        assert!(!text.contains("Checked out."), "starts at the failed step");
    }

    #[test]
    fn a_named_step_ends_at_the_next_step_that_ran() {
        let log = "\
2026-12-12T10:00:01.0000000Z ##[group]Run unit
2026-12-12T10:00:01.1000000Z ##[endgroup]
2026-12-12T10:00:02.0000000Z boom: unit failed
2026-12-12T10:00:03.0000000Z ##[group]Run upload
2026-12-12T10:00:03.1000000Z uploading
";
        let job = job(vec![
            step(1, "unit", Some(RunConclusion::Failure)),
            step(2, "upload", Some(RunConclusion::Success)),
        ]);
        let (text, scope) = extract_failed_step_or_job_tail(log, Some(&job));
        assert_eq!(
            scope,
            LogTailScope::FailedStep {
                step_name: "unit".into()
            }
        );
        assert!(text.contains("boom: unit failed"));
        assert!(!text.contains("uploading"));
    }

    #[test]
    fn without_a_boundary_while_later_steps_ran_the_whole_tail_is_shown() {
        // Steps after the failure ran but their headers are not in the tail (renamed in the
        // log): the end of the failed step is unknown.
        let log = "\
2026-12-12T10:00:01.0000000Z ##[group]Run unit
2026-12-12T10:00:01.1000000Z ##[endgroup]
2026-12-12T10:00:02.0000000Z boom: unit failed
2026-12-12T10:00:03.0000000Z something else
";
        let job = job(vec![
            step(1, "unit", Some(RunConclusion::Failure)),
            step(2, "Upload report", Some(RunConclusion::Success)),
        ]);
        let (text, scope) = extract_failed_step_or_job_tail(log, Some(&job));
        assert_eq!(scope, LogTailScope::JobTail);
        assert_eq!(text, log);
    }

    #[test]
    fn without_the_failed_step_header_the_whole_tail_is_shown() {
        let log = "2026-12-12T10:00:06.0000000Z error: assertion failed\n";
        let job = job(vec![step(
            1,
            "Run cargo test",
            Some(RunConclusion::Failure),
        )]);
        let (text, scope) = extract_failed_step_or_job_tail(log, Some(&job));
        assert_eq!(scope, LogTailScope::JobTail);
        assert_eq!(text, log);
    }
}
