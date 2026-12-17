//! The step of project sync inside `advance` (see the module docs of `project_sync`).

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use super::file::{self, COMMIT_MESSAGE, FILE_PATH, Parsed};
use super::merge::{Doc, canonical, merge};
use super::store::{self, Config, Read};
use super::{PUBLIC_REFUSED, ProjectSync};
use crate::Attention;
use crate::clock::{Clock, Timestamp};
use crate::db::Storage;
use crate::github::{
    FileQuery, FileRead, FileWrite, FileWritten, Github, GithubError, RateResource, RepoAccess,
    Usage,
};
use crate::model::RepoRef;
use crate::replica::Changed;
use crate::sync::SyncError;
use crate::sync::budget::{Budget, MINUTE_MS};

/// How often the file is read while the window is focused, and in the background (ADR-0004
/// point 2: a free `304` probe when nothing changed).
pub(crate) const FOCUSED_MS: i64 = 60_000;
pub(crate) const BACKGROUND_MS: i64 = 10 * 60_000;

/// A local change is sent this long after the last one, so a burst of them makes one commit.
pub(crate) const SETTLE_MS: i64 = 2_000;

/// Reads, merges and writes tried in one step when the file keeps changing under the write.
pub(crate) const MAX_ATTEMPTS: u32 = 3;

/// Reads in a row that find the file where a refused write named it before the step calls it a
/// refusal by a rule of the repository, not a race.
pub(crate) const UNMOVED_PROOF: u32 = 2;

/// What the step remembers between calls, in memory only: everything that must survive a
/// restart is in `state.db`.
pub(crate) struct Runtime {
    /// When the user last changed a project here: the engine writes it, the step reads it.
    signal: Arc<AtomicI64>,
    /// When the file was last read or tried; `None` is due now. The interval is added when it is
    /// asked, so a window that loses focus waits the long interval from the last read.
    last_read: Option<Timestamp>,
    /// After a read or a write failed, or the file kept moving under the write: nothing is
    /// tried again before this, so a failure is not hammered (a refresh lifts it).
    retry_at: Option<Timestamp>,
    /// A rate limit GitHub named: nothing is tried before this, whatever a refresh says.
    paused_until: Option<Timestamp>,
    /// GitHub refused the commit for a rule of the repository, when the last local change was
    /// made at this time (`signal`). No write is tried until the user changes something else
    /// or asks to sync now; reading goes on, so what others write still arrives.
    refused_at: Option<i64>,
}

impl Runtime {
    pub(crate) fn new(signal: Arc<AtomicI64>) -> Runtime {
        Runtime {
            signal,
            last_read: None,
            retry_at: None,
            paused_until: None,
            refused_at: None,
        }
    }

    /// Makes the next read due at once. A rate limit still holds.
    pub(crate) fn refresh(&mut self) {
        self.last_read = None;
        self.retry_at = None;
        self.refused_at = None;
    }

    /// A refusal by a rule stands and nothing was changed since: writing again would only ask
    /// the same question.
    fn write_blocked(&self) -> bool {
        self.refused_at == Some(self.signal.load(Ordering::SeqCst))
    }

    /// Until when nothing is tried: a failure's wait, or a rate limit.
    fn held_until(&self, now: Timestamp) -> Option<Timestamp> {
        self.retry_at
            .max(self.paused_until)
            .filter(|until| *until > now)
    }

    /// When the last local change has settled, or `None` when there was none in this run.
    fn settles_at(&self) -> Option<Timestamp> {
        match self.signal.load(Ordering::SeqCst) {
            0 => None,
            at => Some(Timestamp(at + SETTLE_MS)),
        }
    }
}

/// What the step works with.
pub(crate) struct Ctx<'a> {
    pub(crate) github: &'a dyn Github,
    pub(crate) storage: &'a Storage,
    pub(crate) clock: &'a dyn Clock,
    pub(crate) budget: &'a mut Budget,
}

/// What one step did.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub(crate) spent: Usage,
    pub(crate) changed: Changed,
    /// When to come back, if the step has a reason to.
    pub(crate) wake: Option<Timestamp>,
    /// A read or a write that failed: it is tried again at its next interval.
    pub(crate) failure: Option<SyncError>,
}

/// The file as the step knows it.
struct Remote {
    /// Empty when the file is not there.
    text: String,
    sha: Option<String>,
}

pub(crate) async fn step(
    rt: &mut Runtime,
    mut ctx: Ctx<'_>,
    attention: Attention,
    stretch: i64,
) -> Outcome {
    let mut out = Outcome::default();
    let before = match store::load(&ctx.storage.state) {
        Ok(Some(config)) => config,
        Ok(None) => return out,
        Err(error) => {
            out.failure = Some(error.into());
            return out;
        }
    };
    let interval = match attention {
        Attention::Focused => FOCUSED_MS,
        Attention::Background => BACKGROUND_MS,
    } * stretch.max(1);
    let wrote = match run(rt, &mut ctx, &before, interval, &mut out).await {
        Ok(wrote) => wrote,
        Err(error) => {
            if let SyncError::Github(GithubError::RateLimited {
                retry_after_secs,
                reset_at,
            }) = &error
            {
                // GitHub: without `retry-after` or a reset to come, wait a minute.
                let now = ctx.clock.now();
                let until = retry_after_secs
                    .map(|secs| Timestamp(now.0 + secs.max(0) * 1000))
                    .or(reset_at.filter(|reset| *reset > now))
                    .unwrap_or(Timestamp(now.0 + MINUTE_MS));
                rt.paused_until = Some(until);
            }
            let now = ctx.clock.now();
            rt.retry_at = Some(Timestamp(now.0 + interval));
            out.failure = Some(error);
            out.wake = rt.held_until(now);
            false
        }
    };
    // What a person sees of the sync changed, or the file just changed.
    match store::load(&ctx.storage.state) {
        Ok(after) => {
            let (was, is) = (
                ProjectSync::of(Some(&before)),
                ProjectSync::of(after.as_ref()),
            );
            if wrote || !was.looks_like(&is) {
                out.changed.project_sync = vec![super::PROJECT_SYNC_ID.to_string()];
            }
        }
        Err(error) => out.failure = out.failure.take().or(Some(error.into())),
    }
    out
}

fn spend(ctx: &mut Ctx<'_>, out: &mut Outcome, now: Timestamp, usage: Usage) {
    ctx.budget.record(now, usage);
    out.spent = out.spent.plus(usage);
}

/// Whether the projects differ from the file as it was last read.
fn pending(ctx: &Ctx<'_>, config: &Config) -> Result<bool, SyncError> {
    let remote = remote_of(config);
    let Ok(parsed) = parse(&remote) else {
        // A file that cannot be used is left alone, whatever the projects hold.
        return Ok(false);
    };
    let local = store::local_doc(&ctx.storage.state, parsed.skipped_ids())?;
    Ok(canonical(&merge(&local, &parsed.doc)) != canonical(&parsed.doc))
}

fn remote_of(config: &Config) -> Remote {
    Remote {
        text: config.content.clone().unwrap_or_default(),
        sha: config.sha.clone(),
    }
}

fn parse(remote: &Remote) -> Result<Parsed, file::FileProblem> {
    if remote.text.is_empty() {
        return Ok(Parsed {
            doc: Doc::default(),
            skipped: Vec::new(),
        });
    }
    file::parse(&remote.text)
}

/// What is wrong with the repository, if anything. `None` access is a repository that is gone.
fn access_problem(repo: &RepoRef, access: Option<&RepoAccess>) -> Option<String> {
    let name = repo.full_name();
    match access {
        None => Some(format!(
            "{name} does not exist anymore, or your GitHub account cannot see it. pard stopped syncing and will not create it again."
        )),
        Some(access) if !access.private => Some(format!("{name} is public now. {PUBLIC_REFUSED}")),
        Some(access) if !access.can_write => Some(format!(
            "You can no longer write to {name}. pard stopped syncing."
        )),
        Some(_) => None,
    }
}

/// Asks GitHub about the repository. `Ok(Some(reason))` is a reason to stop; an error is a
/// failed call, to be tried again.
async fn check_access(
    ctx: &mut Ctx<'_>,
    out: &mut Outcome,
    repo: &RepoRef,
) -> Result<Option<String>, SyncError> {
    let now = ctx.clock.now();
    match ctx.github.repository_access(repo.clone()).await {
        Ok(access) => {
            spend(ctx, out, now, access.usage);
            Ok(access_problem(repo, Some(&access.value)))
        }
        Err(GithubError::NotFound(_)) => {
            spend(ctx, out, now, Usage::rest(1));
            Ok(access_problem(repo, None))
        }
        Err(error) => Err(error.into()),
    }
}

/// One step. `true` when it wrote the file.
async fn run(
    rt: &mut Runtime,
    ctx: &mut Ctx<'_>,
    config: &Config,
    interval: i64,
    out: &mut Outcome,
) -> Result<bool, SyncError> {
    let now = ctx.clock.now();
    if let Some(until) = rt.held_until(now) {
        out.wake = Some(until);
        return Ok(false);
    }
    // A change the user just made waits until they have stopped, so a burst is one commit.
    if let Some(at) = rt.settles_at().filter(|at| now < *at) {
        out.wake = Some(at);
        return Ok(false);
    }
    let next_read = rt.last_read.map(|at| Timestamp(at.0 + interval));
    let due = next_read.is_none_or(|at| now >= at);
    let read_now = due || config.content.is_none();
    if !read_now && (rt.write_blocked() || !pending(ctx, config)?) {
        out.wake = next_read;
        return Ok(false);
    }
    if let Some(until) = ctx.budget.held_until(RateResource::Rest, now) {
        out.wake = Some(until);
        return Ok(false);
    }
    let wrote = cycle(rt, ctx, interval, read_now, out).await?;
    let next_read = rt.last_read.map(|at| Timestamp(at.0 + interval));
    out.wake = [out.wake, next_read].into_iter().flatten().min();
    Ok(wrote)
}

/// Whether the sync is still on, with `repo`: the user may turn it off, or choose another
/// repository, while a call is out. What that call brings is then for nobody.
fn still_on(ctx: &Ctx<'_>, repo: &RepoRef) -> Result<bool, SyncError> {
    Ok(store::load(&ctx.storage.state)?.is_some_and(|now| now.repo == *repo))
}

/// Reads, merges and writes until the file and the projects hold the same, up to
/// [`MAX_ATTEMPTS`] times. `true` when it wrote the file.
async fn cycle(
    rt: &mut Runtime,
    ctx: &mut Ctx<'_>,
    interval: i64,
    mut read_now: bool,
    out: &mut Outcome,
) -> Result<bool, SyncError> {
    // The last write that came back `409` or `422`: the `sha` it named, and GitHub's message.
    let mut stale: Option<(Option<String>, String)> = None;
    // How many reads in a row found the file exactly where that write named it.
    let mut unmoved = 0u32;
    for _ in 0..MAX_ATTEMPTS {
        let now = ctx.clock.now();
        // The step reloads the row: an earlier attempt kept what it read.
        let Some(config) = store::load(&ctx.storage.state)? else {
            return Ok(false);
        };
        let repo = config.repo.clone();
        // A stop is lifted only when the repository is seen to be fine again.
        if config.problem.is_some()
            && let Some(problem) = check_access(ctx, out, &repo).await?
        {
            store::record_problem(&ctx.storage.state, problem)?;
            rt.last_read = Some(now);
            return Ok(false);
        }
        let mut fresh = None;
        if read_now {
            rt.last_read = Some(now);
            let query = FileQuery {
                repo: repo.clone(),
                path: FILE_PATH.to_string(),
                // The `ETag` goes with the text it names.
                etag: config.content.as_ref().and(config.etag.clone()),
            };
            let answer = ctx.github.read_file(query).await?;
            spend(ctx, out, now, answer.usage);
            fresh = match answer.value {
                FileRead::NotModified => None,
                FileRead::Missing => Some(Read {
                    sha: None,
                    etag: None,
                    text: String::new(),
                }),
                FileRead::Found { text, sha, etag } => Some(Read {
                    sha: Some(sha),
                    etag,
                    text,
                }),
            };
        }
        if !still_on(ctx, &repo)? {
            return Ok(false);
        }
        let remote = fresh.as_ref().map_or_else(
            || remote_of(&config),
            |read| Remote {
                text: read.text.clone(),
                sha: read.sha.clone(),
            },
        );
        let parsed = match parse(&remote) {
            Ok(parsed) => parsed,
            Err(problem) => {
                store::record_unusable(&ctx.storage.state, fresh, problem.reason())?;
                return Ok(false);
            }
        };
        let merged = store::merge_remote(&ctx.storage.state, parsed.clone(), fresh)?;
        out.changed.extend(merged.changed);
        if merged.doc == canonical(&parsed.doc) {
            store::record_matched(&ctx.storage.state, now)?;
            return Ok(false);
        }
        let refused = check_access(ctx, out, &repo).await?;
        if !still_on(ctx, &repo)? {
            return Ok(false);
        }
        if let Some(problem) = refused {
            store::record_problem(&ctx.storage.state, problem)?;
            return Ok(false);
        }
        if rt.write_blocked() {
            return Ok(false);
        }
        // A stale write is a lost race when the file moved, and a refusal when it did not.
        // One unmoved read is no proof (a read may answer from a cache just after another
        // computer wrote); two in a row are.
        if let Some((named, reason)) = &stale {
            if *named == remote.sha {
                unmoved += 1;
            } else {
                unmoved = 0;
            }
            if unmoved >= UNMOVED_PROOF {
                let problem = format!(
                    "GitHub refused to save your projects in {}: {}.",
                    repo.full_name(),
                    reason.trim_end_matches('.')
                );
                store::record_problem(&ctx.storage.state, problem)?;
                rt.refused_at = Some(rt.signal.load(Ordering::SeqCst));
                return Ok(false);
            }
        }
        if let Some(until) = ctx.budget.write_held_until(now) {
            out.wake = Some(until);
            return Ok(false);
        }
        let text = file::render(&merged.doc, &parsed.skipped);
        let written = ctx
            .github
            .write_file(FileWrite {
                repo,
                path: FILE_PATH.to_string(),
                message: COMMIT_MESSAGE.to_string(),
                text: text.clone(),
                sha: remote.sha.clone(),
            })
            .await?;
        ctx.budget.record_write(now);
        spend(ctx, out, now, written.usage);
        match written.value {
            FileWritten::Saved { sha } => {
                store::record_written(&ctx.storage.state, sha, text, now)?;
                rt.refused_at = None;
                return Ok(true);
            }
            FileWritten::Stale { reason } => {
                stale = Some((remote.sha, reason));
                read_now = true;
            }
        }
    }
    // Three times the file moved under the write: the next interval tries again.
    let now = ctx.clock.now();
    rt.last_read = Some(now);
    rt.retry_at = Some(Timestamp(now.0 + interval));
    Ok(false)
}
