//! Proof against the real GitHub, read-only: what copying planning from the test Project
//! "teste marco 0" would do (ADR-0012, point 6).
//!
//! The engine reads `kuxyy/pard` into a fresh data directory, lists the account's Projects, reads
//! the test one and plans the copy. The plan is printed and never applied: nothing is written to
//! GitHub. Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: PARD_TOKEN=<a token with the repo, read:org and read:project scopes> \
//!      cargo run -p engine --example copy_preview

use std::sync::{Arc, Mutex};
use std::time::Duration;

use engine::clock::{Clock, SystemClock};
use engine::github::CopyableProjects;
use engine::github::real::RealGithub;
use engine::model::RepoRef;
use engine::planning_copy::Choices;
use engine::{Attention, Config, Deps, Engine, InitialPhase, InitialRead, Sources};

const PROJECT_TITLE: &str = "teste marco 0";
/// The initial read of a small repository takes a few `advance` calls; this is a safety stop.
const MAX_ADVANCES: usize = 50;

type Error = Box<dyn std::error::Error>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let token = std::env::var("PARD_TOKEN").map_err(|_| "set PARD_TOKEN")?;
    let dir = tempfile::tempdir()?;
    let engine = Engine::open(
        Config {
            data_dir: dir.path().to_path_buf(),
        },
        Deps {
            github: Arc::new(RealGithub::new(token)),
            clock: Arc::new(SystemClock),
        },
    )?;
    engine
        .set_sources(Sources {
            repos: vec![RepoRef::new("kuxyy", "pard")],
            ..Sources::default()
        })
        .await?;
    read_everything(&engine).await?;

    let CopyableProjects::Found(projects) = engine.copyable_projects().await? else {
        return Err("the token needs the read:project scope".into());
    };
    for project in &projects {
        println!("offered: {:?} of {}", project.title, project.owner);
    }
    let project = projects
        .iter()
        .find(|p| p.title == PROJECT_TITLE)
        .ok_or("the test Project is not offered")?;

    let plan = engine
        .preview_planning_copy(&project.id, &Choices::default(), true)
        .await?;
    println!("{plan:#?}");
    println!(
        "spent in the last hour: {:?}",
        engine.spent_last_hour().await
    );
    Ok(())
}

/// Runs the engine until the initial read of the repository is done and its planning
/// definitions are there.
async fn read_everything(engine: &Engine) -> Result<(), Error> {
    let latest: Arc<Mutex<Vec<InitialRead>>> = Arc::default();
    let kept = latest.clone();
    engine
        .on_initial_read(Arc::new(move |all: &[InitialRead]| {
            if let Ok(mut latest) = kept.lock() {
                *latest = all.to_vec();
            }
        }))
        .await;
    for _ in 0..MAX_ADVANCES {
        let advanced = engine.advance(Attention::Focused).await;
        for failure in &advanced.failed {
            println!("failed: {} ({:?})", failure.what, failure.cause);
        }
        let reads = latest.lock().map(|l| l.clone()).unwrap_or_default();
        let done = !reads.is_empty() && reads.iter().all(|r| r.phase == InitialPhase::Done);
        let snapshot = engine.snapshot()?;
        if done && !snapshot.planning.is_empty() {
            println!("{} issues read", snapshot.issues.len());
            return Ok(());
        }
        let wait = (advanced.next_wake.0 - SystemClock.now().0).clamp(0, 60_000);
        tokio::time::sleep(Duration::from_millis(u64::try_from(wait)?)).await;
    }
    Err("the initial read did not finish".into())
}
