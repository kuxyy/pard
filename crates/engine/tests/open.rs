use engine::{Config, Engine};

#[test]
fn open_creates_both_files_and_opens_again() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("account");

    let engine = Engine::open(Config {
        data_dir: data_dir.clone(),
    })
    .unwrap();
    drop(engine);

    assert!(data_dir.join("cache.db").exists());
    assert!(data_dir.join("state.db").exists());
    Engine::open(Config { data_dir }).unwrap();
}
