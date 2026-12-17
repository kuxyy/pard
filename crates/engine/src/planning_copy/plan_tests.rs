//! The rules of the copy, one at a time and mixed (ADR-0012).

use super::plan::*;
use super::project::{ProjectField, ProjectFieldType};
use crate::github::fake::planning::default_statuses;
use crate::github::fake::scenario::{iteration, plain, single_select};
use crate::github::{CopyHead, CopyItem, CopyItemKind, CopyValue};
use crate::model::{Issue, IssueState, RepoRef};
use crate::planning::{
    IssueMilestone, IssuePlanning, IssueStatus, PlanningChange, PlanningField, PlanningOption,
    RepoPlanning, StatusCategory,
};
use crate::releases::RepoMilestone;

fn repo(name: &str) -> RepoRef {
    RepoRef::new("acme", name)
}

fn owned_field(name: &str, options: &[&str]) -> PlanningField {
    PlanningField {
        id: format!("F_{name}"),
        options: options
            .iter()
            .map(|o| PlanningOption {
                id: format!("O_{name}_{o}"),
                name: (*o).into(),
                color: String::new(),
            })
            .collect(),
    }
}

/// What `repo` offers: GitHub's statuses, and Priority and Effort when given.
fn offers(repo: &RepoRef, priority: Option<&[&str]>, effort: Option<&[&str]>) -> RepoPlanning {
    RepoPlanning {
        repo: repo.clone(),
        in_organization: false,
        statuses: default_statuses(),
        priority: priority.map(|o| owned_field("Priority", o)),
        effort: effort.map(|o| owned_field("Effort", o)),
    }
}

fn issue(repo: &RepoRef, number: u64) -> Issue {
    Issue {
        node_id: format!("I_{}_{number}", repo.name),
        repo: repo.clone(),
        number,
        title: format!("Issue {number}"),
        body: String::new(),
        state: IssueState::Open,
        labels: vec![],
        assignees: vec![],
        updated_at: String::new(),
        planning: IssuePlanning::default(),
        sub_issues: vec![],
        blocked_by: vec![],
        write: None,
    }
}

fn item(repo: &RepoRef, number: u64, values: &[(&str, CopyValue)]) -> CopyItem {
    CopyItem {
        kind: CopyItemKind::Issue {
            node_id: format!("I_{}_{number}", repo.name),
            repo: repo.clone(),
            number,
        },
        archived: false,
        values: values
            .iter()
            .map(|(f, v)| ((*f).to_string(), v.clone()))
            .collect(),
    }
}

fn pick(option: &str) -> CopyValue {
    CopyValue::Option(format!("O_{option}"))
}

fn milestone(repo: &RepoRef, number: u64, title: &str) -> RepoMilestone {
    RepoMilestone {
        node_id: format!("MI_{}_{number}", repo.name),
        repo: repo.clone(),
        number,
        title: title.into(),
        description: String::new(),
        state: "open".into(),
        due_on: None,
        open_issues: 0,
        closed_issues: 0,
        updated_at: String::new(),
    }
}

fn head(fields: Vec<ProjectField>) -> CopyHead {
    CopyHead {
        id: "P".into(),
        title: "Roadmap".into(),
        fields,
    }
}

/// A world with one chosen repository `acme/app` that offers everything.
struct World {
    repo: RepoRef,
    fields: Vec<ProjectField>,
    items: Vec<CopyItem>,
    issues: Vec<Issue>,
    definitions: Vec<RepoPlanning>,
    milestones: Vec<RepoMilestone>,
    chosen: Vec<RepoRef>,
    choices: Choices,
}

impl World {
    fn new(fields: Vec<ProjectField>) -> World {
        let repo = repo("app");
        World {
            definitions: vec![offers(
                &repo,
                Some(&["Urgent", "High", "Medium", "Low"]),
                Some(&["S", "M", "L"]),
            )],
            chosen: vec![repo.clone()],
            repo,
            fields,
            items: vec![],
            issues: vec![],
            milestones: vec![],
            choices: Choices::default(),
        }
    }

    /// An issue of the repository with an item that carries `values`.
    fn add(&mut self, number: u64, values: &[(&str, CopyValue)]) -> &mut Issue {
        self.items.push(item(&self.repo, number, values));
        self.issues.push(issue(&self.repo, number));
        self.issues.last_mut().unwrap()
    }

    fn plan(&self) -> Plan {
        plan(
            &head(self.fields.clone()),
            &self.items,
            &self.issues,
            &self.definitions,
            &self.milestones,
            &self.chosen,
            &self.choices,
        )
    }
}

fn left(plan: &Plan, reason: &Reason) -> usize {
    plan.left_out
        .iter()
        .find(|l| &l.reason == reason)
        .map_or(0, |l| l.count)
}

fn changes_of(plan: &Plan, issue: &str) -> Vec<PlanningChange> {
    plan.changes
        .iter()
        .find(|c| c.issue_id == issue)
        .map(|c| c.changes.clone())
        .unwrap_or_default()
}

fn status_fields() -> Vec<ProjectField> {
    vec![single_select(
        "Status",
        &[
            "Backlog",
            "todo",
            "Doing",
            "Done",
            "Won't do",
            "Waiting on legal",
        ],
    )]
}

#[test]
fn an_empty_project_plans_nothing() {
    let world = World::new(status_fields());
    let plan = world.plan();
    assert_eq!(plan.items, 0);
    assert_eq!(plan.issues_changed, 0);
    assert_eq!(plan.counts, FieldCounts::default());
    assert!(plan.changes.is_empty());
    assert!(plan.left_out.is_empty());
    assert_eq!(plan.project_title, "Roadmap");
}

#[test]
fn the_guessed_fields_are_named_by_their_project_name() {
    let world = World::new(vec![
        single_select("Status", &["Todo"]),
        single_select("Prioridade", &["Alta"]),
        iteration("Ciclo", 1),
        plain("Estimate", ProjectFieldType::Number),
    ]);
    let used = world.plan().used;
    assert_eq!(used.status.as_deref(), Some("Status"));
    assert_eq!(used.priority.as_deref(), Some("Prioridade"));
    assert_eq!(used.milestone.as_deref(), Some("Ciclo"));
    assert_eq!(used.estimate.as_deref(), Some("Estimate"));
}

#[test]
fn a_status_goes_to_the_native_status_with_the_same_name_ignoring_case() {
    let mut world = World::new(status_fields());
    world.add(1, &[("F_Status", pick("todo"))]);
    let plan = world.plan();
    assert_eq!(
        changes_of(&plan, "I_app_1"),
        [PlanningChange::Status("Todo".into())],
        "the repository's own spelling"
    );
    assert_eq!(plan.counts.status, 1);
    assert_eq!(plan.issues_changed, 1);
}

#[test]
fn a_status_with_another_name_goes_by_meaning() {
    let mut world = World::new(vec![single_select(
        "Status",
        &["Doing", "A fazer", "Em revisão", "Icebox"],
    )]);
    world.add(1, &[("F_Status", pick("Doing"))]);
    world.add(2, &[("F_Status", pick("A fazer"))]);
    world.add(3, &[("F_Status", pick("Em revisão"))]);
    world.add(4, &[("F_Status", pick("Icebox"))]);
    let plan = world.plan();
    assert_eq!(
        changes_of(&plan, "I_app_1"),
        [PlanningChange::Status("In progress".into())]
    );
    assert_eq!(
        changes_of(&plan, "I_app_2"),
        [PlanningChange::Status("Todo".into())]
    );
    assert_eq!(
        changes_of(&plan, "I_app_3"),
        [PlanningChange::Status("In progress".into())],
        "the first status of its meaning"
    );
    assert!(
        changes_of(&plan, "I_app_4").is_empty(),
        "Backlog is where it already is"
    );
    assert!(plan.left_out.is_empty(), "{:?}", plan.left_out);
    assert_eq!(plan.counts.status, 3);
}

#[test]
fn an_option_with_no_match_is_listed_with_its_count() {
    let mut world = World::new(status_fields());
    world.add(1, &[("F_Status", pick("Waiting on legal"))]);
    world.add(2, &[("F_Status", pick("Waiting on legal"))]);
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(
        plan.left_out,
        [LeftOut {
            reason: Reason::StatusUnmatched {
                option_id: "O_Waiting on legal".into(),
                option: "Waiting on legal".into()
            },
            count: 2
        }]
    );
}

#[test]
fn choices_point_an_unmatched_option_to_a_native_status_or_leave_it_out() {
    let mut world = World::new(status_fields());
    world.add(1, &[("F_Status", pick("Waiting on legal"))]);
    world.choices.status_options.insert(
        "O_Waiting on legal".into(),
        StatusPick::Native("in review".into()),
    );
    let plan = world.plan();
    assert_eq!(
        changes_of(&plan, "I_app_1"),
        [PlanningChange::Status("In review".into())]
    );

    world
        .choices
        .status_options
        .insert("O_Waiting on legal".into(), StatusPick::Skip);
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(
        left(
            &plan,
            &Reason::StatusSkipped {
                option: "Waiting on legal".into()
            }
        ),
        1
    );

    world.choices.status_options.insert(
        "O_Waiting on legal".into(),
        StatusPick::Native("Nonexistent".into()),
    );
    let plan = world.plan();
    assert_eq!(
        left(
            &plan,
            &Reason::StatusUnmatched {
                option_id: "O_Waiting on legal".into(),
                option: "Waiting on legal".into()
            }
        ),
        1,
        "a native status the repository lacks is still unmatched"
    );
}

#[test]
fn the_copy_never_closes_an_issue() {
    let mut world = World::new(status_fields());
    world.add(1, &[("F_Status", pick("Done"))]);
    world.add(2, &[("F_Status", pick("Won't do"))]);
    world.add(3, &[("F_Status", pick("Done"))]);
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(
        left(
            &plan,
            &Reason::WouldClose {
                option: "Done".into()
            }
        ),
        2
    );
    assert_eq!(
        left(
            &plan,
            &Reason::WouldClose {
                option: "Won't do".into()
            }
        ),
        1
    );
}

#[test]
fn a_choice_that_points_to_a_closing_status_is_still_left_out() {
    let mut world = World::new(status_fields());
    world.add(1, &[("F_Status", pick("Waiting on legal"))]);
    world.choices.status_options.insert(
        "O_Waiting on legal".into(),
        StatusPick::Native("Not planned".into()),
    );
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(
        left(
            &plan,
            &Reason::WouldClose {
                option: "Waiting on legal".into()
            }
        ),
        1
    );
}

#[test]
fn a_status_is_copied_only_onto_an_open_issue_still_in_backlog_or_with_none() {
    let mut world = World::new(status_fields());
    world.add(1, &[("F_Status", pick("Doing"))]).planning.status = Some(IssueStatus {
        name: "Backlog".into(),
        category: StatusCategory::Backlog,
    });
    world.add(2, &[("F_Status", pick("Doing"))]);
    world.add(3, &[("F_Status", pick("Doing"))]).planning.status = Some(IssueStatus {
        name: "Todo".into(),
        category: StatusCategory::Planned,
    });
    let closed = world.add(4, &[("F_Status", pick("Doing"))]);
    closed.state = IssueState::Closed;
    closed.planning.status = Some(IssueStatus {
        name: "Done".into(),
        category: StatusCategory::Completed,
    });
    let plan = world.plan();
    let changed: Vec<&str> = plan.changes.iter().map(|c| c.issue_id.as_str()).collect();
    assert_eq!(changed, ["I_app_1", "I_app_2"]);
    assert_eq!(
        left(
            &plan,
            &Reason::AlreadyPlanned {
                field: PlannedField::Status
            }
        ),
        1
    );
    assert_eq!(left(&plan, &Reason::IssueClosed), 1);
}

#[test]
fn a_priority_goes_to_the_owners_option_by_name_ignoring_case() {
    let mut world = World::new(vec![single_select("Priority", &["HIGH", "Someday"])]);
    world.add(1, &[("F_Priority", pick("HIGH"))]);
    let plan = world.plan();
    assert_eq!(
        changes_of(&plan, "I_app_1"),
        [PlanningChange::Priority(Some("High".into()))]
    );
    assert_eq!(plan.counts.priority, 1);
}

#[test]
fn a_priority_goes_by_level_when_no_name_matches() {
    let mut world = World::new(vec![single_select("Priority", &["P0", "P1", "P2", "P3"])]);
    world.add(1, &[("F_Priority", pick("P0"))]);
    world.add(2, &[("F_Priority", pick("P1"))]);
    world.add(3, &[("F_Priority", pick("P2"))]);
    world.add(4, &[("F_Priority", pick("P3"))]);
    let plan = world.plan();
    let names: Vec<_> = (1..=4)
        .map(|n| changes_of(&plan, &format!("I_app_{n}")))
        .collect();
    assert_eq!(
        names,
        [
            vec![PlanningChange::Priority(Some("Urgent".into()))],
            vec![PlanningChange::Priority(Some("High".into()))],
            vec![PlanningChange::Priority(Some("Medium".into()))],
            vec![PlanningChange::Priority(Some("Low".into()))],
        ]
    );
}

#[test]
fn a_priority_level_the_owner_lacks_is_unmatched() {
    let mut world = World::new(vec![single_select("Priority", &["Urgent", "Medium"])]);
    world.definitions = vec![offers(&world.repo, Some(&["High", "Low"]), None)];
    world.add(1, &[("F_Priority", pick("Urgent"))]);
    world.add(2, &[("F_Priority", pick("Medium"))]);
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(
        left(
            &plan,
            &Reason::PriorityUnmatched {
                option_id: "O_Medium".into(),
                option: "Medium".into()
            }
        ),
        1
    );
}

#[test]
fn two_owners_with_different_priority_options_each_get_their_own() {
    let mut world = World::new(vec![single_select("Priority", &["Urgent", "Low"])]);
    let other = RepoRef::new("globex", "api");
    world.definitions = vec![
        offers(&world.repo, Some(&["Urgent", "Low"]), None),
        offers(&other, Some(&["P0", "P1", "P3"]), None),
    ];
    world.chosen.push(other.clone());
    world.add(1, &[("F_Priority", pick("Urgent"))]);
    world
        .items
        .push(item(&other, 7, &[("F_Priority", pick("Urgent"))]));
    world.issues.push(issue(&other, 7));
    let plan = world.plan();
    assert_eq!(
        changes_of(&plan, "I_app_1"),
        [PlanningChange::Priority(Some("Urgent".into()))]
    );
    assert_eq!(
        changes_of(&plan, "I_api_7"),
        [PlanningChange::Priority(Some("P0".into()))],
        "Urgent is P0 for the owner who calls it so"
    );
}

#[test]
fn an_owner_without_a_priority_field_is_said_once_with_the_count() {
    let mut world = World::new(vec![single_select("Priority", &["High"])]);
    let bare = RepoRef::new("globex", "api");
    let bare2 = RepoRef::new("globex", "web");
    world.definitions = vec![
        offers(&world.repo, Some(&["High"]), None),
        offers(&bare, None, None),
        offers(&bare2, None, None),
    ];
    world.chosen.extend([bare.clone(), bare2.clone()]);
    world.add(1, &[("F_Priority", pick("High"))]);
    for (repo, n) in [(&bare, 1), (&bare, 2), (&bare2, 3)] {
        world
            .items
            .push(item(repo, n, &[("F_Priority", pick("High"))]));
        world.issues.push(issue(repo, n));
    }
    let plan = world.plan();
    assert_eq!(plan.counts.priority, 1);
    let owners: Vec<_> = plan
        .left_out
        .iter()
        .filter(|l| matches!(l.reason, Reason::NoPriorityField { .. }))
        .collect();
    assert_eq!(owners.len(), 1, "once per owner: {owners:?}");
    assert_eq!(owners[0].count, 3);
    assert_eq!(
        owners[0].reason,
        Reason::NoPriorityField {
            owner: "globex".into()
        }
    );
}

#[test]
fn what_is_already_planned_wins_for_priority_effort_and_milestone() {
    let mut world = World::new(vec![
        single_select("Priority", &["High"]),
        single_select("Size", &["S"]),
        iteration("Sprint", 1),
    ]);
    world.milestones = vec![milestone(&world.repo, 1, "It 1")];
    let values = [
        ("F_Priority", pick("High")),
        ("F_Size", pick("S")),
        ("F_Sprint", CopyValue::Iteration("It 1".into())),
    ];
    let planned = world.add(1, &values);
    planned.planning.priority = Some("Low".into());
    planned.planning.effort = Some("L".into());
    planned.planning.milestone = Some(IssueMilestone {
        number: 9,
        title: "v9".into(),
    });
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    for field in [
        PlannedField::Priority,
        PlannedField::Effort,
        PlannedField::Milestone,
    ] {
        assert_eq!(
            left(&plan, &Reason::AlreadyPlanned { field }),
            1,
            "{field:?}"
        );
    }
}

#[test]
fn an_iteration_goes_only_to_an_existing_milestone_of_the_same_title_ignoring_case() {
    let mut world = World::new(vec![iteration("Sprint", 3)]);
    world.milestones = vec![milestone(&world.repo, 4, "IT 1")];
    world.add(1, &[("F_Sprint", CopyValue::Iteration("it 1".into()))]);
    world.add(2, &[("F_Sprint", CopyValue::Iteration("It 2".into()))]);
    world.add(3, &[("F_Sprint", CopyValue::Iteration("It 2".into()))]);
    let plan = world.plan();
    assert_eq!(
        changes_of(&plan, "I_app_1"),
        [PlanningChange::Milestone(Some("IT 1".into()))],
        "the milestone's own title"
    );
    assert_eq!(plan.counts.milestone, 1);
    assert_eq!(
        left(
            &plan,
            &Reason::NoMilestone {
                title: "It 2".into(),
                repo: "acme/app".into()
            }
        ),
        2
    );
}

#[test]
fn a_milestone_of_another_repository_does_not_count() {
    let mut world = World::new(vec![iteration("Sprint", 1)]);
    world.milestones = vec![milestone(&repo("other"), 1, "It 1")];
    world.add(1, &[("F_Sprint", CopyValue::Iteration("It 1".into()))]);
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(plan.counts.milestone, 0);
}

#[test]
fn a_milestone_like_single_select_is_read_by_its_option_name() {
    let mut world = World::new(vec![single_select("Milestone", &["v1", "v2"])]);
    world.milestones = vec![milestone(&world.repo, 1, "v1")];
    world.add(1, &[("F_Milestone", pick("v1"))]);
    let plan = world.plan();
    assert_eq!(
        changes_of(&plan, "I_app_1"),
        [PlanningChange::Milestone(Some("v1".into()))]
    );
}

#[test]
fn a_number_estimate_is_counted_and_not_copied() {
    let mut world = World::new(vec![plain("Estimate", ProjectFieldType::Number)]);
    world.add(1, &[("F_Estimate", CopyValue::Number(3.0))]);
    world.add(2, &[("F_Estimate", CopyValue::Number(5.0))]);
    world.add(3, &[]);
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(left(&plan, &Reason::NumberEstimate), 2);
}

#[test]
fn a_select_estimate_goes_to_the_owners_effort_by_exact_name() {
    let mut world = World::new(vec![single_select("Size", &["s", "XL"])]);
    world.add(1, &[("F_Size", pick("s"))]);
    world.add(2, &[("F_Size", pick("XL"))]);
    let plan = world.plan();
    assert_eq!(
        changes_of(&plan, "I_app_1"),
        [PlanningChange::Effort(Some("S".into()))]
    );
    assert_eq!(plan.counts.effort, 1);
    assert_eq!(
        left(
            &plan,
            &Reason::EffortUnmatched {
                option_id: "O_XL".into(),
                option: "XL".into()
            }
        ),
        1
    );
}

#[test]
fn an_owner_without_an_effort_field_is_said_with_the_count() {
    let mut world = World::new(vec![single_select("Size", &["S"])]);
    world.definitions = vec![offers(&world.repo, None, None)];
    world.add(1, &[("F_Size", pick("S"))]);
    let plan = world.plan();
    assert_eq!(
        left(
            &plan,
            &Reason::NoEffortField {
                owner: "acme".into()
            }
        ),
        1
    );
}

#[test]
fn pull_requests_and_drafts_are_ignored_with_one_count() {
    let mut world = World::new(status_fields());
    world.items.push(CopyItem {
        kind: CopyItemKind::PullRequest,
        archived: false,
        values: vec![("F_Status".into(), pick("Doing"))],
    });
    world.items.push(CopyItem {
        kind: CopyItemKind::Draft,
        archived: false,
        values: vec![("F_Status".into(), pick("Doing"))],
    });
    let plan = world.plan();
    assert_eq!(plan.items, 2);
    assert_eq!(left(&plan, &Reason::NotAnIssue), 2);
    assert!(plan.changes.is_empty());
}

#[test]
fn an_archived_item_is_not_copied() {
    let mut world = World::new(status_fields());
    world.add(1, &[("F_Status", pick("Doing"))]);
    world.items[0].archived = true;
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(left(&plan, &Reason::Archived), 1);
}

#[test]
fn issues_of_repositories_not_chosen_are_counted_by_repository() {
    let mut world = World::new(status_fields());
    let docs = RepoRef::new("acme", "docs");
    for n in 1..=3 {
        world
            .items
            .push(item(&docs, n, &[("F_Status", pick("Doing"))]));
    }
    world
        .items
        .push(item(&RepoRef::new("acme", "site"), 1, &[]));
    let plan = world.plan();
    assert_eq!(
        left(
            &plan,
            &Reason::NotChosen {
                repo: "acme/docs".into()
            }
        ),
        3
    );
    assert_eq!(
        left(
            &plan,
            &Reason::NotChosen {
                repo: "acme/site".into()
            }
        ),
        1
    );
}

#[test]
fn a_chosen_issue_pard_has_not_read_yet_is_counted() {
    let mut world = World::new(status_fields());
    world
        .items
        .push(item(&world.repo.clone(), 9, &[("F_Status", pick("Doing"))]));
    let plan = world.plan();
    assert_eq!(left(&plan, &Reason::NotInCache), 1);
}

#[test]
fn a_chosen_repository_whose_options_are_unread_is_said() {
    let mut world = World::new(status_fields());
    world.definitions.clear();
    world.add(1, &[("F_Status", pick("Doing"))]);
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(
        left(
            &plan,
            &Reason::NoDefinitions {
                repo: "acme/app".into()
            }
        ),
        1
    );
}

#[test]
fn a_kind_turned_off_copies_nothing_but_keeps_its_field_named() {
    let mut world = World::new(vec![
        single_select("Status", &["Doing"]),
        single_select("Priority", &["High"]),
    ]);
    world.add(
        1,
        &[("F_Status", pick("Doing")), ("F_Priority", pick("High"))],
    );
    world.choices.status = false;
    let plan = world.plan();
    assert_eq!(
        changes_of(&plan, "I_app_1"),
        [PlanningChange::Priority(Some("High".into()))]
    );
    assert_eq!(plan.used.status.as_deref(), Some("Status"));

    world.choices.priority = false;
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(plan.issues_changed, 0);
    assert_eq!(plan.used.priority.as_deref(), Some("Priority"));
}

#[test]
fn every_kind_can_be_turned_off_alone() {
    let fields = vec![
        single_select("Status", &["Doing"]),
        single_select("Priority", &["High"]),
        iteration("Sprint", 1),
        single_select("Size", &["L"]),
    ];
    let values = [
        ("F_Status", pick("Doing")),
        ("F_Priority", pick("High")),
        ("F_Sprint", CopyValue::Iteration("It 1".into())),
        ("F_Size", pick("L")),
    ];
    let count_with = |off: fn(&mut Choices)| {
        let mut world = World::new(fields.clone());
        world.milestones = vec![milestone(&world.repo, 1, "It 1")];
        world.add(1, &values);
        off(&mut world.choices);
        world
            .plan()
            .changes
            .iter()
            .map(|c| c.changes.len())
            .sum::<usize>()
    };
    assert_eq!(count_with(|_| {}), 4);
    assert_eq!(count_with(|c| c.status = false), 3);
    assert_eq!(count_with(|c| c.priority = false), 3);
    assert_eq!(count_with(|c| c.milestone = false), 3);
    assert_eq!(count_with(|c| c.estimate = false), 3);
}

#[test]
fn a_project_without_a_kind_names_none_for_it() {
    let world = World::new(vec![single_select("Status", &["Doing"])]);
    let used = world.plan().used;
    assert_eq!(used.status.as_deref(), Some("Status"));
    assert_eq!(
        (used.priority, used.milestone, used.estimate),
        (None, None, None)
    );
}

#[test]
fn an_item_with_no_value_for_a_field_asks_nothing_of_it() {
    let mut world = World::new(status_fields());
    world.add(1, &[]);
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert!(plan.left_out.is_empty());
}

#[test]
fn every_field_of_one_issue_is_one_issue_changed() {
    let mut world = World::new(vec![
        single_select("Status", &["Doing"]),
        single_select("Priority", &["High"]),
        iteration("Sprint", 1),
    ]);
    world.milestones = vec![milestone(&world.repo, 1, "It 1")];
    world.add(
        1,
        &[
            ("F_Status", pick("Doing")),
            ("F_Priority", pick("High")),
            ("F_Sprint", CopyValue::Iteration("It 1".into())),
        ],
    );
    world.add(2, &[("F_Priority", pick("High"))]);
    let plan = world.plan();
    assert_eq!(plan.issues_changed, 2);
    assert_eq!(
        plan.counts,
        FieldCounts {
            status: 1,
            priority: 2,
            effort: 0,
            milestone: 1
        }
    );
}

#[test]
fn planning_again_over_the_result_changes_nothing() {
    let mut world = World::new(vec![
        single_select("Status", &["Doing", "Done"]),
        single_select("Priority", &["High"]),
    ]);
    world.add(
        1,
        &[("F_Status", pick("Doing")), ("F_Priority", pick("High"))],
    );
    world.add(
        2,
        &[("F_Status", pick("Done")), ("F_Priority", pick("High"))],
    );
    let first = world.plan();
    assert_eq!(first.issues_changed, 2);
    // What the copy writes shows on the issues, as the overlay shows it.
    for change in &first.changes {
        let issue = world
            .issues
            .iter_mut()
            .find(|i| i.node_id == change.issue_id)
            .unwrap();
        for c in &change.changes {
            match c {
                PlanningChange::Status(name) => {
                    issue.planning.status = Some(IssueStatus {
                        name: name.clone(),
                        category: StatusCategory::Started,
                    });
                }
                PlanningChange::Priority(name) => issue.planning.priority.clone_from(name),
                _ => {}
            }
        }
    }
    let second = world.plan();
    assert_eq!(second.issues_changed, 0);
    assert!(second.changes.is_empty());
}

#[test]
fn a_status_whose_meaning_is_done_is_left_out_too() {
    let mut world = World::new(vec![single_select("Status", &["Shipped"])]);
    world.add(1, &[("F_Status", pick("Shipped"))]);
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert_eq!(
        left(
            &plan,
            &Reason::WouldClose {
                option: "Shipped".into()
            }
        ),
        1
    );
}

#[test]
fn a_value_of_another_kind_than_the_field_is_not_an_option() {
    let mut world = World::new(status_fields());
    world.add(1, &[("F_Status", CopyValue::Number(1.0))]);
    let plan = world.plan();
    assert!(plan.changes.is_empty());
    assert!(plan.left_out.is_empty());
}
