//! The unified simulated day (AGENTS.md: "A simulated day stays under 30% of each rate limit"):
//! every Reader at once over 10 repositories and a Project, 8 focused hours then 16 in the
//! background, with the user's writes, against `FakeGithub`.
//!
//! Per-milestone days already exist (issues in the Scheduler, PRs in `tests/prs.rs`, Actions in
//! `actions/tests.rs`). Only this one adds them up: REST and GraphQL in every rolling minute and
//! hour, writes per minute and hour, and the freshness each milestone promises while all the
//! other Readers compete for the same minute.

#![allow(clippy::unwrap_used, reason = "integration test")]

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use engine::actions::{RerunMode, RunConclusion, RunStatus, Workflow, WorkflowRun, WorkflowState};
use engine::clock::{Clock, FakeClock, Timestamp};
use engine::github::{FakeGithub, Usage};
use engine::inbox::RemoteNotification;
use engine::model::{IssueState, RemoteIssue, RemoteProject, RemoteProjectItem, RepoRef};
use engine::pard_projects::{PardProjectDraft, ProjectIcon, ProjectSource};
use engine::prs::{
    ActionsJobRef, CheckContext, CheckKind, CheckRetryCapability, CheckRollupState, CheckStepInfo,
    FailedStep, MergeEligibility, MergeMethod, PrAuthor, PrGroup, PrState, RemotePullRequest,
    ReviewDecision, check_run_context_key, pr_group,
};
use engine::releases::{RemoteRelease, RepoMilestone, Tag};
use engine::{Action, Attention, Config, Deps, Engine, Sources, SyncTarget};

/// 2026-12-12T00:00:00Z.
const START: Timestamp = Timestamp(1_797_033_600_000);
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const REPOS: usize = 10;
const ISSUES_PER_REPO: u64 = 20;
const PROJECT: &str = "PVT_day";

/// 30% of GitHub's hourly 5,000 REST requests and 5,000 GraphQL points.
const HOUR_TARGET: u32 = 1_500;
/// The Budget's share of GitHub's per-minute secondary limits (900 REST, 2,000 GraphQL).
const REST_MINUTE_SHARE: u32 = 450;
const GRAPHQL_MINUTE_SHARE: u32 = 1_000;
/// 30% of GitHub's content-creation limits of 80 a minute and 500 an hour.
const WRITES_PER_MINUTE: usize = 24;
const WRITES_PER_HOUR: usize = 150;

const WRITES: [&str; 6] = [
    "add_comment",
    "mark_notification_read",
    "set_pr_draft",
    "rerun_workflow_run",
    "rerun_failed_actions_jobs",
    "add_to_project",
];

fn repo(i: usize) -> RepoRef {
    RepoRef::new("kuxyy", &format!("day-{i}"))
}

fn iso(ms: i64) -> String {
    Timestamp(ms).to_iso()
}

fn issue(i: usize, n: u64, title: &str, at: i64) -> RemoteIssue {
    RemoteIssue {
        node_id: format!("I_{i}_{n}"),
        repo: repo(i),
        number: n,
        title: title.into(),
        body: String::new(),
        state: IssueState::Open,
        labels: Vec::new(),
        assignees: Vec::new(),
        updated_at: iso(at),
        planning: Default::default(),
    }
}

fn pr(i: usize) -> RemotePullRequest {
    let at = iso(START.0 - HOUR);
    RemotePullRequest {
        node_id: format!("PR_{i}"),
        repo: repo(i),
        repo_id: format!("R_{i}"),
        number: 100,
        title: format!("Agent change {i}"),
        body: String::new(),
        author: PrAuthor {
            login: "codex-bot".into(),
            avatar_url: String::new(),
            is_bot: true,
        },
        labels: Vec::new(),
        state: PrState::Open,
        is_draft: false,
        head_oid: format!("head_{i}"),
        head_ref_name: format!("agent/{i}"),
        head_ref_id: Some(format!("REF_{i}")),
        head_repo: Some(repo(i)),
        head_repo_id: Some(format!("R_{i}")),
        base_ref_name: "main".into(),
        is_head_default_branch: false,
        head_branch_deleted: false,
        default_merge_method: MergeMethod::Squash,
        review_decision: ReviewDecision::None,
        requested_reviewers: Vec::new(),
        check_rollup: CheckRollupState::Pending,
        merge_eligibility: MergeEligibility::Mergeable,
        closing_issue_ids: Vec::new(),
        url: format!("https://github.com/kuxyy/day-{i}/pull/100"),
        created_at: at.clone(),
        updated_at: at,
        merged_at: None,
        closed_at: None,
    }
}

fn failing_check(i: usize, at: i64) -> CheckContext {
    CheckContext {
        repo: repo(i),
        head_oid: format!("head_{i}"),
        context_key: check_run_context_key("5000"),
        kind: CheckKind::CheckRun,
        name: "CI / test".into(),
        status: "completed".into(),
        conclusion: "failure".into(),
        details_url: None,
        provider: "GitHub Actions".into(),
        check_run_id: Some(5_000),
        check_suite_id: Some(6_000),
        // An Actions job, so its failed steps are looked up: once, not at every head-check read.
        actions_job: Some(ActionsJobRef {
            repo: repo(i),
            run_id: 2_000 + i as u64,
            job_id: 5_000,
            check_suite_id: Some(6_000),
        }),
        step_info: CheckStepInfo::Pending,
        retry_capability: CheckRetryCapability::Unsupported,
        updated_at: iso(at),
        started_at: None,
        completed_at: None,
    }
}

fn run(
    i: usize,
    id: u64,
    status: RunStatus,
    conclusion: Option<RunConclusion>,
    at: i64,
) -> WorkflowRun {
    WorkflowRun {
        id,
        node_id: format!("WR_{id}"),
        repo: repo(i),
        workflow_id: 10,
        workflow_name: "CI".into(),
        name: "CI".into(),
        run_number: id,
        attempt: 1,
        status,
        conclusion,
        head_sha: format!("head_{i}"),
        head_branch: "main".into(),
        event: "push".into(),
        actor_login: "codex-bot".into(),
        actor_avatar_url: String::new(),
        html_url: String::new(),
        created_at: iso(START.0 - HOUR),
        started_at: Some(iso(START.0 - HOUR)),
        updated_at: iso(at),
        completed_at: status.is_completed().then(|| iso(at)),
        last_transition_at: 0,
        last_active_observed_at: None,
    }
}

fn notification(id: u64, i: usize, at: i64) -> RemoteNotification {
    RemoteNotification {
        thread_id: id.to_string(),
        repo: repo(i),
        repo_id: Some(format!("R_{i}")),
        reason: "mention".into(),
        subject_type: "Issue".into(),
        subject_title: format!("Thread {id}"),
        subject_url: Some(format!(
            "https://api.github.com/repos/kuxyy/day-{i}/issues/1"
        )),
        latest_comment_url: None,
        subject_id: None,
        subject_number: Some(1),
        unread: true,
        updated_at: iso(at),
        last_read_at: None,
    }
}

fn load(github: &FakeGithub) {
    let earlier = START.0 - HOUR;
    github.put_project(RemoteProject {
        id: PROJECT.into(),
        title: "Day".into(),
        fields: Vec::new(),
        repositories: (0..REPOS).map(repo).collect(),
        workflows: Vec::new(),
        url: String::new(),
        readme: None,
        short_description: None,
        views: vec![],
    });
    for i in 0..REPOS {
        github.put_repo(repo(i));
        for n in 1..=ISSUES_PER_REPO {
            github.put_issue(issue(i, n, &format!("Issue {n}"), earlier));
            github.put_project_item(RemoteProjectItem {
                node_id: format!("PVTI_{i}_{n}"),
                project_id: PROJECT.into(),
                content_id: Some(format!("I_{i}_{n}")),
                fields: BTreeMap::new(),
                updated_at: iso(earlier),
            });
        }
        github.put_pr(pr(i));
        github.put_workflow(Workflow {
            id: 10,
            node_id: format!("W_{i}"),
            repo: repo(i),
            name: "CI".into(),
            path: ".github/workflows/ci.yml".into(),
            state: WorkflowState::Active,
            dispatchable: false,
            html_url: String::new(),
            updated_at: iso(earlier),
        });
        github.put_run(run(
            i,
            1_000 + i as u64,
            RunStatus::InProgress,
            None,
            earlier,
        ));
        github.put_run(run(
            i,
            2_000 + i as u64,
            RunStatus::Completed,
            Some(RunConclusion::Failure),
            earlier,
        ));
        github.put_release(RemoteRelease {
            node_id: format!("RE_{i}"),
            database_id: 300 + i as u64,
            repo: repo(i),
            tag_name: "v1.0.0".into(),
            target_commitish: "main".into(),
            name: "v1.0.0".into(),
            body: String::new(),
            draft: false,
            prerelease: false,
            author_login: "kuxyy".into(),
            author_avatar_url: String::new(),
            created_at: iso(earlier),
            published_at: Some(iso(earlier)),
            updated_at: iso(earlier),
            html_url: String::new(),
        });
        for (name, oid) in [("v1.0.0", "aaa"), ("v1.1.0", "bbb")] {
            github.put_tag(Tag {
                repo: repo(i),
                name: name.into(),
                commit_oid: format!("{oid}{i}"),
            });
        }
        github.put_milestone(RepoMilestone {
            node_id: format!("MI_{i}"),
            repo: repo(i),
            number: 1,
            title: "v1.1.0".into(),
            description: String::new(),
            state: "open".into(),
            due_on: None,
            open_issues: 3,
            closed_issues: 2,
            updated_at: iso(earlier),
        });
    }
    for id in 1..=30 {
        github.put_notification(notification(id, id as usize % REPOS, earlier));
    }
}

/// When a change made on GitHub at `made` first showed in the snapshot.
#[derive(Default)]
struct Freshness {
    made: Option<i64>,
    seen: Option<i64>,
}

impl Freshness {
    fn observe(&mut self, now: i64, visible: bool) {
        if self.made.is_some() && self.seen.is_none() && visible {
            self.seen = Some(now);
        }
    }

    fn delay(&self, what: &str) -> i64 {
        let (Some(made), Some(seen)) = (self.made, self.seen) else {
            panic!("{what} was never seen");
        };
        seen - made
    }
}

#[tokio::test]
async fn a_day_with_every_reader_over_ten_repositories_stays_under_thirty_percent() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.set_clock(clock.clone());
    load(&github);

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
    engine.viewer().await.unwrap();
    engine
        .set_sources(Sources {
            repos: (0..REPOS).map(repo).collect(),
            projects: vec![PROJECT.into()],
        })
        .await
        .unwrap();
    engine.set_known_agents(vec!["codex-bot".into()]).await;
    // Project sync (ADR-0013): the pard projects live in a private repository, and the user
    // renames one every 20 minutes while focused.
    let data = RepoRef::new("kuxyy", "pard-data");
    github.put_file_repo(data.clone(), true);
    engine
        .enable_project_sync(SyncTarget::Existing(data.clone()))
        .await
        .unwrap();
    let project_id = engine
        .save_pard_project(PardProjectDraft {
            id: None,
            name: "Backend 0".into(),
            icon: ProjectIcon::Cube,
            sources: vec![ProjectSource {
                repo: repo(0),
                label: None,
            }],
        })
        .unwrap()
        .id;
    let mut project_edits = 0u32;
    let mut next_project_edit = START.0 + 15 * MINUTE;

    let day_end = START.0 + 24 * HOUR;
    let focused_until = START.0 + 8 * HOUR;
    // (time, spent, writes) per `advance`, for the rolling windows.
    let mut log: VecDeque<(i64, Usage, usize)> = VecDeque::new();
    let mut peak_hour = Usage::NONE;
    let mut peak_minute = Usage::NONE;
    let (mut peak_writes_minute, mut peak_writes_hour, mut total_writes) = (0, 0, 0);
    let mut failures = Vec::new();

    let mut agent_edit = Freshness::default();
    let mut check_failure = Freshness::default();
    let mut run_change = Freshness::default();
    let mut next_user_write = START.0 + 10 * MINUTE;
    let mut user_writes_queued = 0u32;
    let mut notification_id = 100u64;
    let mut next_notification = START.0 + HOUR;

    while clock.now().0 < day_end {
        let now = clock.now().0;
        let attention = if now < focused_until {
            Attention::Focused
        } else {
            Attention::Background
        };

        // Changes made on GitHub by others, once each, while focused, at awkward moments.
        if agent_edit.made.is_none() && now >= START.0 + HOUR + 7_000 {
            github.put_issue(issue(3, 5, "Edited by an agent", now));
            agent_edit.made = Some(now);
        }
        if check_failure.made.is_none() && now >= START.0 + 2 * HOUR + 13_000 {
            let mut failing = pr(0);
            failing.check_rollup = CheckRollupState::Failure;
            github.put_pr(failing);
            github.put_pr_checks(repo(0), "head_0", vec![failing_check(0, now)]);
            github.put_actions_job_steps(
                5_000,
                vec![FailedStep {
                    name: "Run cargo test".into(),
                    number: 4,
                    conclusion: "failure".into(),
                }],
            );
            check_failure.made = Some(now);
        }
        if run_change.made.is_none() && now >= START.0 + 3 * HOUR + 3_000 {
            github.put_run(run(
                1,
                1_001,
                RunStatus::Completed,
                Some(RunConclusion::Success),
                now,
            ));
            run_change.made = Some(now);
        }
        // A new thread every hour, so notifications are not all 304s.
        if now >= next_notification {
            notification_id += 1;
            github.put_notification(notification(notification_id, 0, now));
            next_notification += HOUR;
        }

        if now < focused_until && now >= next_project_edit {
            project_edits += 1;
            engine
                .save_pard_project(PardProjectDraft {
                    id: Some(project_id.clone()),
                    name: format!("Backend {project_edits}"),
                    icon: ProjectIcon::Cube,
                    sources: vec![ProjectSource {
                        repo: repo(0),
                        label: None,
                    }],
                })
                .unwrap();
            next_project_edit += 20 * MINUTE;
        }

        // The user's own writes while focused: one every 20 minutes, in turn.
        if now < focused_until && now >= next_user_write {
            let i = (user_writes_queued as usize) % REPOS;
            let queued = match user_writes_queued % 4 {
                0 => engine.execute(Action::PostComment {
                    issue_id: format!("I_{i}_1"),
                    local_id: format!("pending:day-{user_writes_queued}"),
                    body: "Checked.".into(),
                }),
                1 => engine.execute(Action::MarkInboxRead {
                    key: (u64::from(user_writes_queued) % 30 + 1).to_string(),
                    observed_revision: iso(START.0 - HOUR),
                }),
                2 => engine.execute(Action::SetPrDraft {
                    pr_id: format!("PR_{}", i.clamp(1, REPOS - 1)),
                    is_draft: (user_writes_queued / 4).is_multiple_of(2),
                }),
                _ => engine
                    .rerun_workflow_run(repo(i), 2_000 + i as u64, 1, RerunMode::FailedJobs)
                    .map(|(_, changed)| changed),
            };
            if let Err(error) = queued {
                failures.push(format!("write {user_writes_queued}: {error}"));
            }
            user_writes_queued += 1;
            next_user_write += 20 * MINUTE;
        }

        let before = github.calls_len();
        let adv = engine.advance(attention).await;
        let writes = github.count_calls_since(before, |c| WRITES.contains(&c));
        total_writes += writes;
        if !adv.failed.is_empty() {
            failures.push(format!("{}: {:?}", iso(now), adv.failed));
        }

        let snap = engine.snapshot().unwrap();
        agent_edit.observe(
            now,
            snap.issues
                .iter()
                .any(|i| i.node_id == "I_3_5" && i.title == "Edited by an agent"),
        );
        check_failure.observe(
            now,
            snap.pull_requests
                .iter()
                .any(|p| p.node_id == "PR_0" && pr_group(p) == Some(PrGroup::ChecksFailed)),
        );
        run_change.observe(
            now,
            snap.actions_runs
                .iter()
                .any(|r| r.id == 1_001 && r.status == RunStatus::Completed),
        );

        log.push_back((now, adv.spent, writes));
        while log.front().is_some_and(|(t, _, _)| now - *t >= HOUR) {
            log.pop_front();
        }
        let sum = |window: i64| {
            log.iter()
                .filter(|(t, _, _)| now - *t < window)
                .fold((Usage::NONE, 0), |(u, w), (_, spent, writes)| {
                    (u.plus(*spent), w + writes)
                })
        };
        let (hour, writes_hour) = sum(HOUR);
        let (minute, writes_minute) = sum(MINUTE);
        peak_hour.rest_requests = peak_hour.rest_requests.max(hour.rest_requests);
        peak_hour.graphql_points = peak_hour.graphql_points.max(hour.graphql_points);
        peak_minute.rest_requests = peak_minute.rest_requests.max(minute.rest_requests);
        peak_minute.graphql_points = peak_minute.graphql_points.max(minute.graphql_points);
        peak_writes_hour = peak_writes_hour.max(writes_hour);
        peak_writes_minute = peak_writes_minute.max(writes_minute);

        let next = adv.next_wake.0.clamp(now + 1_000, day_end.max(now + 1_000));
        clock.advance(next - now);
    }

    let mut by_name: BTreeMap<&str, usize> = BTreeMap::new();
    for name in github.calls() {
        *by_name.entry(name).or_default() += 1;
    }
    println!("calls by name: {by_name:?}");
    println!(
        "unified day: peak hour {peak_hour:?}, peak minute {peak_minute:?}, writes {total_writes} \
         (peak {peak_writes_minute}/min, {peak_writes_hour}/h); agent edit {} ms, failing check \
         {} ms, run change {} ms",
        agent_edit.delay("the agent edit"),
        check_failure.delay("the failing check"),
        run_change.delay("the run change"),
    );
    assert_eq!(failures, Vec::<String>::new(), "no read or write failed");
    assert_eq!(
        by_name.get("read_actions_job_steps"),
        Some(&1),
        "the failing check's steps are read once, not at every 50 s head-check read"
    );
    assert_eq!(user_writes_queued, 24, "eight focused hours of user writes");
    assert_eq!(project_edits, 24, "eight focused hours of project renames");
    // The first save and each rename are one commit apiece: no change is lost or sent twice.
    assert_eq!(
        github.file_commits(&data, "projects.json"),
        1 + project_edits as usize
    );
    assert!(
        github
            .repo_file(&data, "projects.json")
            .unwrap()
            .contains("Backend 24")
    );
    assert!(
        total_writes >= 20,
        "the user's writes reached GitHub: {total_writes}"
    );
    assert!(
        peak_hour.rest_requests <= HOUR_TARGET && peak_hour.graphql_points <= HOUR_TARGET,
        "peak hour {peak_hour:?} is over 30% of 5,000"
    );
    assert!(
        peak_minute.rest_requests <= REST_MINUTE_SHARE
            && peak_minute.graphql_points <= GRAPHQL_MINUTE_SHARE,
        "peak minute {peak_minute:?} is over the Budget's share"
    );
    assert!(
        peak_writes_minute <= WRITES_PER_MINUTE && peak_writes_hour <= WRITES_PER_HOUR,
        "writes peaked at {peak_writes_minute}/min and {peak_writes_hour}/h"
    );
    assert!(
        agent_edit.delay("the agent edit") <= 30_000,
        "agent edit within 30 s"
    );
    assert!(
        check_failure.delay("the failing check") <= 60_000,
        "failing check within 60 s"
    );
    assert!(
        run_change.delay("the run change") <= 15_000,
        "run change within 15 s"
    );
}
