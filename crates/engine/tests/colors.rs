//! The color of a pard project and of a saved view, through the facade: kept, migrated and synced.
//! An integration test, not a unit one: it is its own small crate, so it builds in little memory.
#![allow(clippy::unwrap_used, reason = "integration test")]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use engine::clock::{FakeClock, Timestamp};
use engine::color_name::ColorName;
use engine::github::FakeGithub;
use engine::icon_name::IconName;
use engine::ids::IdGenerator;
use engine::model::RepoRef;
use engine::pard_projects::{PardProject, PardProjectDraft, ProjectSource};
use engine::saved_views::{SavedViewDraft, ViewFilters, ViewLayout};
use engine::{Attention, Changed, Config, Deps, Engine, Sources, SyncTarget};

const START: Timestamp = Timestamp(1_796_774_400_000);
/// A little over a minute: every reader is due.
const MINUTE: i64 = 61_000;
const FILE: &str = "projects.json";

struct Ids(&'static str, AtomicU64);

impl IdGenerator for Ids {
    fn next(&self) -> String {
        format!("{}{}", self.0, self.1.fetch_add(1, Ordering::SeqCst))
    }
}

struct Computer {
    dir: tempfile::TempDir,
    clock: Arc<FakeClock>,
    engine: Engine,
}

fn open(dir: &Path, github: &Arc<FakeGithub>, clock: &Arc<FakeClock>, ids: &'static str) -> Engine {
    Engine::open(
        Config {
            data_dir: dir.to_path_buf(),
        },
        Deps {
            github: github.clone(),
            clock: clock.clone(),
        },
    )
    .unwrap()
    .with_ids(Arc::new(Ids(ids, AtomicU64::new(0))))
}

impl Computer {
    async fn new(github: &Arc<FakeGithub>, ids: &'static str) -> Computer {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(FakeClock::at(START));
        let engine = open(dir.path(), github, &clock, ids);
        engine
            .set_sources(Sources {
                repos: vec![RepoRef::new("acme", "api")],
            })
            .await
            .unwrap();
        Computer { dir, clock, engine }
    }

    fn projects(&self) -> Vec<PardProject> {
        self.engine.snapshot().unwrap().pard_projects
    }

    fn color(&self) -> Option<String> {
        self.projects()[0]
            .color
            .as_ref()
            .map(|c| c.as_str().to_string())
    }

    /// One column of the only project, as stored.
    fn stored<T: rusqlite::types::FromSql>(&self, column: &str) -> T {
        self.state()
            .query_row(&format!("SELECT {column} FROM pard_project"), [], |r| {
                r.get(0)
            })
            .unwrap()
    }

    fn state(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.path().join("state.db")).unwrap()
    }

    async fn minutes(&self, n: i64) {
        for _ in 0..n {
            self.clock.advance(MINUTE);
            self.engine.advance(Attention::Focused).await;
        }
    }
}

fn project(id: Option<&str>, color: Option<&str>) -> PardProjectDraft {
    PardProjectDraft {
        id: id.map(str::to_string),
        name: "Core".to_string(),
        icon: IconName::project("rocket"),
        color: color.map(|c| ColorName::new(c).unwrap()),
        sources: vec![ProjectSource {
            repo: RepoRef::new("acme", "api"),
            label: None,
        }],
    }
}

fn view(id: Option<&str>, color: Option<&str>) -> SavedViewDraft {
    SavedViewDraft {
        id: id.map(str::to_string),
        name: "Urgent".to_string(),
        icon: IconName::view("bug"),
        color: color.map(|c| ColorName::new(c).unwrap()),
        project_id: None,
        pinned: true,
        layout: ViewLayout::List,
        filters: ViewFilters::default(),
    }
}

fn github() -> Arc<FakeGithub> {
    Arc::new(FakeGithub::signed_in("octo"))
}

#[test]
fn a_color_is_a_plain_name() {
    for name in ["red", "teal", "dark-blue"] {
        assert_eq!(ColorName::new(name).unwrap().as_str(), name);
    }
    let long = "a".repeat(200);
    for bad in [
        "",
        "Red",
        "#ff0000",
        "red hot",
        "-red",
        "red-",
        "a--b",
        "var(--x)",
        long.as_str(),
    ] {
        assert_eq!(ColorName::new(bad), None, "{bad:?}");
    }
}

#[tokio::test]
async fn a_project_keeps_its_color_over_a_restart_and_can_go_back_to_none() {
    let github = github();
    let mut c = Computer::new(&github, "a").await;
    let id = c
        .engine
        .save_pard_project(project(None, Some("blue")))
        .unwrap()
        .id;
    c.engine = open(c.dir.path(), &github, &c.clock, "b");
    assert_eq!(c.color().as_deref(), Some("blue"));
    c.engine
        .save_pard_project(project(Some(&id), None))
        .unwrap();
    assert_eq!(c.color(), None);
    assert_eq!(c.stored::<Option<String>>("color"), None);
}

#[tokio::test]
async fn a_new_color_alone_is_a_change_and_the_same_color_again_is_not() {
    let c = Computer::new(&github(), "a").await;
    let id = c.engine.save_pard_project(project(None, None)).unwrap().id;
    let first: i64 = c.stored("updated_at");

    c.clock.advance(1_000);
    let saved = c
        .engine
        .save_pard_project(project(Some(&id), Some("blue")))
        .unwrap();
    assert_ne!(saved.changed, Changed::default(), "the screen is told");
    let second: i64 = c.stored("updated_at");
    assert!(second > first, "the other computers take it as newer");

    c.clock.advance(1_000);
    let again = c
        .engine
        .save_pard_project(project(Some(&id), Some("blue")))
        .unwrap();
    assert_eq!(again.changed, Changed::default());
    assert_eq!(c.stored::<i64>("updated_at"), second);
}

#[tokio::test]
async fn a_view_keeps_its_color_changes_it_and_loses_it() {
    let c = Computer::new(&github(), "a").await;
    let shown = || {
        let views = c.engine.snapshot().unwrap().saved_views;
        views[0]
            .color
            .as_ref()
            .map(|color| color.as_str().to_string())
    };
    let id = c
        .engine
        .save_saved_view(view(None, Some("purple")))
        .unwrap()
        .id;
    assert_eq!(shown().as_deref(), Some("purple"));
    c.engine
        .save_saved_view(view(Some(&id), Some("teal")))
        .unwrap();
    assert_eq!(
        shown().as_deref(),
        Some("teal"),
        "a new color alone is a change"
    );
    c.engine.save_saved_view(view(Some(&id), None)).unwrap();
    assert_eq!(shown(), None);
}

/// A newer pard may offer more colors: the name stays, and what is not a name reads as none.
#[tokio::test]
async fn a_stored_color_this_build_does_not_offer_is_kept_and_nonsense_is_none() {
    let c = Computer::new(&github(), "a").await;
    c.engine.save_pard_project(project(None, None)).unwrap();
    for (stored, read) in [
        ("turquoise", Some("turquoise")),
        ("#ff0000", None),
        ("", None),
        ("Red Hot", None),
    ] {
        c.state()
            .execute("UPDATE pard_project SET color = ?1", [stored])
            .unwrap();
        assert_eq!(c.color().as_deref(), read, "{stored:?}");
    }
}

/// `state.db` as the version before colors left it: no `color` column, one migration behind.
#[tokio::test]
async fn projects_and_views_saved_before_colors_open_with_none_and_keep_the_rest() {
    let github = github();
    let mut c = Computer::new(&github, "a").await;
    c.engine.save_pard_project(project(None, None)).unwrap();
    c.engine.save_saved_view(view(None, None)).unwrap();
    // The old engine must let go of the file first.
    let elsewhere = tempfile::tempdir().unwrap();
    c.engine = open(elsewhere.path(), &github, &c.clock, "x");
    let state = c.state();
    let version: i64 = state
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    state
        .execute_batch(&format!(
            "ALTER TABLE pard_project DROP COLUMN color;
             ALTER TABLE saved_view DROP COLUMN color;
             PRAGMA user_version = {};",
            version - 1
        ))
        .unwrap();
    drop(state);

    c.engine = open(c.dir.path(), &github, &c.clock, "b");
    let snapshot = c.engine.snapshot().unwrap();
    let kept = &snapshot.pard_projects[0];
    assert_eq!((kept.name.as_str(), kept.icon.as_str()), ("Core", "rocket"));
    assert_eq!(kept.color, None);
    let kept = &snapshot.saved_views[0];
    assert_eq!(
        (kept.name.as_str(), kept.icon.as_str(), kept.pinned),
        ("Urgent", "bug", true)
    );
    assert_eq!(kept.color, None);
}

#[tokio::test]
async fn a_color_reaches_the_other_computer_and_so_does_taking_it_off() {
    let github = github();
    let data = RepoRef::new("octo", "pard-data");
    let a = Computer::new(&github, "a").await;
    let b = Computer::new(&github, "b").await;
    a.engine
        .enable_project_sync(SyncTarget::Create)
        .await
        .unwrap();
    b.engine
        .enable_project_sync(SyncTarget::Existing(data.clone()))
        .await
        .unwrap();
    let file = || github.repo_file(&data, FILE).unwrap_or_default();

    let id = a.engine.save_pard_project(project(None, None)).unwrap().id;
    a.minutes(3).await;
    assert!(file().contains("\"Core\""), "{}", file());
    assert!(
        !file().contains("color"),
        "a file with no color is what it was before colors"
    );

    a.engine
        .save_pard_project(project(Some(&id), Some("green")))
        .unwrap();
    a.minutes(3).await;
    b.minutes(8).await;
    let text = file();
    let (icon, color, sources) = (
        text.find("\"icon\""),
        text.find("\"color\": \"green\""),
        text.find("\"sources\""),
    );
    assert!(color.is_some() && icon < color && color < sources, "{text}");
    assert_eq!(b.color().as_deref(), Some("green"));

    b.engine
        .save_pard_project(project(Some(&id), None))
        .unwrap();
    b.minutes(3).await;
    a.minutes(10).await;
    assert_eq!(a.color(), None);
    assert!(!file().contains("color"));
}
