//! The pard engine: domain model, SQLite, sync and the write queue, behind a small facade.
//!
//! The design is in `docs/adr/0008-engine-facade-and-replica.md`. Only the facade is public;
//! every other module is internal to the crate.

pub mod clock;
mod db;
pub mod github;
pub mod model;
mod replica;
mod sync;

use std::path::PathBuf;
use std::sync::Arc;

pub use db::DbError;
pub use replica::{Changed, Entity};
pub use sync::{Attention, InitialPhase, InitialRead, InitialReadListener};

use clock::{Clock, Timestamp};
use github::{AvailablePage, Github, GithubError, Usage};
use model::{Issue, ProjectItem, RepoRef};
use rusqlite::OptionalExtension;
use sync::{Scheduler, Scope};

/// Where the engine keeps its files. One directory per account.
#[derive(Debug, Clone)]
pub struct Config {
    pub data_dir: PathBuf,
}

/// What the engine needs from outside (ADR-0008): GitHub and the time.
#[derive(Clone)]
pub struct Deps {
    pub github: Arc<dyn Github>,
    pub clock: Arc<dyn Clock>,
}

/// What the user chose to sync. Kept in `state.db`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    pub repos: Vec<RepoRef>,
    /// Projects by `node_id`.
    pub projects: Vec<String>,
}

impl Sources {
    /// A repository's issues and links, and a Project's items.
    fn scopes(&self) -> Vec<Scope> {
        let repos = self.repos.iter();
        repos
            .clone()
            .map(|r| Scope::Issues(r.clone()))
            .chain(self.projects.iter().map(|p| Scope::ProjectItems(p.clone())))
            .chain(repos.map(|r| Scope::Links(r.clone())))
            .collect()
    }
}

/// How priority is drawn in the UI: a user preference kept in `state.db`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PriorityIcons {
    /// One to three lines; urgent is three exclamation marks.
    #[default]
    Lines,
    /// Signal bars; urgent turns them into exclamation marks.
    Bars,
}

impl PriorityIcons {
    fn as_str(self) -> &'static str {
        match self {
            PriorityIcons::Lines => "lines",
            PriorityIcons::Bars => "bars",
        }
    }

    /// An unknown value (from a newer build, say) falls back to the default.
    fn parse(value: &str) -> Self {
        match value {
            "bars" => PriorityIcons::Bars,
            _ => PriorityIcons::Lines,
        }
    }
}

/// The `preference` key of [`PriorityIcons`].
const PRIORITY_ICONS_KEY: &str = "priority_icons";

/// Errors from [`Engine::open`].
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("could not create the data directory {path}: {source}")]
    DataDir {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Db(#[from] DbError),
}

/// A read that failed during [`Engine::advance`]. It is tried again at its next interval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// What was being read, for people: `issues of kuxyy/pard`.
    pub what: String,
    pub cause: FailureCause,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureCause {
    /// `Unauthorized` means the token must be refreshed or the user must sign in again.
    Github(GithubError),
    Storage(String),
}

/// What one [`Engine::advance`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advanced {
    /// When to call `advance` again, unless an action or a focus change comes first.
    pub next_wake: Timestamp,
    pub spent: Usage,
    pub changed: Changed,
    pub failed: Vec<Failure>,
}

/// The workspace entities of the chosen sources, for the UI's in-memory store (ADR-0006), or
/// the part of them a [`Engine::fetch`] asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The chosen repositories' issues, with their links, in repository and number order.
    pub issues: Vec<Issue>,
    /// The chosen Projects' items, in Project and item order.
    pub project_items: Vec<ProjectItem>,
}

/// At most this many pages of repositories (100 each) are listed for the picker.
const AVAILABLE_MAX_PAGES: usize = 10;

/// While another `advance` runs, a second call returns at once and asks to be called this much
/// later.
const BUSY_RETRY_MS: i64 = 1_000;

/// The engine facade (ADR-0008). `execute` and `subscribe` arrive with the features that need
/// them; until then the app turns `Advanced::changed` into `changed { entity, ids }` events
/// itself ([`Changed::by_entity`]).
pub struct Engine {
    storage: db::Storage,
    github: Arc<dyn Github>,
    clock: Arc<dyn Clock>,
    scheduler: tokio::sync::Mutex<Scheduler>,
}

impl Engine {
    /// Opens (or creates) `cache.db` and `state.db` in `cfg.data_dir`.
    ///
    /// `cache.db` is deleted and created again when its schema version differs from this build's.
    /// `state.db` is migrated; a `state.db` written by a newer build is refused.
    /// Write queue entries left halfway by a crash are finished or marked unknown
    /// (`replica::write_queue::recover`) before anything else runs.
    pub fn open(cfg: Config, deps: Deps) -> Result<Engine, OpenError> {
        std::fs::create_dir_all(&cfg.data_dir).map_err(|source| OpenError::DataDir {
            path: cfg.data_dir.clone(),
            source,
        })?;
        let storage = db::Storage::open(&cfg.data_dir)?;
        replica::write_queue::recover(&storage)?;
        let sources = load_sources(&storage.state)?;
        let scheduler = Scheduler::new(deps.github.clone(), deps.clock.clone(), sources.scopes());
        Ok(Engine {
            storage,
            github: deps.github,
            clock: deps.clock,
            scheduler: tokio::sync::Mutex::new(scheduler),
        })
    }

    pub fn sources(&self) -> Result<Sources, DbError> {
        load_sources(&self.storage.state)
    }

    /// Saves what to sync. A repository or Project kept from before keeps its schedule; a new
    /// one is read at the next `advance`.
    pub async fn set_sources(&self, sources: Sources) -> Result<(), DbError> {
        save_sources(&self.storage.state, &sources)?;
        self.scheduler.lock().await.set_scopes(sources.scopes());
        Ok(())
    }

    /// How the UI draws priority; the default until the user picks one.
    pub fn priority_icons(&self) -> Result<PriorityIcons, DbError> {
        self.storage.state.call(|c| {
            let value: Option<String> = c
                .query_row(
                    "SELECT value FROM preference WHERE key = ?1",
                    [PRIORITY_ICONS_KEY],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(value.map_or_else(PriorityIcons::default, |v| PriorityIcons::parse(&v)))
        })
    }

    pub fn set_priority_icons(&self, icons: PriorityIcons) -> Result<(), DbError> {
        self.storage.state.call(move |c| {
            c.execute(
                "INSERT INTO preference (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [PRIORITY_ICONS_KEY, icons.as_str()],
            )
            .map(|_| ())
        })
    }

    /// Runs every read that is due and says when to call again (ADR-0008 decision 1). One runs
    /// at a time: a second call returns at once with no work.
    pub async fn advance(&self, attention: Attention) -> Advanced {
        let Ok(mut scheduler) = self.scheduler.try_lock() else {
            return Advanced {
                next_wake: Timestamp(self.clock.now().0 + BUSY_RETRY_MS),
                spent: Usage::NONE,
                changed: Changed::default(),
                failed: Vec::new(),
            };
        };
        let advanced = scheduler.advance(&self.storage.cache, attention).await;
        Advanced {
            next_wake: advanced.next_wake,
            spent: advanced.spent,
            changed: advanced.changed,
            failed: advanced
                .failed
                .into_iter()
                .map(|(scope, error)| Failure {
                    what: scope.describe(),
                    cause: match error {
                        sync::SyncError::Github(e) => FailureCause::Github(e),
                        sync::SyncError::Db(e) => FailureCause::Storage(e.to_string()),
                    },
                })
                .collect(),
        }
    }

    /// Hears how the initial read of each scope goes, during `advance` and only while some
    /// scope was never fully read: at the start, after each page and when a read ends. The
    /// counts come from the pages read anyway; no call is added.
    pub async fn on_initial_read(&self, listener: InitialReadListener) {
        self.scheduler.lock().await.set_listener(listener);
    }

    /// What the user can choose to sync, for the sources picker: repositories most recently
    /// pushed first (up to 1,000) and Projects. Asked of GitHub each time; the spend counts
    /// against the Budget.
    pub async fn available(&self) -> Result<AvailablePage, GithubError> {
        let mut all = AvailablePage::default();
        let mut after = None;
        let mut spent = Usage::NONE;
        let mut result = Ok(());
        for _ in 0..AVAILABLE_MAX_PAGES {
            match self.github.list_available(after.take()).await {
                Ok(page) => {
                    spent = spent.plus(page.usage);
                    all.repos.extend(page.value.repos);
                    all.projects.extend(page.value.projects);
                    after = page.value.end_cursor;
                }
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
            if after.is_none() {
                break;
            }
        }
        self.scheduler
            .lock()
            .await
            .record(&self.storage.cache, spent);
        result.map(|()| all)
    }

    /// Everything the UI's store holds, read from `cache.db` for the chosen sources. Called once
    /// when the UI starts and again when the sources change; afterwards the UI applies `fetch`.
    pub fn snapshot(&self) -> Result<Snapshot, DbError> {
        self.read(None, true, true)
    }

    /// The entities a `changed { entity, ids }` named, as they are now. Issues for `Issues` and
    /// `Links`, Project items for `ProjectItems`. An id left out of the answer is no longer in
    /// the chosen sources: the UI drops it.
    pub fn fetch(&self, entity: Entity, ids: &[String]) -> Result<Snapshot, DbError> {
        match entity {
            Entity::Issues | Entity::Links => self.read(Some(ids), true, false),
            Entity::ProjectItems => self.read(Some(ids), false, true),
        }
    }

    fn read(
        &self,
        only: Option<&[String]>,
        issues: bool,
        items: bool,
    ) -> Result<Snapshot, DbError> {
        let sources = self.sources()?;
        let repos: Vec<String> = sources.repos.iter().map(RepoRef::full_name).collect();
        self.storage.cache_reader.call(|c| {
            Ok(Snapshot {
                issues: if issues {
                    replica::read_issues(c, &repos, only)?
                } else {
                    Vec::new()
                },
                project_items: if items {
                    replica::read_project_items(c, &sources.projects, only)?
                } else {
                    Vec::new()
                },
            })
        })
    }

    /// What was spent of each limit in the last hour, for Settings.
    pub async fn spent_last_hour(&self) -> Usage {
        self.scheduler.lock().await.spent_last_hour()
    }
}

fn load_sources(state: &db::Writer) -> Result<Sources, DbError> {
    state.call(|c| {
        let mut statement = c.prepare("SELECT kind, key FROM source ORDER BY kind, key")?;
        let rows =
            statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut sources = Sources::default();
        for row in rows {
            let (kind, key) = row?;
            if kind == "project" {
                sources.projects.push(key);
            } else if let Some((owner, name)) = key.split_once('/') {
                sources.repos.push(RepoRef::new(owner, name));
            }
        }
        Ok(sources)
    })
}

fn save_sources(state: &db::Writer, sources: &Sources) -> Result<(), DbError> {
    let rows: Vec<(&'static str, String)> = sources
        .repos
        .iter()
        .map(|r| ("repo", r.full_name()))
        .chain(sources.projects.iter().map(|p| ("project", p.clone())))
        .collect();
    state.call(move |c| {
        let tx = c.transaction()?;
        tx.execute("DELETE FROM source", [])?;
        for (kind, key) in &rows {
            tx.execute(
                "INSERT OR IGNORE INTO source (kind, key) VALUES (?1, ?2)",
                (kind, key),
            )?;
        }
        tx.commit()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::github::FakeGithub;
    use crate::github::fake::scenario::{issue, links, project_item};
    use replica::write_queue::{self, Response};

    const START: Timestamp = Timestamp(1_796_774_400_000); // 2026-12-09 00:00 UTC

    fn deps(github: &Arc<FakeGithub>) -> Deps {
        Deps {
            github: github.clone(),
            clock: Arc::new(FakeClock::at(START)),
        }
    }

    fn pard() -> RepoRef {
        RepoRef::new("kuxyy", "pard")
    }

    #[tokio::test]
    async fn advance_reads_the_chosen_sources_into_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        github.put_issue(issue(1, 0));
        github.put_project_item(project_item("P", 1, "Todo", 0));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();

        let nothing = engine.advance(Attention::Focused).await;
        assert!(nothing.changed.is_empty(), "nothing chosen, nothing read");

        engine
            .set_sources(Sources {
                repos: vec![pard()],
                projects: vec!["P".into()],
            })
            .await
            .unwrap();
        let first = engine.advance(Attention::Focused).await;
        assert_eq!(first.failed, []);
        assert_eq!(first.changed.issues.len(), 1);
        assert_eq!(first.changed.project_items, ["PVTI_P_1"]);
        assert_eq!(first.next_wake, Timestamp(START.0 + 25_000));
    }

    type Reports = Arc<std::sync::Mutex<Vec<Vec<InitialRead>>>>;

    /// Keeps every report the engine makes of the initial read.
    async fn listen(engine: &Engine) -> Reports {
        let reports: Reports = Arc::default();
        let kept = reports.clone();
        engine
            .on_initial_read(Arc::new(move |all: &[InitialRead]| {
                kept.lock().unwrap().push(all.to_vec());
            }))
            .await;
        reports
    }

    fn count(engine: &Engine, sql: &'static str) -> i64 {
        engine
            .storage
            .cache
            .call(move |c| c.query_row(sql, [], |r| r.get(0)))
            .unwrap()
    }

    #[tokio::test]
    async fn the_initial_read_reports_its_progress_page_by_page_until_done() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        for n in 1..=250 {
            github.put_issue(issue(n, 0));
        }
        for n in 1..=150 {
            github.put_project_item(project_item("P", n, "Todo", 0));
        }
        github.put_links(&pard(), links(1, &[2, 3], &[4]));
        let cfg = Config {
            data_dir: dir.path().to_path_buf(),
        };
        let clock = Arc::new(FakeClock::at(START));
        let shared = Deps {
            github: github.clone(),
            clock: clock.clone(),
        };
        let engine = Engine::open(cfg.clone(), shared.clone()).unwrap();
        engine
            .set_sources(Sources {
                repos: vec![pard()],
                projects: vec!["P".into()],
            })
            .await
            .unwrap();
        let reports = listen(&engine).await;

        let advanced = engine.advance(Attention::Focused).await;
        assert_eq!(advanced.failed, []);
        let reports = std::mem::take(&mut *reports.lock().unwrap());

        let what = |r: &[InitialRead]| r.iter().map(|i| i.what.clone()).collect::<Vec<_>>();
        assert_eq!(
            what(&reports[0]),
            [
                "issues of kuxyy/pard",
                "items of Project P",
                "links of kuxyy/pard"
            ]
        );
        assert!(
            reports[0].iter().all(|i| i.phase == InitialPhase::Waiting),
            "nothing was read before"
        );
        let rank = |phase: InitialPhase| match phase {
            InitialPhase::Waiting => 0,
            InitialPhase::Reading => 1,
            InitialPhase::Done => 2,
        };
        for pair in reports.windows(2) {
            for (before, after) in pair[0].iter().zip(&pair[1]) {
                assert!(
                    rank(before.phase) <= rank(after.phase),
                    "{before:?} -> {after:?}"
                );
                assert!(before.pages <= after.pages, "{before:?} -> {after:?}");
                assert!(before.items <= after.items, "{before:?} -> {after:?}");
            }
        }
        assert!(
            reports.iter().any(|r| r[0]
                == InitialRead {
                    what: "issues of kuxyy/pard".into(),
                    phase: InitialPhase::Reading,
                    pages: 1,
                    pages_total: Some(3),
                    items: 100,
                }),
            "the issues' total is known from the first page"
        );
        let last = reports.last().unwrap();
        let ended: Vec<_> = last
            .iter()
            .map(|i| (i.phase, i.pages, i.pages_total, i.items))
            .collect();
        assert_eq!(
            ended,
            [
                (InitialPhase::Done, 3, Some(3), 250),
                (InitialPhase::Done, 2, Some(2), 150),
                (InitialPhase::Done, 3, Some(3), 250),
            ]
        );
        assert_eq!(
            advanced.spent,
            Usage::rest(5).plus(Usage::graphql(3 * github::LINKS_PAGE_POINTS)),
            "progress costs no call"
        );

        // The database matches the scenario.
        assert_eq!(count(&engine, "SELECT count(*) FROM issue"), 250);
        assert_eq!(
            count(
                &engine,
                "SELECT count(DISTINCT number) FROM issue WHERE repo = 'kuxyy/pard'"
            ),
            250
        );
        assert_eq!(
            count(
                &engine,
                "SELECT count(*) FROM project_item WHERE project_id = 'P'"
            ),
            150
        );
        assert_eq!(count(&engine, "SELECT count(*) FROM issue_link"), 3);

        // Done is kept: no more reports, in this run or the next.
        let reports = listen(&engine).await;
        github.put_issue(issue(7, 30));
        clock.advance(60_000);
        let again = engine.advance(Attention::Focused).await;
        assert_eq!(again.changed.issues, ["I_7"]);
        assert!(reports.lock().unwrap().is_empty(), "done in this run");
        drop(engine);
        let reopened = Engine::open(cfg, shared).unwrap();
        let later = listen(&reopened).await;
        reopened.advance(Attention::Focused).await;
        assert!(later.lock().unwrap().is_empty(), "read in full before");
    }

    #[tokio::test]
    async fn a_failed_initial_read_goes_back_to_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        engine
            .set_sources(Sources {
                repos: vec![pard()],
                projects: vec![],
            })
            .await
            .unwrap();
        let reports = listen(&engine).await;
        engine.advance(Attention::Focused).await;
        let last = reports.lock().unwrap().last().cloned().unwrap();
        assert!(
            last.iter()
                .all(|i| i.phase == InitialPhase::Waiting && i.pages == 0),
            "{last:?}"
        );
    }

    #[tokio::test]
    async fn changing_sources_keeps_the_schedule_of_what_stays() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        github.put_issue(issue(1, 0));
        github.put_project_item(project_item("P", 1, "Todo", 0));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        let only_pard = Sources {
            repos: vec![pard()],
            projects: vec![],
        };
        engine.set_sources(only_pard.clone()).await.unwrap();
        engine.advance(Attention::Focused).await;
        let calls = github.calls().len();

        engine
            .set_sources(Sources {
                repos: vec![pard()],
                projects: vec!["P".into()],
            })
            .await
            .unwrap();
        engine.advance(Attention::Focused).await;
        assert_eq!(
            github.calls()[calls..],
            ["list_project_items"],
            "only the new Project is read; the repository is not due yet"
        );
    }

    #[tokio::test]
    async fn available_pages_through_the_repositories_and_counts_the_spend() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        for n in 0..5 {
            github.put_repo(RepoRef::new("octo", &format!("r{n}")));
        }
        github.put_project_item(project_item("P", 1, "Todo", 0));
        github.set_available_page(2);
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();

        let available = engine.available().await.unwrap();
        assert_eq!(available.repos.len(), 5);
        assert_eq!(available.projects.len(), 1, "Projects come once");
        assert_eq!(available.end_cursor, None);
        assert_eq!(engine.spent_last_hour().await, Usage::graphql(3));
    }

    #[tokio::test]
    async fn sources_are_kept_across_runs() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let cfg = Config {
            data_dir: dir.path().to_path_buf(),
        };
        let chosen = Sources {
            repos: vec![pard()],
            projects: vec!["P".into()],
        };
        {
            let engine = Engine::open(cfg.clone(), deps(&github)).unwrap();
            engine.set_sources(chosen.clone()).await.unwrap();
        }
        let engine = Engine::open(cfg, deps(&github)).unwrap();
        assert_eq!(engine.sources().unwrap(), chosen);
    }

    #[test]
    fn priority_icons_start_as_lines_and_are_kept_across_runs() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let cfg = Config {
            data_dir: dir.path().to_path_buf(),
        };
        {
            let engine = Engine::open(cfg.clone(), deps(&github)).unwrap();
            assert_eq!(engine.priority_icons().unwrap(), PriorityIcons::Lines);
            engine.set_priority_icons(PriorityIcons::Bars).unwrap();
        }
        let engine = Engine::open(cfg, deps(&github)).unwrap();
        assert_eq!(engine.priority_icons().unwrap(), PriorityIcons::Bars);
        engine.set_priority_icons(PriorityIcons::Lines).unwrap();
        assert_eq!(engine.priority_icons().unwrap(), PriorityIcons::Lines);
    }

    #[test]
    fn an_unknown_priority_icons_value_falls_back_to_lines() {
        assert_eq!(PriorityIcons::parse("bars"), PriorityIcons::Bars);
        assert_eq!(PriorityIcons::parse("dots"), PriorityIcons::Lines);
    }

    #[tokio::test]
    async fn a_failed_read_says_what_and_why() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        engine
            .set_sources(Sources {
                repos: vec![pard()],
                projects: vec![],
            })
            .await
            .unwrap();
        let advanced = engine.advance(Attention::Focused).await;
        assert_eq!(
            advanced.failed.len(),
            2,
            "issues and links of an unknown repository"
        );
        assert_eq!(advanced.failed[0].what, "issues of kuxyy/pard");
        assert_eq!(
            advanced.failed[0].cause,
            FailureCause::Github(GithubError::NotFound("kuxyy/pard".into()))
        );
    }

    #[tokio::test]
    async fn a_second_advance_while_one_runs_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        github.put_issue(issue(1, 0));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        engine
            .set_sources(Sources {
                repos: vec![pard()],
                projects: vec![],
            })
            .await
            .unwrap();
        let held = engine.scheduler.lock().await;
        let busy = engine.advance(Attention::Focused).await;
        drop(held);
        assert!(busy.changed.is_empty());
        assert_eq!(busy.next_wake, Timestamp(START.0 + BUSY_RETRY_MS));
        assert_eq!(github.calls().len(), 0, "nothing was read");
    }

    /// `kuxyy/pard` with issues 1 to 3 (1 has sub-issue 2 and is blocked by 3, 2 is closed and
    /// labeled), and Project P with items for issues 1 and 2.
    fn workspace(github: &FakeGithub) {
        github.put_issue(issue(1, 0));
        let mut two = issue(2, 1);
        two.state = model::IssueState::Closed;
        two.labels = vec!["bug".into(), "ui".into()];
        two.body = "Steps to reproduce".into();
        github.put_issue(two);
        github.put_issue(issue(3, 2));
        github.put_links(&pard(), links(1, &[2], &[3]));
        github.put_project_item(project_item("P", 1, "Todo", 0));
        github.put_project_item(project_item("P", 2, "Done", 0));
    }

    fn chosen() -> Sources {
        Sources {
            repos: vec![pard()],
            projects: vec!["P".into()],
        }
    }

    fn ids(issues: &[Issue]) -> Vec<&str> {
        issues.iter().map(|i| i.node_id.as_str()).collect()
    }

    #[tokio::test]
    async fn the_snapshot_holds_the_chosen_sources_as_read() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        workspace(&github);
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        assert_eq!(
            engine.snapshot().unwrap(),
            Snapshot::default(),
            "nothing read"
        );

        engine.set_sources(chosen()).await.unwrap();
        assert_eq!(engine.advance(Attention::Focused).await.failed, []);
        let snapshot = engine.snapshot().unwrap();

        assert_eq!(ids(&snapshot.issues), ["I_1", "I_2", "I_3"]);
        assert_eq!(
            snapshot.issues[1],
            Issue {
                node_id: "I_2".into(),
                repo: pard(),
                number: 2,
                title: "Issue 2".into(),
                body: "Steps to reproduce".into(),
                state: model::IssueState::Closed,
                labels: vec!["bug".into(), "ui".into()],
                updated_at: "2026-12-09T00:01:00Z".into(),
                sub_issues: vec![],
                blocked_by: vec![],
            }
        );
        assert_eq!(snapshot.issues[0].sub_issues, ["I_2"]);
        assert_eq!(snapshot.issues[0].blocked_by, ["I_3"]);
        assert_eq!(
            snapshot.project_items,
            [
                project_item("P", 1, "Todo", 0),
                project_item("P", 2, "Done", 0)
            ]
            .map(|r| ProjectItem {
                node_id: r.node_id,
                project_id: r.project_id,
                content_id: r.content_id,
                fields: r.fields,
                updated_at: r.updated_at,
            })
        );

        // A source no longer chosen leaves the snapshot and every fetch, though its rows stay.
        engine
            .set_sources(Sources {
                repos: vec![],
                projects: vec!["P".into()],
            })
            .await
            .unwrap();
        let narrowed = engine.snapshot().unwrap();
        assert_eq!(narrowed.issues, []);
        assert_eq!(narrowed.project_items.len(), 2);
        assert_eq!(
            engine.fetch(Entity::Issues, &["I_1".into()]).unwrap(),
            Snapshot::default()
        );
    }

    #[tokio::test]
    async fn changed_names_exactly_what_moved_and_fetch_returns_it_as_it_is_now() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        workspace(&github);
        let clock = Arc::new(FakeClock::at(START));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            Deps {
                github: github.clone(),
                clock: clock.clone(),
            },
        )
        .unwrap();
        engine.set_sources(chosen()).await.unwrap();
        engine.advance(Attention::Focused).await;

        // Someone renames issue 2 on GitHub.
        let mut renamed = issue(2, 30);
        renamed.title = "Renamed".into();
        github.put_issue(renamed);
        clock.advance(60_000);
        let advanced = engine.advance(Attention::Focused).await;
        let named: Vec<(Entity, Vec<String>)> = advanced
            .changed
            .by_entity()
            .map(|(e, ids)| (e, ids.to_vec()))
            .collect();
        assert_eq!(named, [(Entity::Issues, vec!["I_2".to_string()])]);
        let fetched = engine.fetch(Entity::Issues, &named[0].1).unwrap();
        assert_eq!(ids(&fetched.issues), ["I_2"]);
        assert_eq!(fetched.issues[0].title, "Renamed");
        assert_eq!(fetched.project_items, [], "only what was asked");

        // Then moves its item and links issue 3 under issue 1, past the links' interval.
        github.put_project_item(project_item("P", 2, "In progress", 40));
        github.put_links(&pard(), links(1, &[2, 3], &[]));
        clock.advance(11 * 60_000);
        let advanced = engine.advance(Attention::Focused).await;
        let named: Vec<(Entity, Vec<String>)> = advanced
            .changed
            .by_entity()
            .map(|(e, ids)| (e, ids.to_vec()))
            .collect();
        assert_eq!(
            named,
            [
                (Entity::ProjectItems, vec!["PVTI_P_2".to_string()]),
                (Entity::Links, vec!["I_1".to_string()])
            ]
        );
        let item = engine.fetch(Entity::ProjectItems, &named[0].1).unwrap();
        assert_eq!(item.issues, []);
        assert_eq!(item.project_items.len(), 1);
        assert_eq!(item.project_items[0].fields["Status"], "In progress");
        let linked = engine.fetch(Entity::Links, &named[1].1).unwrap();
        assert_eq!(ids(&linked.issues), ["I_1"]);
        assert_eq!(linked.issues[0].sub_issues, ["I_2", "I_3"]);
        assert_eq!(linked.issues[0].blocked_by, Vec::<String>::new());

        // An id the cache does not have is left out.
        assert_eq!(
            engine.fetch(Entity::Issues, &["I_404".into()]).unwrap(),
            Snapshot::default()
        );
    }

    /// ADR-0006: the initial load must fit in 1 s with 2,000 issues. Prints the time; run with
    /// `cargo test -p engine --release snapshot_of_2000 -- --nocapture` for the real number.
    #[tokio::test]
    async fn the_snapshot_of_2000_issues_reads_well_under_a_second() {
        let dir = tempfile::tempdir().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();
        engine.set_sources(chosen()).await.unwrap();
        let body =
            "A paragraph of an issue body, about eighty characters long, repeated. ".repeat(14);
        let issues = (1..=2_000)
            .map(|n| {
                let mut i = issue(n, 0);
                i.body.clone_from(&body);
                i.labels = vec!["bug".into(), "agent".into()];
                i
            })
            .collect();
        replica::apply_issues(&engine.storage.cache, issues).unwrap();
        let items = (1..=2_000)
            .map(|n| {
                let mut item = project_item("P", n, "In progress", 0);
                item.fields.insert("Priority".into(), "P1".into());
                item
            })
            .collect();
        replica::apply_project_items(&engine.storage.cache, items).unwrap();
        let links = (1..=500)
            .map(|n| links(n, &[n + 500], &[n + 1_000]))
            .collect();
        replica::apply_links(&engine.storage.cache, links).unwrap();

        #[expect(
            clippy::disallowed_methods,
            reason = "measures real elapsed time; the engine's Clock is simulated"
        )]
        let started = std::time::Instant::now();
        let snapshot = engine.snapshot().unwrap();
        let elapsed = started.elapsed();
        assert_eq!(snapshot.issues.len(), 2_000);
        assert_eq!(snapshot.project_items.len(), 2_000);
        assert_eq!(snapshot.issues[0].sub_issues, ["I_501"]);
        println!("snapshot of 2,000 issues and 2,000 items: {elapsed:?}");
        assert!(elapsed.as_millis() < 1_000, "{elapsed:?}");
    }

    #[test]
    fn open_finishes_a_confirmation_left_halfway() {
        let dir = tempfile::tempdir().unwrap();
        {
            let storage = db::Storage::open(dir.path()).unwrap();
            let id = write_queue::enqueue(&storage.state, "set title".into()).unwrap();
            write_queue::take_next(&storage.state).unwrap();
            let response: Response = crate::github::fake::scenario::issue(1, 0);
            write_queue::mark_confirmed(&storage.state, id, response).unwrap();
        }

        let github = Arc::new(FakeGithub::signed_in("octo"));
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            deps(&github),
        )
        .unwrap();

        let left: i64 = engine
            .storage
            .state
            .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(left, 0);
    }
}
