//! In-memory repositories with files, for [`super::FakeGithub`]: what the projects sync file
//! needs (ADR-0013), behaving as api-proof.md › Projects sync file measured it.
//!
//! - A file read has an `ETag` that follows the file's content; the same read with that `ETag`
//!   answers `304` and spends nothing, a `200` or a `404` spends one REST request.
//! - A write carries the `sha` of the version it replaces. A stale `sha`, or a create of a file
//!   that exists, is refused (`409` and `422` in the proof; both are `Stale` here). Writing the
//!   same content again is accepted, as one more commit.
//! - Two engines may share one `FakeGithub`: it is one GitHub.

use std::collections::BTreeMap;
use std::sync::Arc;

use tokio::sync::Notify;

use super::{
    BoxFuture, FakeGithub, FileQuery, FileRead, FileWrite, FileWritten, GithubError, Metered,
    RepoAccess, RepoRef, Usage,
};

/// One repository the fake holds files for.
#[derive(Debug, Clone)]
struct FileRepo {
    /// As GitHub spells it.
    repo: RepoRef,
    private: bool,
    writable: bool,
    files: BTreeMap<String, FileEntry>,
}

#[derive(Debug, Clone)]
struct FileEntry {
    text: String,
    sha: String,
    /// How many commits changed this file, including the one that made it.
    commits: usize,
}

/// What a test scripts and observes about the files.
#[derive(Default)]
pub(super) struct FakeFiles {
    /// Lowercase `owner/name` → the repository.
    repos: BTreeMap<String, FileRepo>,
    /// Counts the blobs, for their `sha`.
    blobs: u64,
    /// Every call of the next writes fails with this error until cleared.
    failing: Option<GithubError>,
    /// Repository access checks fail with this, whatever else works.
    failing_access: Option<GithubError>,
    /// The next this many creates are carried out, but their answer is lost.
    lost_creates: usize,
    /// Every repository create is refused with this error until cleared.
    refused_creates: Option<GithubError>,
    /// The next this many writes lose a race: another computer's commit lands just before.
    stale_writes: usize,
    /// A rule of the repository refuses every write with this message, until cleared.
    rule: Option<(usize, String)>,
    /// Where the next file call waits for [`FakeGithub::release_held_call`].
    armed: Option<HoldPoint>,
    gate: Arc<Notify>,
    held: bool,
}

/// Where a file call can be made to wait, so a test can do other things "at the same instant",
/// or drop the engine there as a crash would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldPoint {
    /// A question about a repository waits before GitHub answers it.
    BeforeAccess,
    /// A read waits before GitHub answers it.
    BeforeRead,
    /// A write waits before GitHub judges it: what happens meanwhile comes first.
    BeforeWrite,
    /// A write is carried out, and its answer waits.
    AfterWrite,
}

impl FakeFiles {
    fn key(repo: &RepoRef) -> String {
        repo.full_name().to_lowercase()
    }

    fn sha(&mut self) -> String {
        self.blobs += 1;
        format!("blob{:06}", self.blobs)
    }

    fn put(&mut self, repo: &RepoRef, path: &str, text: &str) -> String {
        let sha = self.sha();
        let entry = self
            .repos
            .get_mut(&Self::key(repo))
            .map(|r| r.files.entry(path.to_string()));
        if let Some(entry) = entry {
            let commits = entry.or_insert_with(|| FileEntry {
                text: String::new(),
                sha: String::new(),
                commits: 0,
            });
            commits.text = text.to_string();
            commits.sha.clone_from(&sha);
            commits.commits += 1;
        }
        sha
    }
}

/// The `ETag` GitHub gives a file: it follows the content.
fn etag_of(sha: &str) -> String {
    format!("W/\"{sha}\"")
}

impl FakeGithub {
    /// A repository of the user's, private or not, that the user may write to.
    pub fn put_file_repo(&self, repo: RepoRef, private: bool) {
        let mut s = self.lock();
        s.files.repos.insert(
            FakeFiles::key(&repo),
            FileRepo {
                repo,
                private,
                writable: true,
                files: BTreeMap::new(),
            },
        );
    }

    /// Makes a repository public or private again.
    pub fn set_file_repo_private(&self, repo: &RepoRef, private: bool) {
        if let Some(r) = self.lock().files.repos.get_mut(&FakeFiles::key(repo)) {
            r.private = private;
        }
    }

    /// Takes the user's right to write to a repository away, or gives it back.
    pub fn set_file_repo_writable(&self, repo: &RepoRef, writable: bool) {
        if let Some(r) = self.lock().files.repos.get_mut(&FakeFiles::key(repo)) {
            r.writable = writable;
        }
    }

    /// Deletes a repository, as its owner would on github.com.
    pub fn delete_file_repo(&self, repo: &RepoRef) {
        self.lock().files.repos.remove(&FakeFiles::key(repo));
    }

    /// Puts a file in a repository as someone else's commit would (a person editing it on
    /// github.com, or another computer).
    pub fn put_repo_file(&self, repo: &RepoRef, path: &str, text: &str) {
        self.lock().files.put(repo, path, text);
    }

    /// What a repository's file holds, or `None` when the repository or the file is not there.
    pub fn repo_file(&self, repo: &RepoRef, path: &str) -> Option<String> {
        self.lock()
            .files
            .repos
            .get(&FakeFiles::key(repo))?
            .files
            .get(path)
            .map(|f| f.text.clone())
    }

    /// How many commits changed a file, the one that made it included.
    pub fn file_commits(&self, repo: &RepoRef, path: &str) -> usize {
        self.lock()
            .files
            .repos
            .get(&FakeFiles::key(repo))
            .and_then(|r| r.files.get(path))
            .map_or(0, |f| f.commits)
    }

    /// Every file call fails with `error` (a lost connection, say), or works again with `None`.
    pub fn fail_file_calls(&self, error: Option<GithubError>) {
        self.lock().files.failing = error;
    }

    /// Every repository access check fails with `error`, while reads and writes of files work,
    /// or the checks work again with `None`.
    pub fn fail_access_checks(&self, error: Option<GithubError>) {
        self.lock().files.failing_access = error;
    }

    /// The next `count` repository creates are carried out, but their answer is lost.
    pub fn lose_next_repository_answers(&self, count: usize) {
        self.lock().files.lost_creates = count;
    }

    /// Every repository create is refused with `error` (a limit, a name taken), or works again
    /// with `None`. Nothing is made.
    pub fn refuse_repository_creates(&self, error: Option<GithubError>) {
        self.lock().files.refused_creates = error;
    }

    /// A rule of the repository (a ruleset, branch protection) refuses every write with
    /// `message`, the file untouched, until cleared with `None`. GitHub answers it as it answers
    /// a stale `sha`.
    pub fn refuse_file_writes_by_rule(&self, message: Option<&str>) {
        self.lock().files.rule = message.map(|m| (usize::MAX, m.to_string()));
    }

    /// As [`FakeGithub::refuse_file_writes_by_rule`], for the next `count` writes only.
    pub fn refuse_next_file_writes_by_rule(&self, count: usize, message: &str) {
        self.lock().files.rule = Some((count, message.to_string()));
    }

    /// The next `count` file writes lose a race: another computer's commit lands just before
    /// each, so the file moves (new `sha`, same content, or an empty file when it was missing).
    pub fn refuse_next_file_writes_as_stale(&self, count: usize) {
        self.lock().files.stale_writes = count;
    }

    /// The next file call at `point` waits until [`Self::release_held_call`].
    pub fn hold_next_file_call(&self, point: HoldPoint) {
        self.lock().files.armed = Some(point);
    }

    /// Whether a file call is waiting for [`Self::release_held_call`].
    pub fn file_call_is_held(&self) -> bool {
        self.lock().files.held
    }

    /// Lets the held call go on.
    pub fn release_held_call(&self) {
        self.lock().files.gate.notify_one();
    }

    async fn hold_at(&self, point: HoldPoint) {
        let gate = {
            let mut s = self.lock();
            if s.files.armed != Some(point) {
                return;
            }
            s.files.armed = None;
            s.files.held = true;
            s.files.gate.clone()
        };
        gate.notified().await;
        self.lock().files.held = false;
    }

    /// What a failing call answers, charged as a free call named `name`.
    fn files_failure(&self, name: &'static str) -> Result<(), GithubError> {
        let mut s = self.lock();
        match s.files.failing.clone() {
            Some(error) => {
                s.calls.push((name, Usage::NONE));
                Err(error)
            }
            None => Ok(()),
        }
    }
}

impl FakeGithub {
    pub(super) fn repository_access_impl(
        &self,
        repo: RepoRef,
    ) -> BoxFuture<'_, Result<Metered<RepoAccess>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            self.files_failure("repository_access")?;
            self.hold_at(HoldPoint::BeforeAccess).await;
            let mut s = self.lock();
            if let Some(error) = s.files.failing_access.clone() {
                s.calls.push(("repository_access", Usage::NONE));
                return Err(error);
            }
            // GitHub counts a `404` too.
            s.calls.push(("repository_access", Usage::rest(1)));
            let found = s.files.repos.get(&FakeFiles::key(&repo)).cloned();
            found
                .map(|r| Metered {
                    value: RepoAccess {
                        repo: r.repo,
                        private: r.private,
                        can_write: r.writable,
                    },
                    usage: Usage::rest(1),
                })
                .ok_or_else(|| GithubError::NotFound(repo.full_name()))
        })
    }

    pub(super) fn create_private_repository_impl(
        &self,
        name: String,
    ) -> BoxFuture<'_, Result<Metered<RepoRef>, GithubError>> {
        Box::pin(async move {
            let viewer = self.require_signed_in()?;
            self.files_failure("create_private_repository")?;
            let mut s = self.lock();
            s.calls.push(("create_private_repository", Usage::rest(1)));
            if let Some(error) = s.files.refused_creates.clone() {
                return Err(error);
            }
            let repo = RepoRef::new(&viewer.login, &name);
            if s.files.repos.contains_key(&FakeFiles::key(&repo)) {
                return Err(GithubError::Unexpected(format!(
                    "{} already exists",
                    repo.full_name()
                )));
            }
            s.files.repos.insert(
                FakeFiles::key(&repo),
                FileRepo {
                    repo: repo.clone(),
                    private: true,
                    writable: true,
                    files: BTreeMap::new(),
                },
            );
            s.files.put(&repo, "README.md", "# pard-data\n");
            if s.files.lost_creates > 0 {
                s.files.lost_creates -= 1;
                return Err(GithubError::NoAnswer("timed out waiting for GitHub".into()));
            }
            Ok(Metered {
                value: repo,
                usage: Usage::rest(1),
            })
        })
    }

    pub(super) fn read_file_impl(
        &self,
        query: FileQuery,
    ) -> BoxFuture<'_, Result<Metered<FileRead>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            self.files_failure("read_file")?;
            self.hold_at(HoldPoint::BeforeRead).await;
            let mut s = self.lock();
            let file = s
                .files
                .repos
                .get(&FakeFiles::key(&query.repo))
                .and_then(|r| r.files.get(&query.path))
                .cloned();
            let (value, usage) = match file {
                Some(f) if query.etag.as_deref() == Some(etag_of(&f.sha).as_str()) => {
                    (FileRead::NotModified, Usage::NONE)
                }
                Some(f) => (
                    FileRead::Found {
                        etag: Some(etag_of(&f.sha)),
                        text: f.text,
                        sha: f.sha,
                    },
                    Usage::rest(1),
                ),
                None => (FileRead::Missing, Usage::rest(1)),
            };
            s.calls.push(("read_file", usage));
            Ok(Metered { value, usage })
        })
    }

    pub(super) fn write_file_impl(
        &self,
        write: FileWrite,
    ) -> BoxFuture<'_, Result<Metered<FileWritten>, GithubError>> {
        Box::pin(async move {
            self.require_signed_in()?;
            self.files_failure("write_file")?;
            self.hold_at(HoldPoint::BeforeWrite).await;
            let judged = self.judge_write(&write);
            if matches!(
                judged,
                Ok(Metered {
                    value: FileWritten::Saved { .. },
                    ..
                })
            ) {
                self.hold_at(HoldPoint::AfterWrite).await;
            }
            judged
        })
    }

    /// What GitHub answers a write, carrying it out when it goes in.
    fn judge_write(&self, write: &FileWrite) -> Result<Metered<FileWritten>, GithubError> {
        let mut s = self.lock();
        s.calls.push(("write_file", Usage::rest(1)));
        s.write_rev += 1;
        let usage = Usage::rest(1);
        let key = FakeFiles::key(&write.repo);
        let writable = s.files.repos.get(&key).map(|r| r.writable);
        if writable != Some(true) {
            return Err(GithubError::NotFound(write.repo.full_name()));
        }
        let current = s
            .files
            .repos
            .get(&key)
            .and_then(|r| r.files.get(&write.path))
            .map(|f| f.sha.clone());
        if let Some((left, message)) = s.files.rule.clone() {
            s.files.rule = (left > 1).then(|| (left.saturating_sub(1), message.clone()));
            return Ok(Metered {
                value: FileWritten::Stale { reason: message },
                usage,
            });
        }
        let raced = s.files.stale_writes > 0;
        s.files.stale_writes = s.files.stale_writes.saturating_sub(1);
        if raced {
            let text = s
                .files
                .repos
                .get(&key)
                .and_then(|r| r.files.get(&write.path))
                .map_or_else(
                    || {
                        r#"{"version":1,"order":{"updated_at":0,"ids":[]},"projects":[]}"#
                            .to_string()
                    },
                    |f| f.text.clone(),
                );
            s.files.put(&write.repo, &write.path, &text);
        }
        if raced || current != write.sha {
            return Ok(Metered {
                value: FileWritten::Stale {
                    reason: "the file is not at the sha the commit named".to_string(),
                },
                usage,
            });
        }
        let sha = s.files.put(&write.repo, &write.path, &write.text);
        Ok(Metered {
            value: FileWritten::Saved { sha },
            usage,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::Github;

    fn data() -> RepoRef {
        RepoRef::new("octo", "pard-data")
    }

    fn read(fake: &FakeGithub, etag: Option<String>) -> Metered<FileRead> {
        let query = FileQuery {
            repo: data(),
            path: "projects.json".into(),
            etag,
        };
        futures_lite_block(fake.read_file(query)).unwrap()
    }

    fn write(fake: &FakeGithub, text: &str, sha: Option<String>) -> Metered<FileWritten> {
        let write = FileWrite {
            repo: data(),
            path: "projects.json".into(),
            message: "Update pard projects".into(),
            text: text.into(),
            sha,
        };
        futures_lite_block(fake.write_file(write)).unwrap()
    }

    /// Fake calls never wait, so one poll answers them.
    fn futures_lite_block<T>(future: BoxFuture<'_, T>) -> T {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(future)
    }

    fn signed_in() -> FakeGithub {
        let fake = FakeGithub::signed_in("octo");
        fake.put_file_repo(data(), true);
        fake
    }

    #[test]
    fn an_unchanged_file_answers_not_modified_for_free() {
        let fake = signed_in();
        fake.put_repo_file(&data(), "projects.json", "one");
        let first = read(&fake, None);
        let FileRead::Found { etag, text, .. } = first.value else {
            panic!("the file is there");
        };
        assert_eq!((text.as_str(), first.usage), ("one", Usage::rest(1)));
        let again = read(&fake, etag.clone());
        assert_eq!(
            (again.value, again.usage),
            (FileRead::NotModified, Usage::NONE)
        );
        fake.put_repo_file(&data(), "projects.json", "two");
        assert!(matches!(read(&fake, etag).value, FileRead::Found { .. }));
    }

    #[test]
    fn a_missing_file_is_missing_and_counts() {
        let fake = signed_in();
        let missing = read(&fake, None);
        assert_eq!(
            (missing.value, missing.usage),
            (FileRead::Missing, Usage::rest(1))
        );
    }

    #[test]
    fn a_write_needs_the_sha_it_replaces() {
        let fake = signed_in();
        let created = write(&fake, "one", None);
        let FileWritten::Saved { sha } = created.value else {
            panic!("a create goes in");
        };
        assert!(matches!(
            write(&fake, "again", None).value,
            FileWritten::Stale { .. }
        ));
        assert!(matches!(
            write(&fake, "stale", Some("old".into())).value,
            FileWritten::Stale { .. }
        ));
        assert!(matches!(
            write(&fake, "two", Some(sha)).value,
            FileWritten::Saved { .. }
        ));
        assert_eq!(
            fake.repo_file(&data(), "projects.json").as_deref(),
            Some("two")
        );
        assert_eq!(fake.file_commits(&data(), "projects.json"), 2);
    }

    #[test]
    fn the_same_content_is_accepted_as_one_more_commit() {
        let fake = signed_in();
        let FileWritten::Saved { sha } = write(&fake, "one", None).value else {
            panic!("a create goes in");
        };
        assert!(matches!(
            write(&fake, "one", Some(sha)).value,
            FileWritten::Saved { .. }
        ));
        assert_eq!(fake.file_commits(&data(), "projects.json"), 2);
    }

    #[test]
    fn repository_access_tells_private_writable_and_missing() {
        let fake = signed_in();
        let access = futures_lite_block(fake.repository_access(data())).unwrap();
        assert_eq!(
            (access.value.private, access.value.can_write, access.usage),
            (true, true, Usage::rest(1))
        );
        fake.set_file_repo_private(&data(), false);
        fake.set_file_repo_writable(&data(), false);
        let access = futures_lite_block(fake.repository_access(data())).unwrap();
        assert_eq!(
            (access.value.private, access.value.can_write),
            (false, false)
        );
        fake.delete_file_repo(&data());
        let missing = futures_lite_block(fake.repository_access(data()));
        assert_eq!(
            missing.unwrap_err(),
            GithubError::NotFound("octo/pard-data".into())
        );
    }

    #[test]
    fn a_created_repository_is_private_and_has_a_readme() {
        let fake = FakeGithub::signed_in("octo");
        let created = futures_lite_block(fake.create_private_repository("pard-data".into()));
        assert_eq!(created.unwrap().value, data());
        assert_eq!(
            fake.repo_file(&data(), "README.md").as_deref(),
            Some("# pard-data\n")
        );
        let access = futures_lite_block(fake.repository_access(data())).unwrap();
        assert!(access.value.private);
        let twice = futures_lite_block(fake.create_private_repository("pard-data".into()));
        assert!(matches!(twice, Err(GithubError::Unexpected(_))));
    }

    #[test]
    fn a_lost_create_answer_still_made_the_repository() {
        let fake = FakeGithub::signed_in("octo");
        fake.lose_next_repository_answers(1);
        let created = futures_lite_block(fake.create_private_repository("pard-data".into()));
        assert!(matches!(created, Err(GithubError::NoAnswer(_))));
        assert!(futures_lite_block(fake.repository_access(data())).is_ok());
    }

    #[test]
    fn a_refused_create_makes_nothing() {
        let fake = FakeGithub::signed_in("octo");
        fake.refuse_repository_creates(Some(GithubError::Unexpected("limit".into())));
        let refused = futures_lite_block(fake.create_private_repository("pard-data".into()));
        assert_eq!(
            refused.unwrap_err(),
            GithubError::Unexpected("limit".into())
        );
        assert!(futures_lite_block(fake.repository_access(data())).is_err());
        fake.refuse_repository_creates(None);
        assert!(futures_lite_block(fake.create_private_repository("pard-data".into())).is_ok());
    }

    #[test]
    fn scripted_failures_and_stale_writes_come_first() {
        let fake = signed_in();
        fake.refuse_next_file_writes_by_rule(1, "No direct commits.");
        assert!(matches!(
            write(&fake, "one", None).value,
            FileWritten::Stale { .. }
        ));
        assert!(matches!(
            write(&fake, "one", None).value,
            FileWritten::Saved { .. }
        ));
        fake.fail_file_calls(Some(GithubError::Network("offline".into())));
        let query = FileQuery {
            repo: data(),
            path: "projects.json".into(),
            etag: None,
        };
        assert!(futures_lite_block(fake.read_file(query)).is_err());
        fake.fail_file_calls(None);
        assert!(matches!(read(&fake, None).value, FileRead::Found { .. }));
    }

    #[test]
    fn changing_a_repository_that_is_not_there_changes_nothing() {
        let fake = FakeGithub::signed_in("octo");
        fake.set_file_repo_private(&data(), false);
        fake.set_file_repo_writable(&data(), false);
        fake.delete_file_repo(&data());
        fake.put_repo_file(&data(), "projects.json", "{}");
        assert_eq!(fake.repo_file(&data(), "projects.json"), None);
        assert_eq!(fake.file_commits(&data(), "projects.json"), 0);
    }

    #[test]
    fn a_failing_access_check_fails_only_the_check() {
        let fake = FakeGithub::signed_in("octo");
        fake.put_file_repo(data(), true);
        fake.fail_access_checks(Some(GithubError::Network("down".into())));
        assert!(futures_lite_block(fake.repository_access(data())).is_err());
        let query = FileQuery {
            repo: data(),
            path: "projects.json".to_string(),
            etag: None,
        };
        assert!(futures_lite_block(fake.read_file(query)).is_ok());
        fake.fail_access_checks(None);
        assert!(futures_lite_block(fake.repository_access(data())).is_ok());
    }

    #[test]
    fn a_rule_refuses_every_write_and_leaves_the_file_alone() {
        let fake = signed_in();
        fake.refuse_file_writes_by_rule(Some("Changes must be made through a pull request."));
        for _ in 0..2 {
            assert_eq!(
                write(&fake, "one", None).value,
                FileWritten::Stale {
                    reason: "Changes must be made through a pull request.".into()
                }
            );
        }
        assert_eq!(fake.repo_file(&data(), "projects.json"), None);
        assert_eq!(fake.file_commits(&data(), "projects.json"), 0);
        fake.refuse_file_writes_by_rule(None);
        assert!(matches!(
            write(&fake, "one", None).value,
            FileWritten::Saved { .. }
        ));
    }

    #[test]
    fn a_lost_race_moves_the_file() {
        let fake = signed_in();
        fake.refuse_next_file_writes_as_stale(1);
        assert!(matches!(
            write(&fake, "mine", None).value,
            FileWritten::Stale { .. }
        ));
        assert_eq!(fake.file_commits(&data(), "projects.json"), 1);
        let theirs = fake.repo_file(&data(), "projects.json").unwrap();
        assert!(theirs.contains("\"version\":1"), "{theirs}");
    }

    #[test]
    fn a_write_to_a_read_only_or_deleted_repository_is_refused() {
        let fake = signed_in();
        fake.set_file_repo_writable(&data(), false);
        let write_attempt = FileWrite {
            repo: data(),
            path: "projects.json".into(),
            message: "m".into(),
            text: "t".into(),
            sha: None,
        };
        assert!(futures_lite_block(fake.write_file(write_attempt.clone())).is_err());
        fake.delete_file_repo(&data());
        assert!(futures_lite_block(fake.write_file(write_attempt)).is_err());
    }

    #[tokio::test]
    async fn a_held_write_waits_and_is_judged_after_the_others() {
        let fake = Arc::new(signed_in());
        let FileWritten::Saved { sha } = fake.write_file(attempt("one", None)).await.unwrap().value
        else {
            panic!("a create goes in");
        };
        fake.hold_next_file_call(HoldPoint::BeforeWrite);
        let held = {
            let fake = fake.clone();
            tokio::spawn(async move { fake.write_file(attempt("mine", Some(sha))).await })
        };
        while !fake.file_call_is_held() {
            tokio::task::yield_now().await;
        }
        fake.put_repo_file(&data(), "projects.json", "theirs");
        fake.release_held_call();
        let answer = held.await.unwrap().unwrap();
        assert!(matches!(answer.value, FileWritten::Stale { .. }));
        assert_eq!(
            fake.repo_file(&data(), "projects.json").as_deref(),
            Some("theirs")
        );
    }

    #[tokio::test]
    async fn a_write_held_after_it_went_in_is_in_the_repository_before_its_answer() {
        let fake = Arc::new(signed_in());
        fake.hold_next_file_call(HoldPoint::AfterWrite);
        let held = {
            let fake = fake.clone();
            tokio::spawn(async move { fake.write_file(attempt("mine", None)).await })
        };
        while !fake.file_call_is_held() {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            fake.repo_file(&data(), "projects.json").as_deref(),
            Some("mine")
        );
        held.abort();
        assert!(held.await.unwrap_err().is_cancelled());
    }

    #[tokio::test]
    async fn a_held_read_waits_before_it_answers() {
        let fake = Arc::new(signed_in());
        fake.put_repo_file(&data(), "projects.json", "one");
        fake.hold_next_file_call(HoldPoint::BeforeRead);
        let held = {
            let fake = fake.clone();
            let query = FileQuery {
                repo: data(),
                path: "projects.json".into(),
                etag: None,
            };
            tokio::spawn(async move { fake.read_file(query).await })
        };
        while !fake.file_call_is_held() {
            tokio::task::yield_now().await;
        }
        fake.release_held_call();
        assert!(matches!(
            held.await.unwrap().unwrap().value,
            FileRead::Found { .. }
        ));
    }

    fn attempt(text: &str, sha: Option<String>) -> FileWrite {
        FileWrite {
            repo: data(),
            path: "projects.json".into(),
            message: "m".into(),
            text: text.into(),
            sha,
        }
    }
}
