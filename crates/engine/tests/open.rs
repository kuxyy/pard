use std::sync::Arc;

use engine::clock::SystemClock;
use engine::github::FakeGithub;
use engine::{Config, Deps, Engine};

fn deps() -> Deps {
    Deps {
        github: Arc::new(FakeGithub::signed_in("octo")),
        clock: Arc::new(SystemClock),
    }
}

#[test]
fn open_creates_both_files_and_opens_again() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("account");

    let engine = Engine::open(
        Config {
            data_dir: data_dir.clone(),
        },
        deps(),
    )
    .unwrap();
    drop(engine);

    assert!(data_dir.join("cache.db").exists());
    assert!(data_dir.join("state.db").exists());
    Engine::open(Config { data_dir }, deps()).unwrap();
}
