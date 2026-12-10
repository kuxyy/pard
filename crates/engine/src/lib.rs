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
pub use replica::Changed;
pub use sync::Attention;

use clock::{Clock, Timestamp};
use github::{Github, GithubError, Usage};
use model::RepoRef;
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

/// While another `advance` runs, a second call returns at once and asks to be called this much
/// later.
const BUSY_RETRY_MS: i64 = 1_000;

/// The engine facade (ADR-0008). `snapshot`, `fetch`, `execute` and `subscribe` arrive with the
/// features that need them; until then the app turns `Advanced::changed` into events itself.
pub struct Engine {
    storage: db::Storage,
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
        let scheduler = Scheduler::new(deps.github, deps.clock.clone(), sources.scopes());
        Ok(Engine {
            storage,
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
    use crate::github::fake::scenario::{issue, project_item};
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
