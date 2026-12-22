use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::clock::{FakeClock, Timestamp};
use crate::github::FakeGithub;
use crate::icon_name::IconName;
use crate::ids::IdGenerator;
use crate::model::RepoRef;
use crate::pard_projects::{PardProjectDraft, ProjectSource};
use crate::saved_views::{SavedViewDraft, SavedViewError, ViewFilters, ViewLayout};
use crate::{Config, Deps, Engine, Entity, SidebarPreferences, Sources};

struct SeqIds(AtomicU64);

impl SeqIds {
    fn new() -> Arc<Self> {
        Arc::new(Self(AtomicU64::new(1)))
    }
}

impl IdGenerator for SeqIds {
    fn next(&self) -> String {
        self.0.fetch_add(1, Ordering::SeqCst).to_string()
    }
}

struct World {
    _dir: tempfile::TempDir,
    engine: Engine,
}

impl World {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            Deps {
                github: Arc::new(FakeGithub::default()),
                clock: Arc::new(FakeClock::at(Timestamp(1_000))),
            },
        )
        .unwrap()
        .with_ids(SeqIds::new());
        engine
            .set_sources(Sources {
                repos: vec![RepoRef::new("kuxyy", "pard")],
            })
            .await
            .unwrap();
        Self { _dir: dir, engine }
    }

    fn make_project(&self, name: &str) -> String {
        self.engine
            .save_pard_project(PardProjectDraft {
                id: None,
                name: name.into(),
                icon: IconName::project("box"),
                color: None,
                sources: vec![ProjectSource {
                    repo: RepoRef::new("kuxyy", "pard"),
                    label: None,
                }],
            })
            .unwrap()
            .id
    }
}

#[tokio::test]
async fn saves_lists_pins_updates_and_deletes_views() {
    let w = World::new().await;
    let project_id = w.make_project("Core");

    let saved = w
        .engine
        .save_saved_view(SavedViewDraft {
            id: None,
            name: "  Urgent bugs  ".into(),
            icon: IconName::view("layers"),
            color: None,
            project_id: Some(project_id.clone()),
            pinned: true,
            layout: ViewLayout::Board,
            filters: ViewFilters {
                text: "  crash ".into(),
                status: Some("In progress".into()),
                label: Some("bug".into()),
                priority: Some("P0".into()),
                milestone: Some("".into()),
                repo: None,
            },
        })
        .unwrap();
    assert_eq!(saved.changed.saved_views, std::slice::from_ref(&saved.id));

    let views = w.engine.snapshot().unwrap().saved_views;
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].name, "Urgent bugs");
    assert_eq!(views[0].project_id.as_deref(), Some(project_id.as_str()));
    assert!(views[0].pinned);
    assert_eq!(views[0].layout, ViewLayout::Board);
    assert_eq!(views[0].filters.text, "crash");
    assert_eq!(views[0].filters.milestone.as_deref(), Some(""));

    // Unpinning returns changed and updates storage; repeating is a no-op.
    let changed = w.engine.set_saved_view_pinned(&saved.id, false).unwrap();
    assert_eq!(changed.saved_views, std::slice::from_ref(&saved.id));
    assert!(!w.engine.snapshot().unwrap().saved_views[0].pinned);
    assert!(
        w.engine
            .set_saved_view_pinned(&saved.id, false)
            .unwrap()
            .saved_views
            .is_empty()
    );

    // Fetching SavedViews returns the full list.
    let fetched = w
        .engine
        .fetch(Entity::SavedViews, std::slice::from_ref(&saved.id))
        .unwrap();
    assert_eq!(fetched.saved_views.len(), 1);

    // Deleting removes it.
    let removed = w.engine.delete_saved_view(&saved.id).unwrap();
    assert_eq!(removed.saved_views, [saved.id]);
    assert!(w.engine.snapshot().unwrap().saved_views.is_empty());
}

#[tokio::test]
async fn validates_names_and_project_existence() {
    let w = World::new().await;
    let project_a = w.make_project("Alpha");
    let project_b = w.make_project("Beta");

    let empty = w.engine.save_saved_view(SavedViewDraft {
        id: None,
        name: "   ".into(),
        icon: IconName::view("layers"),
        color: None,
        project_id: None,
        pinned: false,
        layout: ViewLayout::List,
        filters: ViewFilters::default(),
    });
    assert!(matches!(empty, Err(SavedViewError::NameEmpty)));

    let long = w.engine.save_saved_view(SavedViewDraft {
        id: None,
        name: "a".repeat(81),
        icon: IconName::view("layers"),
        color: None,
        project_id: None,
        pinned: false,
        layout: ViewLayout::List,
        filters: ViewFilters::default(),
    });
    assert!(matches!(long, Err(SavedViewError::NameTooLong)));

    let missing_project = w.engine.save_saved_view(SavedViewDraft {
        id: None,
        name: "Orphan".into(),
        icon: IconName::view("layers"),
        color: None,
        project_id: Some("pp_missing".into()),
        pinned: false,
        layout: ViewLayout::List,
        filters: ViewFilters::default(),
    });
    assert!(matches!(
        missing_project,
        Err(SavedViewError::ProjectNotFound(_))
    ));

    // Same name is refused in the same project, allowed in a different project.
    w.engine
        .save_saved_view(SavedViewDraft {
            id: None,
            name: "Bugs".into(),
            icon: IconName::view("layers"),
            color: None,
            project_id: Some(project_a.clone()),
            pinned: true,
            layout: ViewLayout::List,
            filters: ViewFilters::default(),
        })
        .unwrap();

    let duplicate = w.engine.save_saved_view(SavedViewDraft {
        id: None,
        name: "bugs".into(),
        icon: IconName::view("layers"),
        color: None,
        project_id: Some(project_a),
        pinned: false,
        layout: ViewLayout::List,
        filters: ViewFilters::default(),
    });
    assert!(matches!(duplicate, Err(SavedViewError::NameTaken(_))));

    w.engine
        .save_saved_view(SavedViewDraft {
            id: None,
            name: "Bugs".into(),
            icon: IconName::view("layers"),
            color: None,
            project_id: Some(project_b),
            pinned: true,
            layout: ViewLayout::List,
            filters: ViewFilters::default(),
        })
        .unwrap();
}

#[tokio::test]
async fn deleting_a_project_detaches_its_views_and_unpins_them() {
    let w = World::new().await;
    let project_id = w.make_project("Mobile");
    let view = w
        .engine
        .save_saved_view(SavedViewDraft {
            id: None,
            name: "Open bugs".into(),
            icon: IconName::view("layers"),
            color: None,
            project_id: Some(project_id.clone()),
            pinned: true,
            layout: ViewLayout::List,
            filters: ViewFilters {
                label: Some("bug".into()),
                ..ViewFilters::default()
            },
        })
        .unwrap();

    let changed = w.engine.delete_pard_project(&project_id).unwrap();
    assert_eq!(changed.saved_views, std::slice::from_ref(&view.id));

    let views = w.engine.snapshot().unwrap().saved_views;
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].id, view.id);
    assert_eq!(views[0].project_id, None);
    assert!(!views[0].pinned);
}

#[test]
fn sidebar_preferences_default_persist_and_normalize() {
    let dir = tempfile::tempdir().unwrap();
    let open = || {
        Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            Deps {
                github: Arc::new(FakeGithub::default()),
                clock: Arc::new(FakeClock::at(Timestamp(1_000))),
            },
        )
        .unwrap()
    };

    {
        let engine = open();
        let initial = engine.sidebar_preferences().unwrap();
        assert!(!initial.workspace_collapsed);
        assert!(!initial.more_expanded);
        assert_eq!(initial.hidden_modules, ["actions", "releases", "documents"]);
        assert!(initial.collapsed_projects.is_empty());

        engine
            .set_sidebar_preferences(SidebarPreferences {
                workspace_collapsed: true,
                more_expanded: true,
                hidden_modules: vec![
                    "prs".into(),
                    "unknown_module".into(),
                    "prs".into(),
                    "releases".into(),
                ],
                collapsed_projects: vec!["pp_1".into(), "".into(), "pp_1".into()],
            })
            .unwrap();
    }

    let engine = open();
    let reloaded = engine.sidebar_preferences().unwrap();
    assert!(reloaded.workspace_collapsed);
    assert!(reloaded.more_expanded);
    assert_eq!(reloaded.hidden_modules, ["prs", "releases"]);
    assert_eq!(reloaded.collapsed_projects, ["pp_1"]);
}

#[tokio::test]
async fn a_view_keeps_its_icon_and_any_of_the_four_layouts() {
    let w = World::new().await;
    let draft = |id: Option<String>, icon: &str, layout: ViewLayout| SavedViewDraft {
        id,
        name: "Roadmap".into(),
        icon: IconName::view(icon),
        color: None,
        project_id: None,
        pinned: false,
        layout,
        filters: ViewFilters::default(),
    };
    let saved = w
        .engine
        .save_saved_view(draft(None, "calendar", ViewLayout::Timeline))
        .unwrap();
    let view = &w.engine.snapshot().unwrap().saved_views[0];
    assert_eq!(view.icon.as_str(), "calendar");
    assert_eq!(view.layout, ViewLayout::Timeline);

    // Only the icon changing is a change; saving it again is not.
    let id = Some(saved.id.clone());
    let changed = w
        .engine
        .save_saved_view(draft(id.clone(), "rocket", ViewLayout::Timeline))
        .unwrap();
    assert_eq!(changed.changed.saved_views, std::slice::from_ref(&saved.id));
    let same = w
        .engine
        .save_saved_view(draft(id.clone(), "rocket", ViewLayout::Timeline))
        .unwrap();
    assert!(same.changed.is_empty());

    for layout in [
        ViewLayout::List,
        ViewLayout::Board,
        ViewLayout::Timeline,
        ViewLayout::Split,
    ] {
        w.engine
            .save_saved_view(draft(id.clone(), "rocket", layout))
            .unwrap();
        let view = &w.engine.snapshot().unwrap().saved_views[0];
        assert_eq!(view.layout, layout);
        assert_eq!(view.icon.as_str(), "rocket");
    }
}
