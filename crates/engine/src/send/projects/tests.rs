//! Project writes through the facade (ADR-0011 decisions 2 and 4, ADR-0005): pard's default
//! Project as a chain of entries with temporary ids, and adding a missing field to an imported
//! Project, with `FakeGithub` and a fake clock.

use std::collections::BTreeMap;

use super::super::tests::{World, open, queue_len, world, world_linking};
use super::MissingField;
use crate::github::GithubError;
use crate::github::fake::scenario::{issue, project, repo, single_select};
use crate::model::{
    IssueState, ItemWrite, ProjectInfo, ProjectView, RepoRef, ViewLayout, ViewSort,
};
use crate::{Action, ActionError, Attention, Changed, Engine, Entity, Sources};

const NEW: &str = "new-project-1";
const TITLE: &str = "pard";

fn web() -> RepoRef {
    RepoRef::new("kuxyy", "web")
}

/// A world with a second repository, `kuxyy/web`, and a closed issue in `kuxyy/pard`, both read.
async fn two_repos() -> World {
    let w = world(2).await;
    w.github.put_repo(web());
    let mut closed = issue(9, 1);
    closed.state = IssueState::Closed;
    w.github.put_issue(closed);
    w.clock.advance(10 * 60_000);
    assert_eq!(w.engine.advance(Attention::Focused).await.failed, []);
    w
}

fn create(engine: &Engine) -> Result<Changed, ActionError> {
    engine.execute(Action::CreateProject {
        temporary_id: NEW.into(),
        title: format!("  {TITLE} "),
        repos: vec![repo(), web()],
    })
}

/// The chosen Project `id` as the UI sees it. `fetch` and `snapshot` agree.
fn shown(engine: &Engine, id: &str) -> Option<ProjectInfo> {
    let from_snapshot = engine
        .snapshot()
        .unwrap()
        .projects
        .into_iter()
        .find(|p| p.id == id);
    let fetched = engine.fetch(Entity::Projects, &[id.to_string()]).unwrap();
    assert_eq!(
        fetched.projects,
        from_snapshot.clone().into_iter().collect::<Vec<_>>()
    );
    from_snapshot
}

fn option_names(project: &ProjectInfo, field: &str) -> Vec<String> {
    project
        .fields
        .iter()
        .find(|f| f.name == field)
        .map(|f| f.options.iter().map(|o| o.name.clone()).collect())
        .unwrap_or_default()
}

/// The writes and lookups since call `from`: the regular reads are left out.
fn calls_since(w: &World, from: usize) -> Vec<&'static str> {
    w.github.calls()[from..]
        .iter()
        .copied()
        // Reads: the lists, the Project, Project fields and pull request probes, and the
        // Projects' workflows.
        .filter(|c| {
            !c.starts_with("list_")
                && !matches!(
                    *c,
                    "probe_project"
                        | "probe_project_fields"
                        | "probe_pull_requests"
                        | "read_project_workflows"
                )
        })
        .collect()
}

/// GitHub's id for the Project created as `NEW`, once confirmed.
fn created_id(w: &World) -> String {
    let made = w.github.projects_titled(TITLE);
    assert_eq!(made.len(), 1, "one Project on GitHub, never two");
    made[0].id.clone()
}

/// ADR-0011 decision 2 and ADR-0005 point 1: the Project shows at once, chosen, with pard's
/// fields mapped and the chain pending, before any call to GitHub.
#[tokio::test]
async fn a_new_project_shows_at_once_as_chosen_mapped_and_pending() {
    let w = two_repos().await;
    let calls = w.github.calls().len();

    let changed = create(&w.engine).unwrap();

    assert_eq!(changed.projects, [NEW]);
    assert_eq!(changed.issues, ["I_1", "I_2", "I_3"], "open issues only");
    assert_eq!(calls_since(&w, calls), [] as [&str; 0], "no network yet");
    assert!(
        w.engine
            .sources()
            .unwrap()
            .projects
            .contains(&NEW.to_string())
    );
    let p = shown(&w.engine, NEW).unwrap();
    assert_eq!(p.title, TITLE, "trimmed");
    assert_eq!(p.write, Some(ItemWrite::Pending));
    assert!(p.fields_loaded);
    assert_eq!(p.repositories, [repo(), web()]);
    assert_eq!(p.status_field_name.as_deref(), Some("Status"));
    assert_eq!(p.priority_field_name.as_deref(), Some("Priority"));
    assert_eq!(p.cycle_field_name.as_deref(), Some("Cycle"));
    let status: Vec<&str> = p.status_options.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        status,
        [
            "Backlog",
            "Todo",
            "In progress",
            "In review",
            "Done",
            "Canceled"
        ]
    );
    let priority: Vec<&str> = p.priority_options.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(priority, ["Urgent", "High", "Medium", "Low"]);
    let cycles: Vec<(&str, &str, u32)> = p
        .iterations
        .iter()
        .map(|i| (i.title.as_str(), i.start_date.as_str(), i.duration))
        .collect();
    assert_eq!(
        cycles,
        [
            ("Cycle 1", "2026-12-07", 14),
            ("Cycle 2", "2026-12-21", 14),
            ("Cycle 3", "2027-01-04", 14)
        ],
        "two weeks each, from this week's Monday"
    );
    assert!(p.fields.iter().any(|f| f.name == "Estimate"));
    let items: Vec<String> = w
        .engine
        .snapshot()
        .unwrap()
        .project_items
        .into_iter()
        .filter(|i| i.project_id == NEW)
        .filter_map(|i| i.content_id)
        .collect();
    assert_eq!(items, ["I_1", "I_2", "I_3"]);
}

/// The chain goes out in queue order, each step naming GitHub's ids handed on by the one before
/// (ADR-0005 point 3), and the source, the mapping and the UI move to GitHub's Project id.
#[tokio::test]
async fn the_chain_goes_out_in_order_and_hands_githubs_ids_on() {
    let w = two_repos().await;
    create(&w.engine).unwrap();
    let calls = w.github.calls().len();

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(
        calls_since(&w, calls),
        [
            "create_project",
            "set_field_options",
            "create_field",
            "create_field",
            "create_field",
            "link_repository",
            "batch_project_item_writes"
        ],
        "the adds go in one aliased request (send::batch)"
    );
    assert_eq!(queue_len(&w.engine), 0);
    let id = created_id(&w);
    let created = &sent.changed.created_projects;
    assert_eq!(created.len(), 1);
    assert_eq!(
        (
            created[0].temporary_id.as_str(),
            created[0].node_id.as_str()
        ),
        (NEW, id.as_str())
    );
    assert!(
        created[0]
            .url
            .starts_with("https://github.com/users/octo/projects/")
    );
    assert!(sent.changed.projects.contains(&NEW.to_string()));
    assert!(sent.changed.projects.contains(&id));

    let sources = w.engine.sources().unwrap();
    assert!(sources.projects.contains(&id));
    assert!(!sources.projects.contains(&NEW.to_string()));
    assert_eq!(shown(&w.engine, NEW), None, "the temporary one is gone");
    let p = shown(&w.engine, &id).unwrap();
    assert_eq!(p.write, None);
    assert_eq!(p.title, TITLE);
    assert_eq!(
        p.url.as_deref(),
        Some(created[0].url.as_str()),
        "its page, for the link to its Workflows in the sources picker"
    );
    let remote = w.github.project_now(&id).unwrap();
    let by_name = |name: &str| remote.fields.iter().find(|f| f.name == name).unwrap();
    assert_eq!(
        p.mapping.status_field_id.as_ref(),
        Some(&by_name("Status").id)
    );
    assert_eq!(
        p.mapping.priority_field_id.as_ref(),
        Some(&by_name("Priority").id)
    );
    assert_eq!(
        p.mapping.cycle_field_id.as_ref(),
        Some(&by_name("Cycle").id)
    );
    assert_eq!(p.fields, remote.fields, "GitHub's fields and ids");
    assert_eq!(remote.repositories, [repo(), web()]);
    let items: Vec<String> = w
        .engine
        .snapshot()
        .unwrap()
        .project_items
        .into_iter()
        .filter(|i| i.project_id == id)
        .filter_map(|i| i.content_id)
        .collect();
    assert_eq!(items, ["I_1", "I_2", "I_3"]);
}

/// Replacing Status's options without their ids turns off GitHub's workflows that name an
/// option, "Item added to project" among them (api-proof.md › Create and adapt Projects). The
/// built-in Todo, In Progress and Done go back with their ids; the new ones go without.
#[tokio::test]
async fn the_status_options_keep_githubs_three_ids() {
    let w = two_repos().await;
    create(&w.engine).unwrap();

    w.engine.advance(Attention::Focused).await;

    let requests = w.github.option_requests();
    assert_eq!(requests.len(), 1);
    let sent: Vec<(Option<String>, String)> = requests[0]
        .options
        .iter()
        .map(|o| (o.id.clone(), o.name.clone()))
        .collect();
    let status = w.github.project_now(&created_id(&w)).unwrap().fields[0].clone();
    let id_of = |name: &str| {
        status
            .options
            .iter()
            .find(|o| o.name == name)
            .map(|o| o.id.clone())
    };
    assert_eq!(
        sent,
        [
            (None, "Backlog".to_string()),
            (id_of("Todo"), "Todo".into()),
            (id_of("In progress"), "In progress".into()),
            (None, "In review".into()),
            (id_of("Done"), "Done".into()),
            (None, "Canceled".into()),
        ]
    );
    assert!(sent.iter().filter(|(id, _)| id.is_some()).count() == 3);
}

/// ADR-0005 point 4: a refused create refuses, at once, every entry that needed it; nothing of
/// the chain is sent, and the Project shows GitHub's reason until the next start, which forgets
/// it.
#[tokio::test]
async fn a_refused_create_refuses_the_rest_of_its_chain() {
    let w = two_repos().await;
    create(&w.engine).unwrap();
    w.github
        .fail_next_writes(vec![GithubError::Unexpected("no permission".into())]);
    let calls = w.github.calls().len();

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(calls_since(&w, calls), ["create_project"]);
    assert!(sent.changed.projects.contains(&NEW.to_string()));
    let p = shown(&w.engine, NEW).unwrap();
    assert_eq!(
        p.write,
        Some(ItemWrite::Rejected {
            reason: "no permission".into()
        })
    );
    assert_eq!(p.title, TITLE, "the title typed is still shown");
    let snapshot = w.engine.snapshot().unwrap();
    assert!(!snapshot.project_items.iter().any(|i| i.project_id == NEW));

    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(calls_since(&w, calls), ["create_project"], "never sent");

    let engine = open(&w.dir, &w.github, &w.clock);
    assert!(
        !engine
            .sources()
            .unwrap()
            .projects
            .contains(&NEW.to_string())
    );
    assert_eq!(queue_len(&engine), 0);
}

/// A create whose answer was lost is looked up by its exact title before anything queued after
/// it goes; found, it is confirmed with what GitHub shows and the chain goes on.
#[tokio::test]
async fn a_create_with_no_answer_is_looked_up_by_its_title_before_anything_else() {
    let w = two_repos().await;
    create(&w.engine).unwrap();
    w.github.lose_next_answers(1);
    let calls = w.github.calls().len();

    let first = w.engine.advance(Attention::Focused).await;

    assert_eq!(calls_since(&w, calls), ["create_project"]);
    assert_eq!(first.failed.len(), 1);
    assert!(shown(&w.engine, NEW).unwrap().write.is_some());
    w.clock.advance(1_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        calls_since(&w, calls),
        ["create_project"],
        "waits for the lookup"
    );

    w.clock.advance(5_000);
    let found = w.engine.advance(Attention::Focused).await;

    assert_eq!(
        calls_since(&w, calls),
        [
            "create_project",
            "find_created_project",
            "set_field_options",
            "create_field",
            "create_field",
            "create_field",
            "link_repository",
            "batch_project_item_writes"
        ]
    );
    let id = created_id(&w);
    assert_eq!(found.changed.created_projects[0].node_id, id);
    assert!(w.engine.sources().unwrap().projects.contains(&id));
    assert_eq!(queue_len(&w.engine), 0);
}

/// A lost create GitHub does not show at 5 s nor at 30 s never reached it: it is sent again,
/// once.
#[tokio::test]
async fn a_lost_create_not_found_twice_is_sent_again() {
    let w = two_repos().await;
    create(&w.engine).unwrap();
    w.github
        .fail_next_writes(vec![GithubError::NoAnswer("timed out".into())]);
    let calls = w.github.calls().len();

    w.engine.advance(Attention::Focused).await;
    w.clock.advance(5_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        calls_since(&w, calls),
        ["create_project", "find_created_project"]
    );
    w.clock.advance(25_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(
        calls_since(&w, calls)[..4],
        [
            "create_project",
            "find_created_project",
            "find_created_project",
            "create_project"
        ]
    );
    created_id(&w);
    assert_eq!(queue_len(&w.engine), 0);
}

/// ADR-0005 point 3: a confirmed Project write puts GitHub's answer in the cache, and until the
/// Project's regular read is due nothing at all is asked of GitHub. (A created Project is then
/// read like any newly chosen one: its first items read, which also brings its fields.)
#[tokio::test]
async fn a_confirmed_field_lands_in_the_cache_and_is_never_read_again() {
    let w = bare_project().await;
    add(&w.engine, MissingField::Estimate).unwrap();
    let calls = w.github.calls().len();

    w.engine.advance(Attention::Focused).await;

    assert_eq!(&w.github.calls()[calls..], ["create_field"]);
    let remote = w.github.project_now("Q").unwrap();
    let cached = w
        .engine
        .storage
        .cache_reader
        .call(|c| crate::replica::read_project(c, "Q"))
        .unwrap()
        .unwrap();
    assert_eq!(
        cached.fields, remote.fields,
        "GitHub's answer, in the cache"
    );
    for _ in 0..2 {
        w.clock.advance(10_000);
        let idle = w.engine.advance(Attention::Focused).await;
        assert!(idle.changed.is_empty());
    }
    assert_eq!(&w.github.calls()[calls..], ["create_field"]);
}

/// A sources list the UI saved with the temporary id after GitHub confirmed the Project keeps
/// GitHub's id.
#[tokio::test]
async fn sources_saved_with_the_temporary_id_keep_githubs() {
    let w = two_repos().await;
    create(&w.engine).unwrap();
    w.engine.advance(Attention::Focused).await;
    let id = created_id(&w);

    w.engine
        .set_sources_with_titles(
            Sources {
                repos: vec![repo(), web()],
                projects: vec!["P".into(), NEW.into()],
            },
            BTreeMap::new(),
        )
        .await
        .unwrap();

    let projects = w.engine.sources().unwrap().projects;
    assert!(projects.contains(&id));
    assert!(!projects.contains(&NEW.to_string()));
    assert_eq!(
        w.engine
            .project_titles()
            .unwrap()
            .get(&id)
            .map(String::as_str),
        Some(TITLE)
    );
}

#[tokio::test]
async fn a_project_needs_a_title_a_repository_and_an_unused_id() {
    let w = two_repos().await;
    let attempt = |id: &str, title: &str, repos: Vec<RepoRef>| {
        w.engine.execute(Action::CreateProject {
            temporary_id: id.into(),
            title: title.into(),
            repos,
        })
    };
    assert!(matches!(
        attempt(NEW, " ", vec![repo()]),
        Err(ActionError::EmptyProjectTitle)
    ));
    assert!(matches!(
        attempt(NEW, TITLE, vec![]),
        Err(ActionError::NoRepository)
    ));
    assert!(matches!(
        attempt("P", TITLE, vec![repo()]),
        Err(ActionError::BadTemporaryId(_))
    ));
    attempt(NEW, TITLE, vec![repo()]).unwrap();
    assert!(matches!(
        attempt(NEW, TITLE, vec![repo()]),
        Err(ActionError::BadTemporaryId(_))
    ));
    assert!(queue_len(&w.engine) > 0);
}

/// A world whose chosen Project `Q` has only a Status field.
async fn bare_project() -> World {
    let w = world(1).await;
    let mut imported = project(
        "Q",
        "imported",
        vec![single_select("Status", &["Todo", "Done"])],
    );
    // With no linked repository, auto-add (tested in `auto_add`) stays out of these field tests.
    imported.repositories.clear();
    w.github.put_project(imported);
    w.engine
        .set_sources(Sources {
            repos: vec![repo()],
            projects: vec!["Q".into()],
        })
        .await
        .unwrap();
    assert_eq!(w.engine.advance(Attention::Focused).await.failed, []);
    assert_eq!(shown(&w.engine, "Q").unwrap().priority_field_name, None);
    w
}

fn add(engine: &Engine, field: MissingField) -> Result<Changed, ActionError> {
    engine.execute(Action::AddProjectField {
        project_id: "Q".into(),
        field,
    })
}

/// ADR-0011 decision 4: a missing priority is added with pard's four options, and the mapping
/// points at it at once, then at GitHub's field.
#[tokio::test]
async fn an_added_priority_is_mapped_at_once_then_to_githubs_field() {
    let w = bare_project().await;
    let calls = w.github.calls().len();

    let changed = add(&w.engine, MissingField::Priority).unwrap();

    assert_eq!(changed.projects, ["Q"]);
    let p = shown(&w.engine, "Q").unwrap();
    assert_eq!(p.priority_field_name.as_deref(), Some("Priority"));
    assert_eq!(
        option_names(&p, "Priority"),
        ["Urgent", "High", "Medium", "Low"]
    );
    assert_eq!(p.write, Some(ItemWrite::Pending));
    assert_eq!(calls_since(&w, calls), [] as [&str; 0]);

    w.engine.advance(Attention::Focused).await;

    assert_eq!(calls_since(&w, calls), ["create_field"]);
    let remote = w.github.project_now("Q").unwrap();
    let priority = remote.fields.iter().find(|f| f.name == "Priority").unwrap();
    let p = shown(&w.engine, "Q").unwrap();
    assert_eq!(p.mapping.priority_field_id.as_ref(), Some(&priority.id));
    assert_eq!(p.write, None);
    assert_eq!(p.fields, remote.fields);
    assert_eq!(queue_len(&w.engine), 0);
}

#[tokio::test]
async fn a_missing_cycle_and_estimate_can_be_added_too() {
    let w = bare_project().await;

    add(&w.engine, MissingField::Cycle).unwrap();
    add(&w.engine, MissingField::Estimate).unwrap();
    let p = shown(&w.engine, "Q").unwrap();
    assert_eq!(p.cycle_field_name.as_deref(), Some("Cycle"));
    assert_eq!(p.iterations.len(), 3);
    w.engine.advance(Attention::Focused).await;

    let remote = w.github.project_now("Q").unwrap();
    let names: Vec<&str> = remote.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Status", "Cycle", "Estimate"]);
    let p = shown(&w.engine, "Q").unwrap();
    assert_eq!(
        p.mapping.cycle_field_id.as_ref(),
        Some(&remote.fields[1].id)
    );
}

/// Only what is missing is offered: a Project with a priority mapped, or a field of that name,
/// is refused, and nothing is queued.
#[tokio::test]
async fn a_field_the_project_has_is_not_added_again() {
    let w = bare_project().await;
    add(&w.engine, MissingField::Priority).unwrap();
    assert!(matches!(
        add(&w.engine, MissingField::Priority),
        Err(ActionError::FieldExists(_))
    ));
    w.github.put_project(project(
        "Q",
        "imported",
        vec![
            single_select("Status", &["Todo", "Done"]),
            single_select("estimate", &["S", "M"]),
        ],
    ));
    w.clock.advance(10 * 60_000);
    w.engine.advance(Attention::Focused).await;
    assert!(matches!(
        add(&w.engine, MissingField::Estimate),
        Err(ActionError::FieldExists(_))
    ));
}

/// A refused field leaves the mapping that pointed at it: the role shows "not found" again.
#[tokio::test]
async fn a_refused_field_leaves_the_mapping() {
    let w = bare_project().await;
    add(&w.engine, MissingField::Priority).unwrap();
    w.github.fail_next_writes(vec![GithubError::Unexpected(
        "Name has already been taken".into(),
    )]);

    w.engine.advance(Attention::Focused).await;

    let p = shown(&w.engine, "Q").unwrap();
    assert_eq!(p.mapping.priority_field_id, None);
    assert_eq!(p.priority_field_name, None);
    assert!(matches!(p.write, Some(ItemWrite::Rejected { .. })));
}

/// A field create whose answer was lost is looked up by its name in the Project before it is
/// sent again: GitHub refuses a second field with the same name.
#[tokio::test]
async fn a_lost_field_create_is_found_by_its_name() {
    let w = bare_project().await;
    add(&w.engine, MissingField::Priority).unwrap();
    w.github.lose_next_answers(1);
    let calls = w.github.calls().len();

    w.engine.advance(Attention::Focused).await;
    w.clock.advance(5_000);
    w.engine.advance(Attention::Focused).await;

    assert_eq!(calls_since(&w, calls), ["create_field", "read_project"]);
    let remote = w.github.project_now("Q").unwrap();
    let priority = remote.fields.iter().find(|f| f.name == "Priority").unwrap();
    assert_eq!(
        shown(&w.engine, "Q")
            .unwrap()
            .mapping
            .priority_field_id
            .as_ref(),
        Some(&priority.id)
    );
    assert_eq!(queue_len(&w.engine), 0);
}

/// Replacing a field's options keeps the item values of the options sent back with their id,
/// and clears those of the options left out: why pard always sends the ids (api-proof.md).
#[tokio::test]
async fn options_sent_back_with_their_ids_keep_item_values() {
    let w = world(1).await;
    let calls = w.github.calls().len();
    let status = w.github.project_now("P").unwrap().fields[0].clone();
    let keep = |name: &str| super::OptionSpec {
        id: status
            .options
            .iter()
            .find(|o| o.name == name)
            .unwrap()
            .id
            .clone(),
        name: name.into(),
        color: "GRAY".into(),
        description: String::new(),
    };
    let mutation = super::Mutation::SetFieldOptions(super::SetOptions {
        project_id: "P".into(),
        field_id: status.id.clone(),
        field_name: "Status".into(),
        options: vec![keep("Todo"), keep("Done")],
    });
    crate::replica::write_queue::enqueue(
        &w.engine.storage.state,
        super::to_payload(&mutation).unwrap(),
    )
    .unwrap();

    w.engine.advance(Attention::Focused).await;

    assert_eq!(calls_since(&w, calls), ["set_field_options"]);
    let sent = &w.github.option_requests()[0].options;
    assert_eq!(sent[0].id.as_deref(), Some("O_Todo"));
    assert_eq!(sent[1].id.as_deref(), Some("O_Done"));
    let item = w.github.project_item("P", "PVTI_P_1").unwrap();
    assert_eq!(item.fields.get("Status").map(String::as_str), Some("Todo"));
}

/// A link GitHub already has (the cache says so) is confirmed without a call.
#[tokio::test]
async fn a_repository_already_linked_is_not_linked_again() {
    let w = world_linking(1, vec![repo()]).await;
    let calls = w.github.calls().len();
    let mutation = super::Mutation::LinkRepository(super::Link {
        project_id: "P".into(),
        repo: repo(),
    });
    crate::replica::write_queue::enqueue(
        &w.engine.storage.state,
        super::to_payload(&mutation).unwrap(),
    )
    .unwrap();

    w.engine.advance(Attention::Focused).await;

    assert!(!calls_since(&w, calls).contains(&"link_repository"));
    let queued = crate::replica::write_queue::entries(&w.engine.storage.state).unwrap();
    assert!(
        queued
            .iter()
            .all(|e| !e.payload.contains("link_repository")),
        "the link is confirmed, not waiting"
    );
}

/// Each Project mutation reads back from its payload as it was queued: one that does not is
/// never sent (the payload's `kind` key names the mutation).
#[test]
fn every_project_mutation_reads_back_from_its_payload() {
    let now = super::super::tests::START;
    let mutations = [
        super::Mutation::CreateField(super::default_field(NEW, MissingField::Priority, now)),
        super::Mutation::CreateField(super::default_field(NEW, MissingField::Cycle, now)),
        super::Mutation::CreateField(super::default_field("Q", MissingField::Estimate, now)),
        super::Mutation::LinkRepository(super::Link {
            project_id: NEW.into(),
            repo: web(),
        }),
    ];
    for mutation in mutations {
        let payload = super::to_payload(&mutation).unwrap();
        assert_eq!(
            super::Mutation::parse(&payload),
            Some(mutation),
            "{payload}"
        );
    }
}

/// Which queued adds are in the background and which entries are the user's.
fn adds_and_priorities(w: &World) -> Vec<(bool, bool)> {
    use crate::replica::write_queue;
    let background = write_queue::background(&w.engine.storage.state).unwrap();
    write_queue::entries(&w.engine.storage.state)
        .unwrap()
        .into_iter()
        .map(|e| {
            let add = matches!(
                super::Mutation::parse(&e.payload),
                Some(super::Mutation::AddToProject { .. })
            );
            (add, background.contains(&e.id))
        })
        .collect()
}

/// A new Project's open-issue adds go in the background, like auto-add's, the ones that waited
/// for a first read too, while its own chain stays the user's (decision log, 2026-12-11).
#[tokio::test]
async fn a_new_projects_adds_go_in_the_background_and_its_chain_as_the_users() {
    let w = world(2).await;
    w.github.put_repo(web());
    let mut other = issue(1, 0);
    other.node_id = "I_W1".into();
    other.repo = web();
    w.github.put_issue(other);
    w.engine
        .set_sources(Sources {
            repos: vec![repo(), web()],
            projects: vec!["P".into()],
        })
        .await
        .unwrap();

    create(&w.engine).unwrap();
    let queued = adds_and_priorities(&w);
    assert_eq!(queued.iter().filter(|(add, _)| *add).count(), 3);
    assert!(
        queued.iter().all(|(add, background)| add == background),
        "{queued:?}"
    );

    // Sends what is queued, reads kuxyy/web, then queues the add of its issue.
    w.engine.advance(Attention::Focused).await;
    assert_eq!(adds_and_priorities(&w), [(true, true)]);
}

/// The open issues of a repository pard has not finished reading are added once its first read
/// ends, so none is left out (owner's decision, 2026-12-11); those already queued are not added
/// twice.
#[tokio::test]
async fn the_open_issues_of_a_repository_not_read_yet_are_added_after_its_first_read() {
    let w = world(2).await;
    w.github.put_repo(web());
    let mut other = issue(1, 0);
    other.node_id = "I_W1".into();
    other.repo = web();
    w.github.put_issue(other);
    w.engine
        .set_sources(Sources {
            repos: vec![repo(), web()],
            projects: vec!["P".into()],
        })
        .await
        .unwrap();

    let changed = create(&w.engine).unwrap();
    assert_eq!(
        changed.issues,
        ["I_1", "I_2", "I_3"],
        "kuxyy/web is not read yet"
    );

    w.engine.advance(Attention::Focused).await;
    w.engine.advance(Attention::Focused).await;

    let id = created_id(&w);
    let items: Vec<String> = w
        .engine
        .snapshot()
        .unwrap()
        .project_items
        .into_iter()
        .filter(|i| i.project_id == id)
        .filter_map(|i| i.content_id)
        .collect();
    assert_eq!(items, ["I_1", "I_2", "I_3", "I_W1"]);
    assert_eq!(queue_len(&w.engine), 0);
    let calls = w.github.calls().len();
    w.clock.advance(10 * 60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        calls_since(&w, calls),
        [] as [&str; 0],
        "nothing waits any more"
    );
}

/// A world with `kuxyy/web` chosen but not read yet, holding one open issue, `I_W1`, and a new
/// Project for both repositories, created with their open issues.
async fn web_not_read_yet() -> World {
    let w = world(2).await;
    w.github.put_repo(web());
    let mut other = issue(1, 0);
    other.node_id = "I_W1".into();
    other.repo = web();
    w.github.put_issue(other);
    w.engine
        .set_sources(Sources {
            repos: vec![repo(), web()],
            projects: vec!["P".into()],
        })
        .await
        .unwrap();
    create(&w.engine).unwrap();
    w
}

/// The status option named `name` of the chosen Project `id`.
fn status_option(engine: &Engine, id: &str, name: &str) -> String {
    let p = shown(engine, id).unwrap();
    p.status_options
        .iter()
        .find(|o| o.name == name)
        .unwrap()
        .id
        .clone()
}

/// Review finding 1: the add a new Project queues for an issue read after GitHub confirmed the
/// Project names its item by a temporary id like every other add (`new-add:…`), so a status the
/// user sets on that issue meanwhile goes after the add, never in the same batch with an item id
/// GitHub does not know.
#[tokio::test]
async fn a_status_set_on_an_issue_read_after_the_project_was_created_goes_after_its_add() {
    let w = web_not_read_yet().await;
    // Sends the chain and the read issues' adds, reads kuxyy/web, then queues the add of I_W1.
    assert_eq!(w.engine.advance(Attention::Focused).await.failed, []);
    let id = created_id(&w);
    assert_eq!(queue_len(&w.engine), 1, "the add of I_W1 waits");
    let in_progress = status_option(&w.engine, &id, "In progress");

    w.engine
        .execute(Action::SetField {
            issue_id: "I_W1".into(),
            project_id: id.clone(),
            role: crate::FieldRole::Status,
            option_id: Some(in_progress),
        })
        .unwrap();
    assert_eq!(w.engine.advance(Attention::Focused).await.failed, []);

    let rejected: Vec<String> = crate::replica::write_queue::entries(&w.engine.storage.state)
        .unwrap()
        .into_iter()
        .filter_map(|e| e.error)
        .collect();
    assert_eq!(rejected, [] as [String; 0]);
    let status = w
        .github
        .project_items(&id)
        .into_iter()
        .find(|i| i.content_id.as_deref() == Some("I_W1"))
        .and_then(|i| i.fields.get("Status").cloned());
    assert_eq!(status.as_deref(), Some("In progress"));
}

/// Review finding 3: a new Project's open-issue adds are auto-add's adds. Leaving the Project out
/// of the sources before they are sent takes them out of the queue (its own chain stays: the
/// user asked for it).
#[tokio::test]
async fn unchoosing_a_new_project_drops_its_open_issue_adds() {
    let w = two_repos().await;
    create(&w.engine).unwrap();

    w.engine
        .set_sources(Sources {
            repos: vec![repo(), web()],
            projects: vec!["P".into()],
        })
        .await
        .unwrap();

    let adds = adds_and_priorities(&w)
        .into_iter()
        .filter(|(add, _)| *add)
        .count();
    assert_eq!(adds, 0);
}

/// Review finding 3: an issue closed on GitHub while its add from a new Project waits is not
/// added, as with auto-add.
#[tokio::test]
async fn a_new_projects_add_of_an_issue_closed_meanwhile_is_dropped() {
    let w = two_repos().await;
    create(&w.engine).unwrap();
    // The first two sends fail; the read after the second brings I_3 closed.
    let offline = || GithubError::Network("offline".into());
    w.github.fail_next_writes(vec![offline(), offline()]);
    w.engine.advance(Attention::Focused).await;
    let mut closed = issue(3, 0);
    closed.state = IssueState::Closed;
    closed.updated_at = crate::clock::Clock::now(w.clock.as_ref()).to_iso();
    w.github.put_issue(closed);
    w.clock.advance(crate::sync::FOCUSED_MS);
    w.engine.advance(Attention::Focused).await;

    w.clock.advance(60_000);
    assert_eq!(w.engine.advance(Attention::Focused).await.failed, []);

    let id = created_id(&w);
    let added: Vec<String> = w
        .github
        .project_items(&id)
        .into_iter()
        .filter_map(|i| i.content_id)
        .collect();
    assert_eq!(added, ["I_1", "I_2"]);
    assert_eq!(queue_len(&w.engine), 0, "nothing refused");
}

/// Review finding 8: a new Project keeps GitHub's "Item added to project" on (its Status keeps
/// GitHub's ids), so it shows at once that GitHub sets the status of added items, before GitHub
/// answers.
#[tokio::test]
async fn a_new_project_shows_at_once_that_github_sets_the_status_of_added_items() {
    let w = two_repos().await;
    create(&w.engine).unwrap();

    assert!(shown(&w.engine, NEW).unwrap().status_set_by_github);
}

/// Review finding 8: a new Project's open-issue adds are watched once GitHub confirms them, so
/// their first read teaches pard the status GitHub's workflow puts.
#[tokio::test]
async fn a_new_projects_confirmed_adds_are_watched() {
    let w = two_repos().await;
    create(&w.engine).unwrap();
    assert_eq!(w.engine.advance(Attention::Focused).await.failed, []);

    let id = created_id(&w);
    let watched = w
        .engine
        .storage
        .state
        .call(move |c| crate::auto_add::watched(c, &id))
        .unwrap();
    assert_eq!(watched, ["I_1", "I_2", "I_3"]);
}

fn set_readme(engine: &Engine, project_id: &str, readme: &str) -> Result<Changed, ActionError> {
    engine.execute(Action::SetProjectReadme {
        project_id: project_id.into(),
        readme: readme.into(),
    })
}

fn link(engine: &Engine, project_id: &str, repo: RepoRef) -> Result<Changed, ActionError> {
    engine.execute(Action::LinkRepository {
        project_id: project_id.into(),
        repo,
    })
}

fn readme_of(w: &World) -> Option<String> {
    shown(&w.engine, "Q").unwrap().readme
}

/// ADR-0011 decision 9: what the layout read brings of a Project's overview and views reaches the
/// UI through the cache, in GitHub's order, and a restart keeps it.
#[tokio::test]
async fn a_projects_readme_description_and_views_reach_the_ui_from_the_cache() {
    let w = world(1).await;
    let mut imported = project("Q", "imported", vec![]);
    imported.repositories.clear();
    imported.readme = Some("# Overview".into());
    imported.short_description = Some("What this is".into());
    imported.views = vec![
        ProjectView {
            id: "PVTV_2".into(),
            number: 2,
            name: "Board".into(),
            layout: ViewLayout::Board,
            filter: "is:open".into(),
            group_by: vec![],
            vertical_group_by: vec!["Status".into()],
            sort_by: vec![ViewSort {
                field: "Priority".into(),
                descending: true,
            }],
        },
        ProjectView {
            id: "PVTV_1".into(),
            number: 1,
            name: "Plan".into(),
            layout: ViewLayout::Roadmap,
            filter: String::new(),
            group_by: vec!["Cycle".into()],
            vertical_group_by: vec![],
            sort_by: vec![],
        },
    ];
    w.github.put_project(imported.clone());
    w.engine
        .set_sources(Sources {
            repos: vec![repo()],
            projects: vec!["Q".into()],
        })
        .await
        .unwrap();
    assert_eq!(w.engine.advance(Attention::Focused).await.failed, []);

    let engine = open(&w.dir, &w.github, &w.clock);
    let p = shown(&engine, "Q").unwrap();
    assert_eq!(p.readme, imported.readme);
    assert_eq!(p.short_description, imported.short_description);
    assert_eq!(p.views, imported.views);
}

/// The new readme shows at once, is sent once, and after GitHub confirms it nothing reads it
/// again; the items reads that follow keep it (ADR-0005).
#[tokio::test]
async fn a_readme_shows_at_once_and_is_never_read_again_once_confirmed() {
    let w = bare_project().await;
    assert_eq!(readme_of(&w), None);
    let calls = w.github.calls().len();

    let changed = set_readme(&w.engine, "Q", "# Overview").unwrap();

    assert_eq!(changed.projects, ["Q"]);
    assert_eq!(readme_of(&w).as_deref(), Some("# Overview"));
    assert_eq!(
        shown(&w.engine, "Q").unwrap().write,
        Some(ItemWrite::Pending)
    );
    assert_eq!(w.github.calls().len(), calls, "no call yet");

    w.engine.advance(Attention::Focused).await;

    assert_eq!(&w.github.calls()[calls..], ["set_project_readme"]);
    assert_eq!(
        w.github.project_now("Q").unwrap().readme.as_deref(),
        Some("# Overview")
    );
    assert_eq!(shown(&w.engine, "Q").unwrap().write, None);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(
        readme_of(&w).as_deref(),
        Some("# Overview"),
        "GitHub's answer, in the cache, with no read"
    );
    for _ in 0..2 {
        w.clock.advance(10_000);
        let idle = w.engine.advance(Attention::Focused).await;
        assert!(idle.changed.is_empty());
    }
    assert_eq!(&w.github.calls()[calls..], ["set_project_readme"]);
    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(readme_of(&w).as_deref(), Some("# Overview"));
    assert!(!w.github.calls()[calls..].contains(&"read_project"));
}

#[tokio::test]
async fn a_refused_readme_rolls_back_with_githubs_reason_and_an_empty_one_clears_it() {
    let w = bare_project().await;
    set_readme(&w.engine, "Q", "old").unwrap();
    w.engine.advance(Attention::Focused).await;
    w.github
        .fail_next_writes(vec![GithubError::Unexpected("no permission".into())]);

    set_readme(&w.engine, "Q", "new").unwrap();
    assert_eq!(readme_of(&w).as_deref(), Some("new"));
    w.engine.advance(Attention::Focused).await;

    let p = shown(&w.engine, "Q").unwrap();
    assert_eq!(p.readme.as_deref(), Some("old"));
    assert!(
        matches!(&p.write, Some(ItemWrite::Rejected { reason }) if reason.contains("no permission")),
        "{:?}",
        p.write
    );

    set_readme(&w.engine, "Q", "").unwrap();
    assert_eq!(readme_of(&w), None);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(readme_of(&w), None);
    assert_eq!(w.github.project_now("Q").unwrap().readme, None);
}

/// ADR-0011 decisions 2 and 6: a linked repository shows at once, and the next pass queues its
/// open issues for the Project.
#[tokio::test]
async fn linking_a_repository_shows_it_at_once_and_adds_its_open_issues_on_the_next_pass() {
    let w = bare_project().await;
    assert!(shown(&w.engine, "Q").unwrap().repositories.is_empty());
    let calls = w.github.calls().len();

    let changed = link(&w.engine, "Q", repo()).unwrap();

    assert_eq!(changed.projects, ["Q"]);
    let p = shown(&w.engine, "Q").unwrap();
    assert_eq!(p.repositories, [repo()]);
    assert_eq!(p.write, Some(ItemWrite::Pending));
    assert_eq!(w.github.calls().len(), calls, "no call yet");

    w.engine.advance(Attention::Focused).await;

    assert_eq!(calls_since(&w, calls), ["link_repository"]);
    let queued: Vec<String> = crate::replica::write_queue::entries(&w.engine.storage.state)
        .unwrap()
        .iter()
        .map(|e| e.payload.clone())
        .filter(|p| p.contains("add_to_project"))
        .collect();
    assert_eq!(queued.len(), 2, "the adds of I_1 and I_2: {queued:?}");

    w.engine.advance(Attention::Focused).await;

    let added: Vec<String> = w
        .github
        .project_items("Q")
        .into_iter()
        .filter_map(|i| i.content_id)
        .collect();
    assert_eq!(added, ["I_1", "I_2"]);
    let p = shown(&w.engine, "Q").unwrap();
    assert_eq!(p.repositories, [repo()]);
    assert_eq!(p.write, None);
}

#[tokio::test]
async fn a_refused_link_rolls_back_and_adds_nothing() {
    let w = bare_project().await;
    w.github
        .fail_next_writes(vec![GithubError::Unexpected("no permission".into())]);

    link(&w.engine, "Q", repo()).unwrap();
    w.engine.advance(Attention::Focused).await;
    w.engine.advance(Attention::Focused).await;

    let p = shown(&w.engine, "Q").unwrap();
    assert!(p.repositories.is_empty());
    assert!(
        matches!(&p.write, Some(ItemWrite::Rejected { reason }) if reason.contains("no permission")),
        "{:?}",
        p.write
    );
    assert!(w.github.project_items("Q").is_empty());
}

#[tokio::test]
async fn a_readme_or_a_link_of_a_project_not_chosen_queues_nothing() {
    let w = world(1).await;
    assert!(matches!(
        set_readme(&w.engine, "elsewhere", "x"),
        Err(ActionError::ProjectNotChosen(_))
    ));
    assert!(matches!(
        link(&w.engine, "elsewhere", repo()),
        Err(ActionError::ProjectNotChosen(_))
    ));
    assert!(matches!(
        link(&w.engine, "P", RepoRef::new("kuxyy", "")),
        Err(ActionError::Invalid(_))
    ));
    assert_eq!(queue_len(&w.engine), 0);
}
