//! Pard projects through the facade, with a fake clock and sequential ids (ADR-0013).

use std::sync::Arc;

use super::{PardProject, PardProjectDraft, PardProjectError, ProjectSource, Saved};
use crate::clock::{FakeClock, Timestamp};
use crate::github::FakeGithub;
use crate::icon_name::IconName;
use crate::ids::SequentialIds;
use crate::model::RepoRef;
use crate::{Changed, Config, Deps, Engine, Entity, Sources};

const START: Timestamp = Timestamp(1_796_774_400_000);

struct World {
    dir: tempfile::TempDir,
    clock: Arc<FakeClock>,
    engine: Engine,
}

fn open_in(dir: &std::path::Path, clock: &Arc<FakeClock>) -> Engine {
    Engine::open(
        Config {
            data_dir: dir.to_path_buf(),
        },
        Deps {
            github: Arc::new(FakeGithub::signed_in("octo")),
            clock: clock.clone(),
        },
    )
    .unwrap()
    .with_ids(Arc::new(SequentialIds::new()))
}

fn repo(full: &str) -> RepoRef {
    let (owner, name) = full.split_once('/').unwrap();
    RepoRef::new(owner, name)
}

async fn choose(engine: &Engine, repos: &[&str]) {
    engine
        .set_sources(Sources {
            repos: repos.iter().map(|r| repo(r)).collect(),
        })
        .await
        .unwrap();
}

/// A world where `acme/api`, `acme/web` and `acme/docs` are chosen.
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_in(dir.path(), &clock);
    choose(&engine, &["acme/api", "acme/web", "acme/docs"]).await;
    World { dir, clock, engine }
}

fn whole(full: &str) -> ProjectSource {
    ProjectSource {
        repo: repo(full),
        label: None,
    }
}

fn labeled(full: &str, label: &str) -> ProjectSource {
    ProjectSource {
        repo: repo(full),
        label: Some(label.to_string()),
    }
}

fn draft(name: &str, sources: Vec<ProjectSource>) -> PardProjectDraft {
    PardProjectDraft {
        id: None,
        name: name.to_string(),
        icon: IconName::project("box"),
        color: None,
        sources,
    }
}

fn edit(id: &str, name: &str, sources: Vec<ProjectSource>) -> PardProjectDraft {
    PardProjectDraft {
        id: Some(id.to_string()),
        ..draft(name, sources)
    }
}

fn create(engine: &Engine, name: &str) -> String {
    engine
        .save_pard_project(draft(name, vec![whole("acme/api")]))
        .unwrap()
        .id
}

fn projects(engine: &Engine) -> Vec<PardProject> {
    engine.snapshot().unwrap().pard_projects
}

fn names(engine: &Engine) -> Vec<String> {
    projects(engine).into_iter().map(|p| p.name).collect()
}

fn ids(engine: &Engine) -> Vec<String> {
    projects(engine).into_iter().map(|p| p.id).collect()
}

/// `(id, name, updated_at, deleted_at)` of every row, tombstones included, oldest first.
fn rows(engine: &Engine) -> Vec<(String, String, i64, Option<i64>)> {
    engine
        .storage
        .state
        .call(|c| {
            let mut s = c.prepare(
                "SELECT id, name, updated_at, deleted_at FROM pard_project ORDER BY position, id",
            )?;
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect()
        })
        .unwrap()
}

fn order_updated_at(engine: &Engine) -> Option<i64> {
    engine
        .storage
        .state
        .call(|c| {
            use rusqlite::OptionalExtension;
            c.query_row("SELECT updated_at FROM pard_project_order", [], |r| {
                r.get(0)
            })
            .optional()
        })
        .unwrap()
}

fn refused(result: Result<Saved, PardProjectError>) -> PardProjectError {
    result.expect_err("the rule should have refused it")
}

// ---- name ----

#[tokio::test]
async fn the_name_is_trimmed() {
    let w = world().await;
    create(&w.engine, "  Backend  ");
    assert_eq!(names(&w.engine), ["Backend"]);
}

#[tokio::test]
async fn a_blank_name_is_refused_and_nothing_is_stored() {
    let w = world().await;
    for name in ["", "   \t "] {
        let err = refused(
            w.engine
                .save_pard_project(draft(name, vec![whole("acme/api")])),
        );
        assert!(matches!(err, PardProjectError::NameEmpty), "{err:?}");
        assert_eq!(err.code(), "name-empty");
        assert_eq!(err.to_string(), "A project needs a name.");
    }
    assert_eq!(rows(&w.engine), []);
    assert_eq!(order_updated_at(&w.engine), None);
}

#[tokio::test]
async fn a_name_of_eighty_characters_fits_and_eighty_one_do_not() {
    let w = world().await;
    // Two bytes each: the limit counts characters, not bytes.
    let fits = "é".repeat(80);
    let id = w
        .engine
        .save_pard_project(draft(&fits, vec![whole("acme/api")]))
        .unwrap()
        .id;
    assert_eq!(names(&w.engine), std::slice::from_ref(&fits));

    let too_long = "é".repeat(81);
    let err = refused(
        w.engine
            .save_pard_project(draft(&too_long, vec![whole("acme/api")])),
    );
    assert!(matches!(err, PardProjectError::NameTooLong), "{err:?}");
    assert_eq!(err.code(), "name-too-long");
    assert_eq!(
        err.to_string(),
        "A project name can have at most 80 characters."
    );
    let err = refused(
        w.engine
            .save_pard_project(edit(&id, &too_long, vec![whole("acme/api")])),
    );
    assert!(matches!(err, PardProjectError::NameTooLong), "{err:?}");
    assert_eq!(names(&w.engine), [fits]);
}

#[tokio::test]
async fn the_length_limit_counts_the_trimmed_name() {
    let w = world().await;
    let padded = format!("  {}  ", "a".repeat(80));
    create(&w.engine, &padded);
    assert_eq!(names(&w.engine), ["a".repeat(80)]);
}

#[tokio::test]
async fn two_projects_cannot_share_a_name_ignoring_case() {
    let w = world().await;
    let first = create(&w.engine, "Backend");
    let second = create(&w.engine, "Web");

    let err = refused(
        w.engine
            .save_pard_project(draft("  bACKend ", vec![whole("acme/api")])),
    );
    assert!(
        matches!(&err, PardProjectError::NameTaken(n) if n == "bACKend"),
        "{err:?}"
    );
    assert_eq!(err.code(), "name-taken");
    assert_eq!(
        err.to_string(),
        "There is already a project named \u{201c}bACKend\u{201d}."
    );

    // Renaming another project onto it is refused too.
    let err = refused(w.engine.save_pard_project(edit(
        &second,
        "BACKEND",
        vec![whole("acme/web")],
    )));
    assert!(matches!(err, PardProjectError::NameTaken(_)), "{err:?}");
    assert_eq!(names(&w.engine), ["Backend", "Web"]);

    // A project can change the case of its own name.
    w.engine
        .save_pard_project(edit(&first, "BACKEND", vec![whole("acme/api")]))
        .unwrap();
    assert_eq!(names(&w.engine), ["BACKEND", "Web"]);
}

// ---- sources ----

#[tokio::test]
async fn a_project_needs_at_least_one_source() {
    let w = world().await;
    let err = refused(w.engine.save_pard_project(draft("Backend", vec![])));
    assert!(matches!(err, PardProjectError::NoSource), "{err:?}");
    assert_eq!(err.code(), "no-source");
    assert_eq!(
        err.to_string(),
        "Choose at least one repository for the project."
    );
    assert_eq!(rows(&w.engine), []);

    let id = create(&w.engine, "Backend");
    let err = refused(w.engine.save_pard_project(edit(&id, "Backend", vec![])));
    assert!(matches!(err, PardProjectError::NoSource), "{err:?}");
    assert_eq!(projects(&w.engine)[0].sources, [whole("acme/api")]);
}

#[tokio::test]
async fn a_new_source_must_be_from_a_chosen_repository() {
    let w = world().await;
    let err = refused(w.engine.save_pard_project(draft(
        "Backend",
        vec![whole("acme/api"), whole("acme/other")],
    )));
    assert!(
        matches!(&err, PardProjectError::SourceNotChosen(r) if r == "acme/other"),
        "{err:?}"
    );
    assert_eq!(err.code(), "source-not-chosen");
    assert_eq!(
        err.to_string(),
        "acme/other is not one of your chosen repositories. Choose it in Sources first."
    );
    assert_eq!(rows(&w.engine), []);

    // Repositories compare ignoring case.
    w.engine
        .save_pard_project(draft("Backend", vec![whole("ACME/Api")]))
        .unwrap();
    assert_eq!(projects(&w.engine)[0].sources, [whole("ACME/Api")]);
}

#[tokio::test]
async fn a_saved_source_stays_valid_after_its_repository_is_unchosen() {
    let w = world().await;
    let id = w
        .engine
        .save_pard_project(draft(
            "Backend",
            vec![whole("acme/api"), labeled("acme/web", "bug")],
        ))
        .unwrap()
        .id;
    choose(&w.engine, &["acme/docs"]).await;

    // Edits that keep it are accepted: a rename, an icon, a new label of the same repository.
    let mut kept = edit(
        &id,
        "Back",
        vec![whole("acme/api"), labeled("acme/web", "bug")],
    );
    kept.icon = IconName::project("rocket");
    w.engine.save_pard_project(kept).unwrap();
    w.engine
        .save_pard_project(edit(
            &id,
            "Back",
            vec![
                whole("acme/api"),
                labeled("acme/web", "bug"),
                labeled("ACME/web", "ui"),
            ],
        ))
        .unwrap();
    assert_eq!(projects(&w.engine)[0].sources.len(), 3);

    // A repository that was never chosen and is not saved is still refused.
    let err = refused(w.engine.save_pard_project(edit(
        &id,
        "Back",
        vec![whole("acme/api"), whole("acme/nope")],
    )));
    assert!(
        matches!(err, PardProjectError::SourceNotChosen(_)),
        "{err:?}"
    );
    assert_eq!(projects(&w.engine)[0].sources.len(), 3);

    // A chosen one is accepted.
    w.engine
        .save_pard_project(edit(&id, "Back", vec![whole("acme/docs")]))
        .unwrap();
    assert_eq!(projects(&w.engine)[0].sources, [whole("acme/docs")]);

    // Once it left the project, an unchosen repository is not saved anymore.
    let err = refused(
        w.engine
            .save_pard_project(edit(&id, "Back", vec![whole("acme/api")])),
    );
    assert!(
        matches!(err, PardProjectError::SourceNotChosen(_)),
        "{err:?}"
    );
}

#[tokio::test]
async fn duplicate_sources_are_merged_ignoring_case() {
    let w = world().await;
    w.engine
        .save_pard_project(draft(
            "Backend",
            vec![
                labeled("acme/api", "Bug"),
                whole("acme/web"),
                labeled("ACME/API", "bug"),
                whole("Acme/Web"),
            ],
        ))
        .unwrap();
    assert_eq!(
        projects(&w.engine)[0].sources,
        [labeled("acme/api", "Bug"), whole("acme/web")]
    );
}

#[tokio::test]
async fn a_whole_repository_swallows_the_labels_of_that_repository() {
    let w = world().await;
    w.engine
        .save_pard_project(draft(
            "Backend",
            vec![
                labeled("acme/api", "bug"),
                labeled("acme/web", "ui"),
                labeled("acme/api", "ux"),
                whole("ACME/api"),
            ],
        ))
        .unwrap();
    assert_eq!(
        projects(&w.engine)[0].sources,
        [whole("ACME/api"), labeled("acme/web", "ui")]
    );

    // Whole first, labels after: the labels are the ones swallowed.
    w.engine
        .save_pard_project(draft(
            "Web",
            vec![whole("acme/web"), labeled("acme/web", "ui")],
        ))
        .unwrap();
    assert_eq!(projects(&w.engine)[1].sources, [whole("acme/web")]);
}

#[tokio::test]
async fn a_blank_label_means_the_whole_repository() {
    let w = world().await;
    w.engine
        .save_pard_project(draft(
            "Backend",
            vec![labeled("acme/api", "  "), labeled("acme/web", " ui ")],
        ))
        .unwrap();
    assert_eq!(
        projects(&w.engine)[0].sources,
        [whole("acme/api"), labeled("acme/web", "ui")]
    );
}

// ---- save: create, replace, no-op ----

#[tokio::test]
async fn saving_without_an_id_creates_and_with_one_replaces() {
    let w = world().await;
    let created = w
        .engine
        .save_pard_project(PardProjectDraft {
            icon: IconName::project("bug"),
            ..draft("Backend", vec![whole("acme/api")])
        })
        .unwrap();
    assert_eq!(created.id, "pp_1");
    assert_eq!(
        created.changed,
        Changed {
            pard_projects: vec!["pp_1".into()],
            ..Changed::default()
        }
    );

    let replaced = w
        .engine
        .save_pard_project(PardProjectDraft {
            id: Some(created.id.clone()),
            name: "API".into(),
            icon: IconName::project("star"),
            color: None,
            sources: vec![labeled("acme/web", "ui"), whole("acme/api")],
        })
        .unwrap();
    assert_eq!(replaced.id, "pp_1");
    assert_eq!(replaced.changed.pard_projects, ["pp_1"]);
    assert_eq!(
        projects(&w.engine),
        [PardProject {
            id: "pp_1".into(),
            name: "API".into(),
            icon: IconName::project("star"),
            color: None,
            sources: vec![labeled("acme/web", "ui"), whole("acme/api")],
        }]
    );
}

#[tokio::test]
async fn a_refused_create_does_not_use_an_id() {
    let w = world().await;
    refused(
        w.engine
            .save_pard_project(draft("", vec![whole("acme/api")])),
    );
    assert_eq!(create(&w.engine, "Backend"), "pp_1");
}

#[tokio::test]
async fn ids_are_random_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let engine = Engine::open(
        Config {
            data_dir: dir.path().to_path_buf(),
        },
        Deps {
            github: Arc::new(FakeGithub::signed_in("octo")),
            clock,
        },
    )
    .unwrap();
    choose(&engine, &["acme/api"]).await;
    let a = create(&engine, "A");
    let b = create(&engine, "B");
    assert!(a.starts_with("pp_") && b.starts_with("pp_"));
    assert_ne!(a, b);
}

#[tokio::test]
async fn saving_an_unknown_or_deleted_project_is_refused() {
    let w = world().await;
    let err = refused(
        w.engine
            .save_pard_project(edit("pp_9", "Backend", vec![whole("acme/api")])),
    );
    assert!(
        matches!(&err, PardProjectError::NotFound(id) if id == "pp_9"),
        "{err:?}"
    );
    assert_eq!(err.code(), "not-found");
    assert_eq!(err.to_string(), "That project does not exist anymore.");

    let id = create(&w.engine, "Backend");
    w.engine.delete_pard_project(&id).unwrap();
    let err = refused(
        w.engine
            .save_pard_project(edit(&id, "Backend", vec![whole("acme/api")])),
    );
    assert!(matches!(err, PardProjectError::NotFound(_)), "{err:?}");
    assert_eq!(names(&w.engine), Vec::<String>::new());
}

#[tokio::test]
async fn a_save_that_changes_nothing_moves_no_date_and_makes_no_event() {
    let w = world().await;
    let id = create(&w.engine, "Backend");
    let before = rows(&w.engine);
    let order_before = order_updated_at(&w.engine);
    w.clock.advance(5_000);

    // Same content, spelled with spaces and a blank label.
    let same = w
        .engine
        .save_pard_project(edit(&id, "  Backend ", vec![labeled("acme/api", " ")]))
        .unwrap();
    assert_eq!(same.id, id);
    assert!(same.changed.is_empty(), "{:?}", same.changed);
    assert_eq!(rows(&w.engine), before);
    assert_eq!(order_updated_at(&w.engine), order_before);
}

#[tokio::test]
async fn an_edit_moves_the_project_date_and_not_the_order_date() {
    let w = world().await;
    let id = create(&w.engine, "Backend");
    let other = create(&w.engine, "Web");
    let order = order_updated_at(&w.engine);
    let before = rows(&w.engine);
    w.clock.advance(5_000);

    for edited in [
        edit(&id, "API", vec![whole("acme/api")]),
        PardProjectDraft {
            icon: IconName::project("heart"),
            ..edit(&id, "API", vec![whole("acme/api")])
        },
        PardProjectDraft {
            icon: IconName::project("heart"),
            ..edit(&id, "API", vec![whole("acme/api"), whole("acme/web")])
        },
    ] {
        let at = rows(&w.engine)[0].2;
        w.clock.advance(1_000);
        assert!(
            !w.engine
                .save_pard_project(edited)
                .unwrap()
                .changed
                .is_empty()
        );
        assert!(
            rows(&w.engine)[0].2 > at,
            "each kind of change moves the date"
        );
    }
    let after = rows(&w.engine);
    assert_eq!(after[0].2, START.0 + 8_000);
    assert_eq!(after[1], before[1], "the other project is untouched");
    assert_eq!(other, after[1].0);
    assert_eq!(order_updated_at(&w.engine), order);
}

#[tokio::test]
async fn two_changes_in_one_millisecond_both_count() {
    let w = world().await;
    let id = create(&w.engine, "Backend");
    // The clock does not move between these.
    w.engine
        .save_pard_project(edit(&id, "One", vec![whole("acme/api")]))
        .unwrap();
    let first = rows(&w.engine)[0].2;
    w.engine
        .save_pard_project(edit(&id, "Two", vec![whole("acme/api")]))
        .unwrap();
    let second = rows(&w.engine)[0].2;
    assert!(second > first, "{second} should be later than {first}");
    assert_eq!(names(&w.engine), ["Two"]);

    let other = create(&w.engine, "Web");
    let order = order_updated_at(&w.engine).unwrap();
    w.engine
        .reorder_pard_projects(vec![other.clone(), id.clone()])
        .unwrap();
    assert!(order_updated_at(&w.engine).unwrap() > order);
    assert_eq!(ids(&w.engine), [other, id]);
}

// ---- delete ----

#[tokio::test]
async fn a_delete_leaves_a_tombstone_that_never_shows() {
    let w = world().await;
    let id = create(&w.engine, "Backend");
    let keep = create(&w.engine, "Web");
    let created_at = rows(&w.engine)[0].2;
    let order = order_updated_at(&w.engine).unwrap();
    w.clock.advance(7_000);

    let changed = w.engine.delete_pard_project(&id).unwrap();
    assert_eq!(changed.pard_projects, std::slice::from_ref(&id));
    assert_eq!(ids(&w.engine), [keep]);

    let row = rows(&w.engine).remove(0);
    assert_eq!(row.0, id);
    assert!(row.2 > created_at);
    assert_eq!(
        row.3,
        Some(row.2),
        "deleted_at is when the row last changed"
    );
    assert_eq!(row.3, Some(START.0 + 7_000));
    assert!(order_updated_at(&w.engine).unwrap() > order);
}

#[tokio::test]
async fn a_tombstone_does_not_block_reusing_its_name() {
    let w = world().await;
    let id = create(&w.engine, "Backend");
    w.engine.delete_pard_project(&id).unwrap();
    let again = create(&w.engine, "backend");
    assert_ne!(again, id);
    assert_eq!(names(&w.engine), ["backend"]);
}

#[tokio::test]
async fn deleting_an_unknown_or_deleted_project_is_refused() {
    let w = world().await;
    let err = w.engine.delete_pard_project("pp_9").unwrap_err();
    assert!(matches!(err, PardProjectError::NotFound(_)), "{err:?}");

    let id = create(&w.engine, "Backend");
    let before = rows(&w.engine);
    w.engine.delete_pard_project(&id).unwrap();
    let tombstone = rows(&w.engine);
    w.clock.advance(1_000);
    let err = w.engine.delete_pard_project(&id).unwrap_err();
    assert!(matches!(err, PardProjectError::NotFound(_)), "{err:?}");
    assert_eq!(rows(&w.engine), tombstone, "the tombstone did not move");
    assert_ne!(before, tombstone);
}

// ---- order ----

#[tokio::test]
async fn the_order_follows_create_edit_reorder_and_delete() {
    let w = world().await;
    let a = create(&w.engine, "A");
    let b = create(&w.engine, "B");
    let c = create(&w.engine, "C");
    assert_eq!(
        names(&w.engine),
        ["A", "B", "C"],
        "a new project goes to the end"
    );

    w.engine
        .save_pard_project(edit(&a, "A2", vec![whole("acme/api")]))
        .unwrap();
    assert_eq!(
        names(&w.engine),
        ["A2", "B", "C"],
        "an edit keeps the place"
    );

    let changed = w
        .engine
        .reorder_pard_projects(vec![c.clone(), a.clone(), b.clone()])
        .unwrap();
    assert_eq!(changed.pard_projects, [c.clone(), a.clone(), b.clone()]);
    assert_eq!(names(&w.engine), ["C", "A2", "B"]);

    w.engine.delete_pard_project(&a).unwrap();
    assert_eq!(names(&w.engine), ["C", "B"]);
    let d = create(&w.engine, "D");
    assert_eq!(ids(&w.engine), [c.clone(), b.clone(), d.clone()]);

    // Reordering around a tombstone still works.
    w.engine
        .reorder_pard_projects(vec![d.clone(), c.clone(), b.clone()])
        .unwrap();
    assert_eq!(ids(&w.engine), [d, c, b]);
}

#[tokio::test]
async fn reordering_to_the_same_order_changes_nothing() {
    let w = world().await;
    let a = create(&w.engine, "A");
    let b = create(&w.engine, "B");
    let order = order_updated_at(&w.engine);
    w.clock.advance(1_000);
    let changed = w.engine.reorder_pard_projects(vec![a, b]).unwrap();
    assert!(changed.is_empty());
    assert_eq!(order_updated_at(&w.engine), order);
}

#[tokio::test]
async fn a_reorder_must_name_every_project_once() {
    let w = world().await;
    let a = create(&w.engine, "A");
    let b = create(&w.engine, "B");
    let c = create(&w.engine, "C");
    let gone = create(&w.engine, "Gone");
    w.engine.delete_pard_project(&gone).unwrap();
    let order = order_updated_at(&w.engine);

    let missing = w
        .engine
        .reorder_pard_projects(vec![c.clone(), a.clone()])
        .unwrap_err();
    assert!(
        matches!(missing, PardProjectError::ReorderMissing),
        "{missing:?}"
    );
    assert_eq!(missing.code(), "reorder-missing");
    assert_eq!(
        missing.to_string(),
        "The new order leaves out a project. Reorder again."
    );

    let repeated = w
        .engine
        .reorder_pard_projects(vec![c.clone(), a.clone(), a.clone(), b.clone()])
        .unwrap_err();
    assert!(
        matches!(repeated, PardProjectError::ReorderRepeated),
        "{repeated:?}"
    );
    assert_eq!(repeated.code(), "reorder-repeated");
    assert_eq!(
        repeated.to_string(),
        "The new order names a project twice. Reorder again."
    );

    for unknown in ["pp_77", gone.as_str()] {
        let err = w
            .engine
            .reorder_pard_projects(vec![a.clone(), b.clone(), c.clone(), unknown.to_string()])
            .unwrap_err();
        assert!(matches!(err, PardProjectError::ReorderUnknown), "{err:?}");
        assert_eq!(err.code(), "reorder-unknown");
        assert_eq!(
            err.to_string(),
            "The new order names a project that does not exist anymore. Reorder again."
        );
    }
    assert_eq!(ids(&w.engine), [a, b, c]);
    assert_eq!(order_updated_at(&w.engine), order);
}

// ---- the snapshot, events and storage ----

#[tokio::test]
async fn fetch_answers_the_whole_list_in_order() {
    let w = world().await;
    let a = create(&w.engine, "A");
    let b = create(&w.engine, "B");
    w.engine
        .reorder_pard_projects(vec![b.clone(), a.clone()])
        .unwrap();

    let fetched = w
        .engine
        .fetch(Entity::PardProjects, std::slice::from_ref(&a))
        .unwrap();
    assert_eq!(
        fetched
            .pard_projects
            .iter()
            .map(|p| &p.id)
            .collect::<Vec<_>>(),
        [&b, &a]
    );
    assert!(fetched.issues.is_empty());

    let changed = Changed {
        pard_projects: vec![a.clone()],
        ..Changed::default()
    };
    let events: Vec<_> = changed
        .by_entity()
        .map(|(e, ids)| (e, ids.to_vec()))
        .collect();
    assert_eq!(events, [(Entity::PardProjects, vec![a])]);
}

#[tokio::test]
async fn projects_survive_a_restart_and_a_deleted_cache() {
    let w = world().await;
    let a = create(&w.engine, "A");
    let b = w
        .engine
        .save_pard_project(PardProjectDraft {
            icon: IconName::project("flask-conical"),
            ..draft("B", vec![labeled("acme/web", "ui"), whole("acme/docs")])
        })
        .unwrap()
        .id;
    w.engine
        .reorder_pard_projects(vec![b.clone(), a.clone()])
        .unwrap();
    let gone = create(&w.engine, "Gone");
    w.engine.delete_pard_project(&gone).unwrap();
    let before = projects(&w.engine);
    let stored = rows(&w.engine);
    let World { dir, clock, engine } = w;
    drop(engine);

    let engine = open_in(dir.path(), &clock);
    assert_eq!(projects(&engine), before);
    assert_eq!(rows(&engine), stored);
    drop(engine);

    std::fs::remove_file(dir.path().join("cache.db")).unwrap();
    let engine = open_in(dir.path(), &clock);
    assert_eq!(projects(&engine), before);
    assert_eq!(rows(&engine), stored);
}

#[tokio::test]
async fn a_stored_icon_that_is_not_a_name_reads_as_the_cube() {
    let w = world().await;
    let id = create(&w.engine, "Backend");
    w.engine
        .storage
        .state
        .call(|c| {
            c.execute("UPDATE pard_project SET icon = 'Not an icon!'", [])
                .map(|_| ())
        })
        .unwrap();
    assert_eq!(projects(&w.engine)[0].icon, IconName::project("box"));

    // Saving what is shown changes nothing; choosing another icon does.
    let same = w
        .engine
        .save_pard_project(edit(&id, "Backend", vec![whole("acme/api")]))
        .unwrap();
    assert!(same.changed.is_empty());
    let mut rocket = edit(&id, "Backend", vec![whole("acme/api")]);
    rocket.icon = IconName::project("rocket");
    w.engine.save_pard_project(rocket).unwrap();
    assert_eq!(projects(&w.engine)[0].icon, IconName::project("rocket"));
}

#[tokio::test]
async fn an_icon_of_the_first_twelve_reads_as_its_keyline_drawing_and_any_keyline_name_is_kept() {
    let w = world().await;
    let id = create(&w.engine, "Backend");
    w.engine
        .storage
        .state
        .call(|c| {
            c.execute("UPDATE pard_project SET icon = 'Flask'", [])
                .map(|_| ())
        })
        .unwrap();
    assert_eq!(
        projects(&w.engine)[0].icon,
        IconName::project("flask-conical")
    );

    let mut branch = edit(&id, "Backend", vec![whole("acme/api")]);
    branch.icon = IconName::project("git-branch");
    w.engine.save_pard_project(branch).unwrap();
    assert_eq!(projects(&w.engine)[0].icon.as_str(), "git-branch");
}

#[tokio::test]
async fn two_accounts_do_not_mix() {
    let first = world().await;
    let second_dir = tempfile::tempdir().unwrap();
    let second = open_in(second_dir.path(), &first.clock);
    choose(&second, &["acme/api"]).await;

    create(&first.engine, "Mine");
    assert_eq!(names(&second), Vec::<String>::new());
    create(&second, "Yours");
    assert_eq!(names(&first.engine), ["Mine"]);
    assert_eq!(names(&second), ["Yours"]);
    // The same name in two accounts is no clash.
    create(&first.engine, "Yours");
    assert_eq!(names(&first.engine), ["Mine", "Yours"]);
    let _keep = &first.dir;
}

#[tokio::test]
async fn a_failed_write_leaves_the_stored_state_as_it_was() {
    // A refused edit (name taken) after a valid change of sources in the same draft.
    let w = world().await;
    let a = create(&w.engine, "A");
    create(&w.engine, "B");
    let before = (
        projects(&w.engine),
        rows(&w.engine),
        order_updated_at(&w.engine),
    );
    w.clock.advance(1_000);
    let err = refused(w.engine.save_pard_project(PardProjectDraft {
        icon: IconName::project("star"),
        ..edit(&a, "b", vec![whole("acme/web")])
    }));
    assert!(matches!(err, PardProjectError::NameTaken(_)));
    assert_eq!(
        (
            projects(&w.engine),
            rows(&w.engine),
            order_updated_at(&w.engine)
        ),
        before
    );
}

#[tokio::test]
async fn a_storage_failure_is_reported_as_one_and_nothing_is_half_stored() {
    let w = world().await;
    create(&w.engine, "A");
    w.engine
        .storage
        .state
        .call(|c| c.execute_batch("DROP TABLE pard_project_source;"))
        .unwrap();

    let err = refused(
        w.engine
            .save_pard_project(draft("B", vec![whole("acme/api")])),
    );
    assert_eq!(err.code(), "storage");
    assert!(
        err.to_string()
            .starts_with("pard could not store the project"),
        "{err}"
    );
    assert_eq!(
        rows(&w.engine).len(),
        1,
        "the failed create was rolled back"
    );
    assert!(
        w.engine.snapshot().is_err(),
        "reading a broken store fails, it does not lie"
    );
    assert!(w.engine.delete_pard_project("pp_1").is_ok());
}
