//! Project sync through the facade: two engines, two folders, two clocks and one `FakeGithub`
//! (ADR-0013). Nothing waits on a real clock: each computer's time moves only when a test says.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::file::FILE_PATH;
use super::{ProjectSync, ProjectSyncError, ProjectSyncStatus, SyncTarget, store};
use crate::clock::{FakeClock, Timestamp};
use crate::github::{FakeGithub, FileQuery, FileRead, Github, GithubError, HoldPoint, Usage};
use crate::icon_name::IconName;
use crate::ids::IdGenerator;
use crate::model::RepoRef;
use crate::pard_projects::{PardProject, PardProjectDraft, ProjectSource};
use crate::{Advanced, Attention, Config, Deps, Engine, Entity, Sources};

const START: Timestamp = Timestamp(1_796_774_400_000);
const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Ids that never repeat across computers, as real ones do not.
struct Ids {
    prefix: &'static str,
    next: AtomicU64,
}

impl IdGenerator for Ids {
    fn next(&self) -> String {
        format!(
            "{}{}",
            self.prefix,
            self.next.fetch_add(1, Ordering::SeqCst) + 1
        )
    }
}

fn data() -> RepoRef {
    RepoRef::new("octo", "pard-data")
}

fn repo(full: &str) -> RepoRef {
    let (owner, name) = full.split_once('/').unwrap();
    RepoRef::new(owner, name)
}

fn open(
    dir: &Path,
    github: &Arc<FakeGithub>,
    clock: &Arc<FakeClock>,
    prefix: &'static str,
) -> Arc<Engine> {
    let engine = Engine::open(
        Config {
            data_dir: dir.to_path_buf(),
        },
        Deps {
            github: github.clone(),
            clock: clock.clone(),
        },
    )
    .unwrap()
    .with_ids(Arc::new(Ids {
        prefix,
        next: AtomicU64::new(0),
    }));
    Arc::new(engine)
}

/// One computer: its own folder, its own clock and its own engine.
struct Computer {
    dir: tempfile::TempDir,
    clock: Arc<FakeClock>,
    github: Arc<FakeGithub>,
    prefix: &'static str,
    engine: Arc<Engine>,
}

impl Computer {
    async fn new(github: &Arc<FakeGithub>, prefix: &'static str) -> Computer {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(FakeClock::at(START));
        let engine = open(dir.path(), github, &clock, prefix);
        engine
            .set_sources(Sources {
                repos: vec![repo("acme/api"), repo("acme/web"), repo("acme/docs")],
            })
            .await
            .unwrap();
        Computer {
            dir,
            clock,
            github: github.clone(),
            prefix,
            engine,
        }
    }

    /// The app is closed and opened again over the same folder.
    fn restart(&mut self) {
        let old = std::mem::replace(
            &mut self.engine,
            open(self.dir.path(), &self.github, &self.clock, self.prefix),
        );
        drop(old);
    }

    fn now(&self) -> i64 {
        use crate::clock::Clock;
        self.clock.now().0
    }

    async fn advance(&self) -> Advanced {
        self.engine.advance(Attention::Focused).await
    }

    /// A minute and a second later: every read is due, and a change has settled.
    async fn minute(&self) -> Advanced {
        self.clock.advance(MINUTE + SECOND);
        self.advance().await
    }

    fn make(&self, name: &str) -> String {
        self.engine.save_pard_project(draft(None, name)).unwrap().id
    }

    fn rename(&self, id: &str, name: &str) {
        self.engine
            .save_pard_project(draft(Some(id), name))
            .unwrap();
    }

    fn projects(&self) -> Vec<PardProject> {
        self.engine.snapshot().unwrap().pard_projects
    }

    fn names(&self) -> Vec<String> {
        self.projects().into_iter().map(|p| p.name).collect()
    }

    fn ids(&self) -> Vec<String> {
        self.projects().into_iter().map(|p| p.id).collect()
    }

    fn sync(&self) -> ProjectSync {
        self.engine.snapshot().unwrap().project_sync
    }

    fn stored(&self) -> store::Config {
        store::load(&self.engine.storage.state).unwrap().unwrap()
    }

    async fn enable(&self) {
        self.engine
            .enable_project_sync(SyncTarget::Create)
            .await
            .unwrap();
    }

    async fn enable_existing(&self) {
        self.engine
            .enable_project_sync(SyncTarget::Existing(data()))
            .await
            .unwrap();
    }

    /// The reason the sync stopped, if it did.
    fn reason(&self) -> Option<String> {
        match self.sync().status {
            ProjectSyncStatus::Failed { reason } => Some(reason),
            _ => None,
        }
    }
}

fn draft(id: Option<&str>, name: &str) -> PardProjectDraft {
    PardProjectDraft {
        id: id.map(str::to_string),
        name: name.to_string(),
        icon: IconName::project("box"),
        color: None,
        sources: vec![ProjectSource {
            repo: repo("acme/api"),
            label: None,
        }],
    }
}

/// Everyone reads and sends until nothing is left to say.
async fn converge(computers: &[&Computer]) {
    for _ in 0..3 {
        for computer in computers {
            computer.minute().await;
        }
    }
}

/// `a` made `octo/pard-data`; `b` is another computer of the same user, joined to it.
async fn pair() -> (Arc<FakeGithub>, Computer, Computer) {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let a = Computer::new(&github, "a").await;
    let b = Computer::new(&github, "b").await;
    a.enable().await;
    b.enable_existing().await;
    (github, a, b)
}

fn file(github: &FakeGithub) -> String {
    github.repo_file(&data(), FILE_PATH).unwrap_or_default()
}

fn commits(github: &FakeGithub) -> usize {
    github.file_commits(&data(), FILE_PATH)
}

const FILE_CALLS: [&str; 4] = [
    "repository_access",
    "create_private_repository",
    "read_file",
    "write_file",
];

fn file_calls_since(github: &FakeGithub, since: usize) -> usize {
    github.count_calls_since(since, |name| FILE_CALLS.contains(&name))
}

fn spent_on_files_since(github: &FakeGithub, since: usize) -> Usage {
    github.spent_since(since, |name| FILE_CALLS.contains(&name))
}

/// The blob `sha` GitHub holds for the file.
async fn github_sha(github: &FakeGithub) -> Option<String> {
    let query = FileQuery {
        repo: data(),
        path: FILE_PATH.to_string(),
        etag: None,
    };
    match github.read_file(query).await.unwrap().value {
        FileRead::Found { sha, .. } => Some(sha),
        _ => None,
    }
}

/// What failed in `advanced` about the projects file (the other readers have their own).
fn sync_failures(advanced: &Advanced) -> usize {
    advanced
        .failed
        .iter()
        .filter(|f| f.what == "projects kept in your private repository")
        .count()
}

/// A file as another computer, a person on github.com or a newer pard could leave it.
fn put_file(github: &FakeGithub, text: &str) {
    github.put_repo_file(&data(), FILE_PATH, text);
}

// ---- turning it on ----

#[tokio::test]
async fn it_is_off_until_it_is_turned_on() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let a = Computer::new(&github, "a").await;
    assert_eq!(a.sync(), ProjectSync::default());
    assert_eq!(a.sync().status, ProjectSyncStatus::Off);
    a.make("Backend");
    a.minute().await;
    assert!(github.calls().iter().all(|c| !FILE_CALLS.contains(c)));
}

#[tokio::test]
async fn create_makes_a_private_pard_data_with_a_readme_and_waits_for_the_first_read() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let a = Computer::new(&github, "a").await;
    let changed = a
        .engine
        .enable_project_sync(SyncTarget::Create)
        .await
        .unwrap();
    assert_eq!(changed.project_sync, [super::PROJECT_SYNC_ID]);
    assert_eq!(a.sync().repo, Some(data()));
    assert_eq!(a.sync().status, ProjectSyncStatus::Waiting);
    assert!(github.repo_file(&data(), "README.md").is_some());
    assert_eq!(github.repo_file(&data(), FILE_PATH), None);
    let access = github
        .calls()
        .iter()
        .filter(|c| **c == "repository_access")
        .count();
    assert_eq!(access, 1, "it looked for pard-data before making it");
}

#[tokio::test]
async fn create_uses_a_pard_data_that_is_there_when_it_is_private() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_file_repo(data(), true);
    let a = Computer::new(&github, "a").await;
    a.enable().await;
    assert_eq!(a.sync().repo, Some(data()));
    assert!(!github.calls().contains(&"create_private_repository"));
}

#[tokio::test]
async fn a_create_whose_answer_was_lost_is_used_all_the_same() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.lose_next_repository_answers(1);
    let a = Computer::new(&github, "a").await;
    a.enable().await;
    assert_eq!(a.sync().repo, Some(data()));
    let created = github
        .calls()
        .iter()
        .filter(|c| **c == "create_private_repository")
        .count();
    assert_eq!(created, 1, "it never makes a second one");
}

#[tokio::test]
async fn a_create_that_cannot_reach_github_says_why_and_turns_nothing_on() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let a = Computer::new(&github, "a").await;
    a.engine.viewer().await.unwrap();
    github.fail_file_calls(Some(GithubError::Network("offline".into())));
    let error = a
        .engine
        .enable_project_sync(SyncTarget::Create)
        .await
        .unwrap_err();
    assert_eq!(error.code(), "github");
    assert_eq!(a.sync().status, ProjectSyncStatus::Off);
    let existing = a
        .engine
        .enable_project_sync(SyncTarget::Existing(data()))
        .await
        .unwrap_err();
    assert_eq!(existing.code(), "github");
    // A create that fails after looking is not tried again by itself.
    github.fail_file_calls(None);
    github.put_file_repo(data(), true);
    github.fail_file_calls(Some(GithubError::Unauthorized));
    let refused = a
        .engine
        .enable_project_sync(SyncTarget::Create)
        .await
        .unwrap_err();
    assert!(matches!(
        refused,
        ProjectSyncError::Github(GithubError::Unauthorized)
    ));
}

#[tokio::test]
async fn a_create_github_refuses_says_why_and_leaves_nothing_behind() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let a = Computer::new(&github, "a").await;
    github.refuse_repository_creates(Some(GithubError::Unexpected("HTTP 422".into())));
    let error = a
        .engine
        .enable_project_sync(SyncTarget::Create)
        .await
        .unwrap_err();
    assert_eq!(error.code(), "github");
    assert_eq!(a.sync().status, ProjectSyncStatus::Off);
    assert_eq!(github.repo_file(&data(), "README.md"), None);
}

#[tokio::test]
async fn a_public_repository_is_refused_always() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_file_repo(data(), false);
    let a = Computer::new(&github, "a").await;
    for target in [SyncTarget::Create, SyncTarget::Existing(data())] {
        let error = a.engine.enable_project_sync(target).await.unwrap_err();
        assert_eq!(error.code(), "public-repository");
        assert_eq!(
            error.to_string(),
            "pard keeps projects only in a private repository."
        );
    }
    assert_eq!(a.sync().status, ProjectSyncStatus::Off);
    assert!(!github.calls().contains(&"create_private_repository"));
}

#[tokio::test]
async fn a_repository_the_user_cannot_write_to_or_that_does_not_exist_is_refused_with_its_reason() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_file_repo(data(), true);
    github.set_file_repo_writable(&data(), false);
    let a = Computer::new(&github, "a").await;
    let read_only = a
        .engine
        .enable_project_sync(SyncTarget::Existing(data()))
        .await
        .unwrap_err();
    assert_eq!(read_only.code(), "not-writable");
    assert!(read_only.to_string().contains("octo/pard-data"));
    let missing = a
        .engine
        .enable_project_sync(SyncTarget::Existing(repo("acme/nothing")))
        .await
        .unwrap_err();
    assert_eq!(missing.code(), "not-found");
    assert!(missing.to_string().contains("acme/nothing"));
    assert!(
        !github.calls().contains(&"create_private_repository"),
        "only Create makes one"
    );
    assert_eq!(a.sync().status, ProjectSyncStatus::Off);
}

#[tokio::test]
async fn the_spend_of_turning_it_on_counts_against_the_budget() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let a = Computer::new(&github, "a").await;
    a.enable().await;
    // Looking for pard-data (a `404`), and making it.
    assert_eq!(a.engine.spent_last_hour().await.rest_requests, 2);
}

#[tokio::test]
async fn a_create_while_signed_out_is_refused_as_a_github_error() {
    let github = Arc::new(FakeGithub::default());
    let a = Computer::new(&github, "a").await;
    let error = a
        .engine
        .enable_project_sync(SyncTarget::Create)
        .await
        .unwrap_err();
    assert_eq!(error.code(), "github");
    assert!(matches!(
        error,
        ProjectSyncError::Github(GithubError::Unauthorized)
    ));
    assert_eq!(a.sync().status, ProjectSyncStatus::Off);
}

#[test]
fn a_viewer_error_keeps_its_kind() {
    use crate::ViewerError;
    assert!(matches!(
        ProjectSyncError::from(ViewerError::Github(GithubError::Unauthorized)),
        ProjectSyncError::Github(GithubError::Unauthorized)
    ));
    assert!(matches!(
        ProjectSyncError::from(ViewerError::Db(crate::DbError::WriterGone("state"))),
        ProjectSyncError::Storage(_)
    ));
}

#[test]
fn every_refusal_has_a_code() {
    let codes = [
        ProjectSyncError::Public("a/b".into()).code(),
        ProjectSyncError::NotWritable("a/b".into()).code(),
        ProjectSyncError::NotFound("a/b".into()).code(),
        ProjectSyncError::Github(GithubError::Unauthorized).code(),
        ProjectSyncError::Storage(crate::DbError::WriterGone("state")).code(),
    ];
    assert_eq!(
        codes,
        [
            "public-repository",
            "not-writable",
            "not-found",
            "github",
            "storage"
        ]
    );
}

#[tokio::test]
async fn turning_it_off_forgets_the_repository_and_keeps_the_projects_and_the_file() {
    let (github, a, _b) = pair().await;
    a.make("Backend");
    a.minute().await;
    assert!(file(&github).contains("Backend"));
    let changed = a.engine.disable_project_sync().unwrap();
    assert_eq!(changed.project_sync, [super::PROJECT_SYNC_ID]);
    assert_eq!(a.sync(), ProjectSync::default());
    assert_eq!(a.names(), ["Backend"]);
    assert!(file(&github).contains("Backend"));
    assert!(
        a.engine.disable_project_sync().unwrap().is_empty(),
        "already off"
    );
}

#[tokio::test]
async fn off_then_on_again_catches_up_with_what_happened_meanwhile() {
    let (github, a, b) = pair().await;
    let one = a.make("One");
    converge(&[&a, &b]).await;
    a.engine.disable_project_sync().unwrap();
    a.rename(&one, "One, renamed here");
    b.make("Two");
    converge(&[&b]).await;
    let before = commits(&github);
    // Nothing of A's reaches GitHub while it is off.
    a.minute().await;
    assert_eq!(commits(&github), before);
    a.enable_existing().await;
    converge(&[&a, &b]).await;
    assert_eq!(a.projects(), b.projects());
    let mut names = a.names();
    names.sort();
    assert_eq!(names, ["One, renamed here", "Two"]);
}

// ---- two computers ----

#[tokio::test]
async fn a_project_made_on_one_computer_shows_on_the_other() {
    let (_github, a, b) = pair().await;
    a.make("Backend");
    converge(&[&a, &b]).await;
    assert_eq!(b.names(), ["Backend"]);
    assert_eq!(a.projects(), b.projects());
}

#[tokio::test]
async fn each_edits_another_project_at_once_and_both_end_equal() {
    let (_github, a, b) = pair().await;
    let one = a.make("One");
    let two = a.make("Two");
    converge(&[&a, &b]).await;
    a.rename(&one, "One, by A");
    b.rename(&two, "Two, by B");
    converge(&[&a, &b]).await;
    assert_eq!(a.projects(), b.projects());
    assert_eq!(a.names(), ["One, by A", "Two, by B"]);
}

#[tokio::test]
async fn both_edit_the_same_project_and_the_newest_wins_on_both() {
    let (_github, a, b) = pair().await;
    let one = a.make("One");
    converge(&[&a, &b]).await;
    b.rename(&one, "By B, earlier");
    a.clock.advance(20 * SECOND);
    a.rename(&one, "By A, later");
    converge(&[&a, &b]).await;
    assert_eq!(a.names(), ["By A, later"]);
    assert_eq!(a.projects(), b.projects());
}

#[tokio::test]
async fn the_newest_edit_wins_whichever_computer_sends_first() {
    let (_github, a, b) = pair().await;
    let one = a.make("One");
    converge(&[&a, &b]).await;
    a.rename(&one, "By A, earlier");
    b.clock.advance(20 * SECOND);
    b.rename(&one, "By B, later");
    // The older edit reaches GitHub last this time.
    converge(&[&b, &a]).await;
    assert_eq!(a.names(), ["By B, later"]);
    assert_eq!(a.projects(), b.projects());
}

#[tokio::test]
async fn a_delete_reaches_the_other_computer_and_does_not_come_back() {
    let (github, a, b) = pair().await;
    let one = a.make("One");
    a.make("Two");
    converge(&[&a, &b]).await;
    a.engine.delete_pard_project(&one).unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(b.names(), ["Two"]);
    for _ in 0..3 {
        converge(&[&a, &b]).await;
    }
    assert_eq!(a.names(), ["Two"]);
    assert_eq!(b.names(), ["Two"]);
    assert!(
        file(&github).contains("deleted_at"),
        "the mark stays in the file"
    );
}

#[tokio::test]
async fn a_delete_does_not_come_back_when_the_other_computer_was_off_for_a_day() {
    let (_github, a, b) = pair().await;
    let one = a.make("One");
    let two = a.make("Two");
    converge(&[&a, &b]).await;
    // B's app is closed for a day; A deletes One and sends it.
    a.engine.delete_pard_project(&one).unwrap();
    a.minute().await;
    a.clock.advance(DAY);
    b.clock.advance(DAY);
    // B wakes up, still holding One, and edits Two before anything is read.
    b.rename(&two, "Two, edited after a day");
    converge(&[&b, &a]).await;
    assert_eq!(b.names(), ["Two, edited after a day"]);
    assert_eq!(a.projects(), b.projects());
}

#[tokio::test]
async fn a_delete_newer_than_an_edit_removes_the_project_on_both() {
    let (_github, a, b) = pair().await;
    let one = a.make("One");
    converge(&[&a, &b]).await;
    b.rename(&one, "Edited");
    b.clock.advance(30 * SECOND);
    a.clock.advance(60 * SECOND);
    a.engine.delete_pard_project(&one).unwrap();
    converge(&[&a, &b]).await;
    assert!(a.names().is_empty() && b.names().is_empty());
}

#[tokio::test]
async fn an_edit_newer_than_a_delete_keeps_the_project_on_both() {
    let (_github, a, b) = pair().await;
    let one = a.make("One");
    converge(&[&a, &b]).await;
    a.engine.delete_pard_project(&one).unwrap();
    a.clock.advance(30 * SECOND);
    b.clock.advance(60 * SECOND);
    b.rename(&one, "Edited");
    converge(&[&a, &b]).await;
    assert_eq!(a.names(), ["Edited"]);
    assert_eq!(a.projects(), b.projects());
}

#[tokio::test]
async fn order_changes_reach_the_other_computer_and_the_newest_order_wins() {
    let (_github, a, b) = pair().await;
    let (one, two, three) = (a.make("One"), a.make("Two"), a.make("Three"));
    converge(&[&a, &b]).await;
    a.engine
        .reorder_pard_projects(vec![three.clone(), one.clone(), two.clone()])
        .unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(b.ids(), [three.clone(), one.clone(), two.clone()]);
    b.clock.advance(MINUTE);
    b.engine
        .reorder_pard_projects(vec![two.clone(), three.clone(), one.clone()])
        .unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(a.ids(), [two, three, one]);
    assert_eq!(a.projects(), b.projects());
}

#[tokio::test]
async fn both_write_at_the_same_instant_and_both_end_equal_with_no_change_lost() {
    let (github, a, b) = pair().await;
    let one = a.make("One");
    converge(&[&a, &b]).await;
    a.rename(&one, "One, by A");
    b.make("New on B");
    a.clock.advance(MINUTE + SECOND);
    b.clock.advance(MINUTE + SECOND);
    // A's write waits at GitHub's door; B's goes in first, so A's is refused as stale.
    github.hold_next_file_call(HoldPoint::BeforeWrite);
    let held = {
        let engine = a.engine.clone();
        tokio::spawn(async move { engine.advance(Attention::Focused).await })
    };
    while !github.file_call_is_held() {
        tokio::task::yield_now().await;
    }
    b.advance().await;
    github.release_held_call();
    held.await.unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(a.projects(), b.projects());
    let mut names = a.names();
    names.sort();
    assert_eq!(names, ["New on B", "One, by A"]);
}

#[tokio::test]
async fn three_lost_races_in_a_row_wait_for_the_next_interval() {
    let (github, a, _b) = pair().await;
    a.make("One");
    a.clock.advance(MINUTE + SECOND);
    // Another computer's commit lands just before each of the three writes: the file moves.
    github.refuse_next_file_writes_as_stale(3);
    let since = github.calls_len();
    a.advance().await;
    let writes = github.count_calls_since(since, |c| c == "write_file");
    assert_eq!(writes, 3, "it tried three times, no more");
    assert!(!file(&github).contains("One"), "nothing of ours went in");
    assert_eq!(a.reason(), None, "a race is not a refusal");
    // It waits for the next interval, not the next second.
    a.clock.advance(30 * SECOND);
    a.advance().await;
    assert_eq!(github.count_calls_since(since, |c| c == "write_file"), 3);
    a.clock.advance(31 * SECOND);
    a.advance().await;
    assert!(file(&github).contains("One"));
}

#[tokio::test]
async fn a_real_race_converges_with_no_problem() {
    let (github, a, b) = pair().await;
    a.make("One");
    a.clock.advance(MINUTE + SECOND);
    github.refuse_next_file_writes_as_stale(1);
    a.advance().await;
    assert!(file(&github).contains("One"), "the second attempt went in");
    assert_eq!(a.reason(), None);
    converge(&[&a, &b]).await;
    assert_eq!(b.names(), ["One"]);
}

#[tokio::test]
async fn enabling_on_a_computer_with_projects_of_its_own_keeps_all_of_them() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let a = Computer::new(&github, "a").await;
    let b = Computer::new(&github, "b").await;
    a.make("From A");
    b.make("From B");
    b.make("Also from B");
    a.enable().await;
    converge(&[&a]).await;
    b.enable_existing().await;
    converge(&[&a, &b]).await;
    let mut names = a.names();
    names.sort();
    assert_eq!(names, ["Also from B", "From A", "From B"]);
    assert_eq!(a.projects(), b.projects());
}

#[tokio::test]
async fn a_repository_that_already_holds_a_file_is_merged_with_the_projects_here() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_file_repo(data(), true);
    put_file(
        &github,
        r#"{"version":1,"order":{"updated_at":5,"ids":["pp_x"]},"projects":[
            {"id":"pp_x","name":"Already there","icon":"Rocket","sources":[{"repo":"acme/api","label":"bug"}],"updated_at":5}]}"#,
    );
    let a = Computer::new(&github, "a").await;
    a.make("Mine");
    a.enable_existing().await;
    converge(&[&a]).await;
    let mut names = a.names();
    names.sort();
    assert_eq!(names, ["Already there", "Mine"]);
    let there = a.projects().into_iter().find(|p| p.id == "pp_x").unwrap();
    assert_eq!(there.icon, IconName::project("rocket"));
    assert_eq!(there.sources[0].label.as_deref(), Some("bug"));
    assert!(file(&github).contains("Mine"));
    assert!(file(&github).contains("Already there"));
}

#[tokio::test]
async fn two_projects_with_the_same_name_made_on_two_computers_both_stay_and_both_can_be_edited() {
    let (_github, a, b) = pair().await;
    let on_a = a.make("Same name");
    let on_b = b.make("Same name");
    converge(&[&a, &b]).await;
    assert_eq!(a.names(), ["Same name", "Same name"]);
    assert_eq!(a.projects(), b.projects());
    // Its name did not change, so the name rule does not stop an edit of something else.
    let mut edit = draft(Some(&on_a), "Same name");
    edit.icon = IconName::project("rocket");
    a.engine.save_pard_project(edit).unwrap();
    let mut edit = draft(Some(&on_b), "Same name");
    edit.icon = IconName::project("zap");
    a.engine.save_pard_project(edit).unwrap();
    // A name that changes still has to be free, and so does a new one.
    let error = a
        .engine
        .save_pard_project(draft(None, "Same name"))
        .unwrap_err();
    assert_eq!(error.code(), "name-taken");
    a.rename(&on_a, "Different");
    let error = a
        .engine
        .save_pard_project(draft(Some(&on_a), "Same name"))
        .unwrap_err();
    assert_eq!(error.code(), "name-taken");
}

#[tokio::test]
async fn a_project_whose_repositories_are_not_chosen_here_stays_and_can_be_edited() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let a = Computer::new(&github, "a").await;
    a.enable().await;
    let on_a = a.make("Backend");
    converge(&[&a]).await;
    // Another computer, where nothing is chosen.
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let b = open(dir.path(), &github, &clock, "b");
    b.enable_project_sync(SyncTarget::Existing(data()))
        .await
        .unwrap();
    b.advance(Attention::Focused).await;
    let projects = b.snapshot().unwrap().pard_projects;
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].sources[0].repo, repo("acme/api"));
    let renamed = b.save_pard_project(draft(Some(&on_a), "Backend, renamed"));
    assert!(
        renamed.is_ok(),
        "a repository the project holds stays valid"
    );
}

#[tokio::test]
async fn two_accounts_keep_their_own_projects_apart() {
    let octo = Arc::new(FakeGithub::signed_in("octo"));
    let hubot = Arc::new(FakeGithub::signed_in("hubot"));
    let a = Computer::new(&octo, "a").await;
    let b = Computer::new(&hubot, "b").await;
    a.enable().await;
    b.enable().await;
    a.make("Octo's");
    b.make("Hubot's");
    converge(&[&a, &b]).await;
    assert_eq!(a.names(), ["Octo's"]);
    assert_eq!(b.names(), ["Hubot's"]);
    assert!(
        octo.repo_file(&data(), FILE_PATH)
            .unwrap()
            .contains("Octo's")
    );
    assert!(
        !octo
            .repo_file(&data(), FILE_PATH)
            .unwrap()
            .contains("Hubot's")
    );
    let hubot_data = RepoRef::new("hubot", "pard-data");
    assert!(
        hubot
            .repo_file(&hubot_data, FILE_PATH)
            .unwrap()
            .contains("Hubot's")
    );
    assert_eq!(b.sync().repo, Some(hubot_data));
}

#[tokio::test]
async fn nothing_but_projects_goes_in_the_file() {
    let (github, a, b) = pair().await;
    let one = a.make("One");
    a.engine.delete_pard_project(&one).unwrap();
    a.make("Two");
    converge(&[&a, &b]).await;
    let text = file(&github);
    for word in ["token", "login", "octo", "path", "issue", "ghp_"] {
        assert!(!text.contains(word), "{word} in {text}");
    }
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["order", "projects", "version"]);
}

#[tokio::test]
async fn every_write_is_one_commit_in_the_documented_format() {
    let (github, a, _b) = pair().await;
    a.make("One");
    a.minute().await;
    assert_eq!(commits(&github), 1);
    let text = file(&github);
    assert!(text.starts_with("{\n  \"version\": 1,"), "{text}");
}

// ---- when it writes ----

#[tokio::test]
async fn ten_quick_reorders_make_one_commit() {
    let (github, a, b) = pair().await;
    let ids: Vec<String> = (0..10).map(|n| a.make(&format!("Project {n}"))).collect();
    converge(&[&a, &b]).await;
    let before = commits(&github);
    let mut order = ids.clone();
    for _ in 0..10 {
        order.rotate_left(1);
        a.engine.reorder_pard_projects(order.clone()).unwrap();
        a.clock.advance(100);
        a.advance().await;
    }
    assert_eq!(
        commits(&github),
        before,
        "nothing went out while the user was still dragging"
    );
    a.clock.advance(3 * SECOND);
    a.advance().await;
    assert_eq!(commits(&github), before + 1);
    converge(&[&a, &b]).await;
    assert_eq!(b.ids(), order);
    assert_eq!(commits(&github), before + 1, "and nothing more followed");
}

#[tokio::test]
async fn a_local_change_is_sent_about_two_seconds_after_the_last_one_and_the_wake_says_so() {
    let (github, a, _b) = pair().await;
    a.make("One");
    let advanced = a.advance().await;
    assert_eq!(file(&github), "");
    assert_eq!(advanced.next_wake.0, a.now() + 2 * SECOND);
    a.clock.advance(2 * SECOND);
    a.advance().await;
    assert!(file(&github).contains("One"));
}

#[tokio::test]
async fn no_change_makes_no_commit_in_a_whole_simulated_day() {
    let (github, a, b) = pair().await;
    a.make("One");
    b.make("Two");
    converge(&[&a, &b]).await;
    let before = commits(&github);
    for _ in 0..(DAY / (10 * MINUTE)) {
        for computer in [&a, &b] {
            computer.clock.advance(10 * MINUTE);
            computer.advance().await;
        }
    }
    assert_eq!(commits(&github), before);
    assert_eq!(a.projects(), b.projects());
}

#[tokio::test]
async fn an_idle_hour_costs_nothing_focused_or_in_the_background() {
    let (github, a, b) = pair().await;
    a.make("One");
    converge(&[&a, &b]).await;
    let since = github.calls_len();
    for _ in 0..60 {
        for computer in [&a, &b] {
            computer.clock.advance(MINUTE);
            computer.advance().await;
        }
    }
    assert!(
        file_calls_since(&github, since) >= 60,
        "it did read every minute"
    );
    assert_eq!(spent_on_files_since(&github, since), Usage::NONE);
    let since = github.calls_len();
    for _ in 0..6 {
        for computer in [&a, &b] {
            computer.clock.advance(10 * MINUTE);
            computer.engine.advance(Attention::Background).await;
        }
    }
    assert!(file_calls_since(&github, since) >= 6);
    assert_eq!(spent_on_files_since(&github, since), Usage::NONE);
}

#[tokio::test]
async fn it_reads_every_minute_focused_and_every_ten_in_the_background() {
    let (github, a, b) = pair().await;
    a.make("One");
    converge(&[&a, &b]).await;
    let reads = |since: usize| github.count_calls_since(since, |c| c == "read_file");
    let since = github.calls_len();
    a.clock.advance(59 * SECOND);
    a.advance().await;
    assert_eq!(reads(since), 0);
    a.clock.advance(2 * SECOND);
    a.advance().await;
    assert_eq!(reads(since), 1);
    let since = github.calls_len();
    a.clock.advance(9 * MINUTE);
    a.engine.advance(Attention::Background).await;
    assert_eq!(reads(since), 0);
    a.clock.advance(2 * MINUTE);
    a.engine.advance(Attention::Background).await;
    assert_eq!(reads(since), 1);
}

#[tokio::test]
async fn sync_now_makes_the_read_due_at_once() {
    let (github, a, _b) = pair().await;
    a.make("One");
    converge(&[&a]).await;
    let since = github.calls_len();
    a.advance().await;
    assert_eq!(file_calls_since(&github, since), 0, "not due yet");
    a.engine.refresh_now().await;
    a.advance().await;
    assert_eq!(github.count_calls_since(since, |c| c == "read_file"), 1);
}

#[tokio::test]
async fn a_read_waits_while_the_budget_holds_the_rest_limit() {
    use crate::github::{RateReading, RateResource};
    let (github, a, _b) = pair().await;
    a.make("One");
    converge(&[&a]).await;
    github.set_rate_limit(RateReading {
        resource: RateResource::Rest,
        limit: 5_000,
        remaining: 0,
        used: 5_000,
        reset_at: Timestamp(a.now() + 30 * MINUTE),
    });
    // The other readers see the reading first; the projects file is held with them.
    a.clock.advance(MINUTE + SECOND);
    a.advance().await;
    // A change made now would go out, but GitHub has nothing left to give.
    a.make("Waits");
    a.clock.advance(3 * SECOND);
    let since = github.calls_len();
    a.advance().await;
    assert_eq!(
        file_calls_since(&github, since),
        0,
        "held until the limit resets"
    );
    assert!(!file(&github).contains("Waits"));
    a.clock.advance(31 * MINUTE);
    a.advance().await;
    a.advance().await;
    assert!(file(&github).contains("Waits"), "it goes after the reset");
}

#[tokio::test]
async fn a_rate_limited_read_waits_what_github_says_and_is_reported() {
    let (github, a, _b) = pair().await;
    a.make("One");
    converge(&[&a]).await;
    let reads = |since: usize| github.count_calls_since(since, |c| c == "read_file");
    github.fail_file_calls(Some(GithubError::RateLimited {
        retry_after_secs: Some(600),
        reset_at: None,
    }));
    a.clock.advance(MINUTE + SECOND);
    let limited = a.advance().await;
    assert_eq!(sync_failures(&limited), 1);
    github.fail_file_calls(None);
    let since = github.calls_len();
    a.clock.advance(5 * MINUTE);
    a.advance().await;
    a.engine.refresh_now().await;
    a.advance().await;
    assert_eq!(reads(since), 0, "it keeps waiting, a refresh included");
    a.clock.advance(6 * MINUTE);
    a.advance().await;
    assert_eq!(reads(since), 1);
    // Without a wait given, it waits a minute; with a reset to come, until then.
    github.fail_file_calls(Some(GithubError::RateLimited {
        retry_after_secs: None,
        reset_at: None,
    }));
    a.clock.advance(MINUTE + SECOND);
    a.advance().await;
    github.fail_file_calls(None);
    let since = github.calls_len();
    a.clock.advance(30 * SECOND);
    a.advance().await;
    assert_eq!(reads(since), 0);
    a.clock.advance(31 * SECOND);
    a.advance().await;
    assert_eq!(reads(since), 1);
    github.fail_file_calls(Some(GithubError::RateLimited {
        retry_after_secs: None,
        reset_at: Some(Timestamp(a.now() + 20 * MINUTE)),
    }));
    a.clock.advance(MINUTE + SECOND);
    a.advance().await;
    github.fail_file_calls(None);
    let since = github.calls_len();
    a.clock.advance(10 * MINUTE);
    a.advance().await;
    assert_eq!(reads(since), 0);
    a.clock.advance(10 * MINUTE);
    a.advance().await;
    assert_eq!(reads(since), 1);
}

#[tokio::test]
async fn a_change_on_github_shows_at_the_next_read_and_only_visible_changes_are_announced() {
    let (github, a, b) = pair().await;
    a.make("One");
    converge(&[&a, &b]).await;
    let quiet = b.minute().await;
    assert!(quiet.changed.pard_projects.is_empty());
    assert!(
        quiet.changed.project_sync.is_empty(),
        "the status did not change"
    );
    // Someone adds a project on github.com.
    let text = file(&github).replace(
        "\"projects\": [",
        "\"projects\": [\n    {\"id\":\"pp_web\",\"name\":\"From the web\",\"icon\":\"Cube\",\"sources\":[{\"repo\":\"acme/web\",\"label\":null}],\"updated_at\":7},",
    );
    put_file(&github, &text);
    let seen = b.minute().await;
    assert!(seen.changed.pard_projects.contains(&"pp_web".to_string()));
    assert!(b.names().contains(&"From the web".to_string()));
    // A tombstone for a project this computer never had is not a visible change.
    let text = file(&github).replace(
        "\"projects\": [",
        "\"projects\": [\n    {\"id\":\"pp_never\",\"name\":\"Never seen\",\"icon\":\"Cube\",\"sources\":[{\"repo\":\"acme/web\",\"label\":null}],\"updated_at\":3,\"deleted_at\":3},",
    );
    put_file(&github, &text);
    let unseen = b.minute().await;
    assert!(unseen.changed.pard_projects.is_empty());
}

#[tokio::test]
async fn the_status_follows_the_sync_and_is_announced() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let a = Computer::new(&github, "a").await;
    a.enable().await;
    assert_eq!(a.sync().status, ProjectSyncStatus::Waiting);
    a.make("One");
    let advanced = a.minute().await;
    assert_eq!(
        a.sync().status,
        ProjectSyncStatus::InStep {
            at: Timestamp(a.now())
        }
    );
    assert_eq!(advanced.changed.project_sync, [super::PROJECT_SYNC_ID]);
    let again = a
        .engine
        .fetch(Entity::ProjectSync, &[super::PROJECT_SYNC_ID.to_string()])
        .unwrap();
    assert_eq!(again.project_sync, a.sync());
    assert!(
        again.pard_projects.is_empty(),
        "a fetch brings only its entity"
    );
}

// ---- turned off while a call is out ----

/// A change of A's is due, its call stops at `point`, the sync is turned off there, and the
/// call goes on.
async fn turned_off_at(point: HoldPoint, github: &Arc<FakeGithub>, a: &Computer) {
    a.make("Only here");
    a.clock.advance(MINUTE + SECOND);
    github.hold_next_file_call(point);
    let held = {
        let engine = a.engine.clone();
        tokio::spawn(async move { engine.advance(Attention::Focused).await })
    };
    while !github.file_call_is_held() {
        tokio::task::yield_now().await;
    }
    a.engine.disable_project_sync().unwrap();
    github.release_held_call();
    held.await.unwrap();
}

#[tokio::test]
async fn turned_off_while_it_reads_it_neither_writes_nor_takes_what_the_file_holds() {
    let (github, a, b) = pair().await;
    b.make("From B");
    b.minute().await;
    let since = github.calls_len();
    turned_off_at(HoldPoint::BeforeRead, &github, &a).await;
    assert_eq!(github.count_calls_since(since, |c| c == "write_file"), 0);
    assert_eq!(a.names(), ["Only here"]);
    assert!(!file(&github).contains("Only here"));
}

#[tokio::test]
async fn turned_off_while_it_asks_about_the_repository_it_writes_nothing() {
    let (github, a, _b) = pair().await;
    let since = github.calls_len();
    turned_off_at(HoldPoint::BeforeAccess, &github, &a).await;
    assert_eq!(github.count_calls_since(since, |c| c == "write_file"), 0);
}

#[tokio::test]
async fn turned_off_while_a_lost_race_writes_it_does_not_try_again() {
    let (github, a, _b) = pair().await;
    github.refuse_next_file_writes_as_stale(1);
    let since = github.calls_len();
    turned_off_at(HoldPoint::BeforeWrite, &github, &a).await;
    assert_eq!(github.count_calls_since(since, |c| c == "write_file"), 1);
    assert!(!file(&github).contains("Only here"));
}

// ---- crashes, restarts, offline ----

#[tokio::test]
async fn a_crash_between_the_read_and_the_merge_loses_nothing() {
    let (github, mut a, b) = pair().await;
    b.make("From B");
    b.minute().await;
    a.clock.advance(MINUTE + SECOND);
    github.hold_next_file_call(HoldPoint::BeforeRead);
    let held = {
        let engine = a.engine.clone();
        tokio::spawn(async move { engine.advance(Attention::Focused).await })
    };
    while !github.file_call_is_held() {
        tokio::task::yield_now().await;
    }
    // The app dies here: the read was asked for, and nothing was stored.
    held.abort();
    assert!(held.await.unwrap_err().is_cancelled());
    github.release_held_call();
    assert_eq!(a.stored().content, None);
    a.restart();
    assert!(a.names().is_empty());
    a.minute().await;
    assert_eq!(a.names(), ["From B"]);
    assert_eq!(commits(&github), 1);
}

#[tokio::test]
async fn a_crash_between_the_write_and_recording_its_sha_makes_no_second_commit() {
    let (github, mut a, b) = pair().await;
    a.make("One");
    a.clock.advance(MINUTE + SECOND);
    github.hold_next_file_call(HoldPoint::AfterWrite);
    let held = {
        let engine = a.engine.clone();
        tokio::spawn(async move { engine.advance(Attention::Focused).await })
    };
    while !github.file_call_is_held() {
        tokio::task::yield_now().await;
    }
    // The commit is on GitHub; the app dies before it can keep the new `sha`.
    held.abort();
    assert!(held.await.unwrap_err().is_cancelled());
    github.release_held_call();
    assert_eq!(commits(&github), 1);
    let kept = a.stored().sha;
    assert_ne!(kept, github_sha(&github).await, "the new sha was not kept");
    a.restart();
    a.minute().await;
    assert_eq!(commits(&github), 1, "the file already held everything");
    assert_eq!(a.names(), ["One"]);
    assert_eq!(a.stored().sha, github_sha(&github).await);
    converge(&[&a, &b]).await;
    assert_eq!(b.names(), ["One"]);
    assert_eq!(commits(&github), 1);
}

#[tokio::test]
async fn a_restart_with_unsent_changes_sends_them() {
    let (github, mut a, b) = pair().await;
    a.make("One");
    converge(&[&a, &b]).await;
    a.make("Made just before closing");
    // The app closes before the change settles, and opens a day later.
    a.restart();
    a.clock.advance(DAY);
    a.advance().await;
    assert!(file(&github).contains("Made just before closing"));
    converge(&[&a, &b]).await;
    assert_eq!(b.projects(), a.projects());
    assert_eq!(b.names().len(), 2);
}

#[tokio::test]
async fn a_restart_reads_for_free_when_nothing_changed() {
    let (github, mut a, b) = pair().await;
    a.make("One");
    converge(&[&a, &b]).await;
    a.restart();
    let since = github.calls_len();
    a.advance().await;
    assert_eq!(github.count_calls_since(since, |c| c == "read_file"), 1);
    assert_eq!(spent_on_files_since(&github, since), Usage::NONE);
}

#[tokio::test]
async fn offline_then_online_keeps_the_state_and_catches_up() {
    let (github, a, b) = pair().await;
    let one = a.make("One");
    converge(&[&a, &b]).await;
    github.fail_file_calls(Some(GithubError::Network("no connection".into())));
    a.rename(&one, "Edited offline");
    a.make("Made offline");
    let offline = a.minute().await;
    assert_eq!(sync_failures(&offline), 1);
    assert!(
        matches!(a.sync().status, ProjectSyncStatus::InStep { .. }),
        "the last state is kept: {:?}",
        a.sync().status
    );
    a.clock.advance(DAY);
    a.advance().await;
    assert_eq!(a.names(), ["Edited offline", "Made offline"]);
    github.fail_file_calls(None);
    converge(&[&a, &b]).await;
    assert_eq!(b.names(), ["Edited offline", "Made offline"]);
    assert_eq!(a.projects(), b.projects());
    assert!(a.reason().is_none());
}

#[tokio::test]
async fn a_refused_token_is_reported_and_tried_again() {
    let (github, a, _b) = pair().await;
    a.make("One");
    github.fail_file_calls(Some(GithubError::Unauthorized));
    let refused = a.minute().await;
    assert_eq!(sync_failures(&refused), 1);
    github.fail_file_calls(None);
    a.minute().await;
    assert!(file(&github).contains("One"));
}

// ---- when the repository or the file is not what it was ----

#[tokio::test]
async fn a_repository_made_public_stops_the_sync_and_nothing_is_written() {
    let (github, a, b) = pair().await;
    a.make("One");
    converge(&[&a, &b]).await;
    let before = commits(&github);
    github.set_file_repo_private(&data(), false);
    a.make("Made while public");
    a.minute().await;
    assert_eq!(commits(&github), before);
    let reason = a.reason().expect("it stopped");
    assert!(reason.contains("octo/pard-data is public"), "{reason}");
    assert!(reason.contains("only in a private repository"), "{reason}");
    assert_eq!(a.names().len(), 2, "local projects stay");
    // Still public a minute later: still stopped, still nothing written.
    a.minute().await;
    assert_eq!(commits(&github), before);
    assert!(a.reason().unwrap().contains("is public"));
    // Made private again, it goes on from where it was.
    github.set_file_repo_private(&data(), true);
    a.minute().await;
    assert!(a.reason().is_none());
    assert!(file(&github).contains("Made while public"));
}

#[tokio::test]
async fn a_repository_that_is_read_only_now_stops_the_sync_and_nothing_is_written() {
    let (github, a, _b) = pair().await;
    a.make("One");
    converge(&[&a]).await;
    let before = commits(&github);
    github.set_file_repo_writable(&data(), false);
    a.make("Two");
    a.minute().await;
    assert_eq!(commits(&github), before);
    assert!(a.reason().unwrap().contains("can no longer write"));
    github.set_file_repo_writable(&data(), true);
    a.minute().await;
    assert!(file(&github).contains("Two"));
}

#[tokio::test]
async fn a_repository_that_is_gone_stops_the_sync_and_is_never_made_again() {
    let (github, a, _b) = pair().await;
    a.make("One");
    converge(&[&a]).await;
    github.delete_file_repo(&data());
    a.make("Two");
    a.minute().await;
    a.minute().await;
    assert!(a.reason().unwrap().contains("does not exist anymore"));
    assert_eq!(a.names().len(), 2);
    assert_eq!(
        github
            .calls()
            .iter()
            .filter(|c| **c == "create_private_repository")
            .count(),
        1,
        "only the one that made it in the first place"
    );
    assert_eq!(github.repo_file(&data(), FILE_PATH), None);
}

#[tokio::test]
async fn a_higher_version_is_never_overwritten_and_local_projects_stay() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_file_repo(data(), true);
    let newer = r#"{"version":2,"order":{"updated_at":1,"ids":[]},"projects":[{"future":true}]}"#;
    put_file(&github, newer);
    let a = Computer::new(&github, "a").await;
    a.make("Mine");
    a.enable_existing().await;
    converge(&[&a]).await;
    assert_eq!(file(&github), newer);
    assert_eq!(commits(&github), 1);
    assert_eq!(a.names(), ["Mine"]);
    assert!(a.reason().unwrap().contains("newer pard"));
    // A change made now is not sent either, though no read is due.
    a.make("Made later");
    a.clock.advance(3 * SECOND);
    a.advance().await;
    assert_eq!(file(&github), newer);
    // Its `ETag` is kept, so looking again is free.
    let since = github.calls_len();
    a.minute().await;
    assert_eq!(
        spent_on_files_since(&github, since).rest_requests,
        1,
        "only the access check"
    );
    // Fixed by a newer pard's file being replaced with a readable one, it goes on.
    put_file(
        &github,
        r#"{"version":1,"order":{"updated_at":1,"ids":[]},"projects":[]}"#,
    );
    a.minute().await;
    assert!(a.reason().is_none());
    assert!(file(&github).contains("Mine"));
}

#[tokio::test]
async fn a_file_that_is_not_valid_is_never_overwritten() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_file_repo(data(), true);
    let a = Computer::new(&github, "a").await;
    a.make("Mine");
    a.enable_existing().await;
    for broken in ["this is not json", "[1,2]", r#"{"version":1}"#] {
        put_file(&github, broken);
        converge(&[&a]).await;
        assert_eq!(file(&github), broken);
        assert!(a.reason().unwrap().contains("cannot be read"), "{broken}");
        assert_eq!(a.names(), ["Mine"]);
    }
}

#[tokio::test]
async fn a_project_that_breaks_a_local_rule_is_skipped_and_stays_in_the_file() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_file_repo(data(), true);
    put_file(
        &github,
        r#"{"version":1,"order":{"updated_at":1,"ids":[]},"projects":[
            {"id":"pp_blank","name":"  ","icon":"Cube","sources":[{"repo":"acme/api","label":null}],"updated_at":1},
            {"id":"pp_none","name":"No source","icon":"Cube","sources":[],"updated_at":1},
            {"id":"pp_good","name":"Good","icon":"Cube","sources":[{"repo":"acme/api","label":null}],"updated_at":1}]}"#,
    );
    let a = Computer::new(&github, "a").await;
    a.enable_existing().await;
    a.make("Mine");
    converge(&[&a]).await;
    let mut names = a.names();
    names.sort();
    assert_eq!(names, ["Good", "Mine"]);
    let text = file(&github);
    assert!(
        text.contains("pp_blank") && text.contains("pp_none"),
        "{text}"
    );
    assert!(text.contains("Mine"));
    assert!(a.reason().is_none());
}

#[tokio::test]
async fn an_icon_this_build_does_not_know_keeps_its_name_through_a_merge() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_file_repo(data(), true);
    put_file(
        &github,
        r#"{"version":1,"order":{"updated_at":1,"ids":["pp_x"]},"projects":[
            {"id":"pp_x","name":"Fancy","icon":"Sparkle","sources":[{"repo":"acme/api","label":null}],"updated_at":1}]}"#,
    );
    let a = Computer::new(&github, "a").await;
    a.enable_existing().await;
    a.make("Mine");
    converge(&[&a]).await;
    assert_eq!(
        a.projects().iter().find(|p| p.id == "pp_x").unwrap().icon,
        IconName::project("box"),
        "it shows as the cube"
    );
    let text = file(&github);
    assert!(text.contains("\"Sparkle\""), "{text}");
    assert!(text.contains("Mine"));
}

#[tokio::test]
async fn a_file_somebody_formatted_differently_is_not_rewritten_for_nothing() {
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_file_repo(data(), true);
    let compact = r#"{"version":1,"order":{"updated_at":1,"ids":["pp_x"]},"projects":[{"id":"pp_x","name":"Compact","icon":"Cube","sources":[{"repo":"acme/api","label":null}],"updated_at":1}]}"#;
    put_file(&github, compact);
    let a = Computer::new(&github, "a").await;
    a.enable_existing().await;
    converge(&[&a]).await;
    assert_eq!(a.names(), ["Compact"]);
    assert_eq!(file(&github), compact);
    assert_eq!(commits(&github), 1);
}

#[tokio::test]
async fn an_access_check_that_gets_no_answer_writes_nothing_and_is_tried_at_the_next_interval() {
    let (github, a, _b) = pair().await;
    a.make("One");
    converge(&[&a]).await;
    let before = commits(&github);
    a.make("Two");
    a.clock.advance(MINUTE + SECOND);
    github.fail_access_checks(Some(GithubError::Network("down".into())));
    let advanced = a.advance().await;
    assert_eq!(sync_failures(&advanced), 1);
    assert_eq!(commits(&github), before, "it did not write blind");
    github.fail_access_checks(None);
    assert!(
        matches!(a.sync().status, ProjectSyncStatus::InStep { .. }),
        "a network failure does not change the status"
    );
    a.minute().await;
    assert_eq!(commits(&github), before + 1);
    assert!(file(&github).contains("Two"));
}

#[tokio::test]
async fn a_broken_state_database_is_reported_and_nothing_is_written() {
    let (github, a, _b) = pair().await;
    a.make("One");
    converge(&[&a]).await;
    let before = commits(&github);
    a.engine
        .storage
        .state
        .call(|c| c.execute_batch("DROP TABLE project_sync"))
        .unwrap();
    a.make("Two");
    let advanced = a.minute().await;
    assert_eq!(sync_failures(&advanced), 1);
    assert_eq!(commits(&github), before);
}

#[tokio::test]
async fn writes_wait_for_the_budgets_share_of_writes_and_none_is_lost() {
    let (github, a, b) = pair().await;
    a.make("Start");
    converge(&[&a, &b]).await;
    let before = commits(&github);
    // Other writes of the app already filled the minute.
    {
        let mut scheduler = a.engine.scheduler.lock().await;
        for _ in 0..40 {
            scheduler.budget_mut().record_write(Timestamp(a.now()));
        }
    }
    a.make("Waits");
    a.clock.advance(3 * SECOND);
    a.advance().await;
    assert_eq!(commits(&github), before, "the minute's share is spent");
    a.clock.advance(MINUTE);
    a.advance().await;
    assert_eq!(
        commits(&github),
        before + 1,
        "and it goes when the minute frees"
    );
    converge(&[&a, &b]).await;
    assert_eq!(a.projects(), b.projects());
    assert_eq!(b.names().len(), 2);
}

const RULE: &str = "Repository rule violations found. Changes must be made through a pull request.";

fn refused_text(repo: &str) -> String {
    format!(
        "GitHub refused to save your projects in {repo}: Repository rule violations found. \
         Changes must be made through a pull request."
    )
}

#[tokio::test]
async fn a_rule_that_refuses_the_commit_stops_the_sync_with_githubs_message() {
    let (github, a, _b) = pair().await;
    github.refuse_file_writes_by_rule(Some(RULE));
    a.make("One");
    a.minute().await;
    assert_eq!(a.reason(), Some(refused_text("octo/pard-data")));
    assert_eq!(a.names(), ["One"], "local projects stay");
    assert_eq!(file(&github), "", "the file was missing and stays missing");
    // Two writes proved it, no more.
    assert_eq!(github.count_calls_since(0, |c| c == "write_file"), 2);
}

#[tokio::test]
async fn a_rule_that_refuses_an_edit_of_a_file_that_is_there_stops_the_sync_too() {
    let (github, a, b) = pair().await;
    let one = a.make("One");
    converge(&[&a, &b]).await;
    let before = commits(&github);
    github.refuse_file_writes_by_rule(Some(RULE));
    a.rename(&one, "Renamed");
    a.minute().await;
    assert_eq!(a.reason(), Some(refused_text("octo/pard-data")));
    assert_eq!(commits(&github), before);
    assert_eq!(a.names(), ["Renamed"]);
}

#[tokio::test]
async fn a_refused_sync_does_not_write_again_every_interval() {
    let (github, a, _b) = pair().await;
    github.refuse_file_writes_by_rule(Some(RULE));
    a.make("One");
    a.minute().await;
    let writes = |since: usize| github.count_calls_since(since, |c| c == "write_file");
    let since = github.calls_len();
    for _ in 0..5 {
        a.minute().await;
    }
    assert_eq!(writes(since), 0, "intervals only read");
    assert!(a.reason().is_some(), "and the problem stands");
    // A change the user makes is tried.
    a.make("Two");
    a.clock.advance(3 * SECOND);
    a.advance().await;
    assert_eq!(writes(since), 2);
    // So is "sync now".
    let since = github.calls_len();
    a.engine.refresh_now().await;
    a.advance().await;
    assert_eq!(writes(since), 2);
}

#[tokio::test]
async fn a_refusal_lifts_by_itself_when_the_rule_goes_away() {
    let (github, a, b) = pair().await;
    github.refuse_file_writes_by_rule(Some(RULE));
    a.make("One");
    a.minute().await;
    assert!(a.reason().is_some());
    github.refuse_file_writes_by_rule(None);
    a.engine.refresh_now().await;
    a.advance().await;
    assert_eq!(a.reason(), None);
    assert!(matches!(a.sync().status, ProjectSyncStatus::InStep { .. }));
    assert!(file(&github).contains("One"));
    converge(&[&a, &b]).await;
    assert_eq!(b.names(), ["One"]);
}

#[tokio::test]
async fn one_unmoved_read_after_a_stale_write_is_not_proof() {
    let (github, a, _b) = pair().await;
    // The first write is refused, the file did not move, and the second goes in: a cache, not
    // a rule.
    github.refuse_next_file_writes_by_rule(1, "try again");
    a.make("One");
    a.minute().await;
    assert_eq!(a.reason(), None);
    assert!(file(&github).contains("One"));
}
