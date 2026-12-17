//! Idle Readers cost nothing unless they are allowlisted here (ADR-0004, amendment of
//! 2026-12-13; architecture.md rule 7).
//!
//! Ten repositories and a Project are read until every Reader is warm, then nothing changes on
//! GitHub for one focused hour and one background hour. Every call the engine makes goes through
//! `Recording`, which keeps each call's name and what it spent, so each Reader's idle spend is
//! checked on its own:
//!
//! - A Reader with a REST `ETag` (issues, comments, Project items, notifications, releases, tags,
//!   milestones, workflows, runs, pull requests) spends nothing once warm: its reads are free
//!   `304`s.
//! - A call that still spends while nothing changes is listed in `ALLOWED`, with the reason no
//!   free probe exists yet and the most it may spend per read. Anything else that spends fails
//!   the test.
//!
//! The simulated day (`simulated_day.rs`) checks the total stays under 30%; this test checks
//! that the idle part of it is as small as GitHub allows, one Reader at a time.

#![allow(clippy::unwrap_used, reason = "integration test")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use engine::actions::{
    RunConclusion, RunStatus, Workflow, WorkflowJob, WorkflowRun, WorkflowState,
};
use engine::clock::{Clock, FakeClock, Timestamp};
use engine::github::{
    AvailablePage, BatchIssueMutation, BatchIssueResults, BatchItemMutation, BatchItemResults,
    BoxFuture, CommentEdit, CommentsPage, CommentsQuery, CompareCommitsQuery, CompareCommitsResult,
    Conditional, CopyAnswer, CopyQuery, CopyableProjects, CreatedIssueQuery, CreatedProject,
    CreatedProjectQuery, DeleteRefRequest, FakeGithub, FieldOptions, FileQuery, FileRead,
    FileWrite, FileWritten, GenerateNotesInput, GeneratedNotesResponse, Github, GithubError,
    IssueAssigneeChange, IssueCommentsQuery, IssueEdit, IssueLabelChange, IssuePlanningChange,
    IssuesPage, IssuesQuery, ItemFieldChange, LinksBatch, LinksBatchItem, LinksPage, LinksQuery,
    MergePrRequest, Metered, MilestoneCandidatesQuery, MilestonesPage, MilestonesQuery, NewComment,
    NewField, NewIssue, NewPrReview, NewProject, NewReleaseDraft, NotificationsQuery,
    NotificationsResponse, PostedComment, PrDetailCollectionPage, PrDetailQuery, PrHeadChecks,
    ProjectAdd, ProjectItemsPage, ProjectItemsQuery, ProjectWorkflowsRead, PullRequestsPage,
    PullRequestsQuery, RateReading, ReadmeChange, ReleasePatch, ReleasesPage, ReleasesQuery,
    RepoAccess, RepositoryLink, RerunWorkflowCall, RunJobsPage, RunJobsQuery, SignedHeadResponse,
    SignedRangeResponse, SubmittedPrReview, TagsPage, TagsQuery, Usage, Viewer,
    WorkflowDispatchCall, WorkflowRunsPage, WorkflowRunsQuery, WorkflowsPage, WorkflowsQuery,
};
use engine::inbox::RemoteNotification;
use engine::model::{
    Comment, IssueState, ProjectField, RemoteIssue, RemoteIssueLinks, RemoteProject,
    RemoteProjectItem, RepoIssueOptions, RepoRef,
};
use engine::pard_projects::{PardProjectDraft, ProjectIcon, ProjectSource};
use engine::planning::RepoPlanning;
use engine::prs::{
    ActionsJobRef, CheckRollupState, FailedStep, MergeEligibility, MergeMethod, PrAuthor,
    PrComment, PrState, RemotePullRequest, RequestedReviewer, ReviewDecision,
};
use engine::releases::{MilestoneCandidate, RemoteRelease, RepoMilestone, Tag};
use engine::{Attention, Config, Deps, Engine, Sources, SyncTarget};

/// 2026-12-12T00:00:00Z.
const START: Timestamp = Timestamp(1_797_033_600_000);
const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const REPOS: usize = 10;
const ISSUES_PER_REPO: u64 = 20;
const PROJECT: &str = "PVT_idle";
/// The one Actions run that stays in progress, in `repo(0)`.
const ACTIVE_RUN: u64 = 1_000;

/// Shown with every failure: the rule this test enforces.
const RULE: &str = "New or changed periodic reads must prefer a free REST 304 ETag probe or \
                    cross-repo GraphQL batching before spending primary quota (ADR-0004). If a \
                    reader cannot be free when idle, document the API limitation in \
                    docs/api-proof.md and justify its allowlist entry here.";

/// A call that may spend while nothing changes on GitHub, and why.
struct Allowed {
    /// Trait method names (`Github`) whose spend this entry covers.
    calls: &'static [&'static str],
    /// The most one call may spend.
    max_per_call: Usage,
    /// How many separate scopes make this call each read: repositories, Projects or runs.
    scopes: usize,
    /// The Scheduler's interval for it, focused and in the background (`sync::scheduler`).
    focused_ms: i64,
    background_ms: i64,
    /// Why no free `304` probe or cross-repository batch covers it yet.
    reason: &'static str,
}

impl Allowed {
    /// The most this entry may spend in one hour with `attention`: one read per interval per
    /// scope, plus one for the read that opens the hour.
    fn hour_bound(&self, attention: Attention) -> Usage {
        let interval = match attention {
            Attention::Focused => self.focused_ms,
            Attention::Background => self.background_ms,
        };
        let reads = u32::try_from((HOUR / interval + 1) * self.scopes as i64).unwrap();
        Usage {
            graphql_points: self.max_per_call.graphql_points * reads,
            rest_requests: self.max_per_call.rest_requests * reads,
        }
    }
}

/// Every call allowed to spend while idle. Tighten an entry when its Reader gets a free probe;
/// add one only with a reason proven in docs/api-proof.md.
const ALLOWED: &[Allowed] = &[
    Allowed {
        calls: &["read_pr_head_checks"],
        max_per_call: Usage {
            graphql_points: 1,
            rest_requests: 0,
        },
        scopes: 1,
        focused_ms: 50 * SECOND,
        background_ms: 10 * MINUTE,
        reason: "a check's completion moves neither the PR's updatedAt nor /events \
                 (api-proof.md, part 2), so watched open PR heads are batched across all chosen \
                 repositories via nodes(ids:) (up to 50 PRs per point, issue #28)",
    },
    Allowed {
        calls: &["list_issue_links_batch"],
        max_per_call: Usage {
            graphql_points: 2,
            rest_requests: 0,
        },
        // Two aliased queries of 100 issues each read the 10 repositories' 20 open issues.
        scopes: 2,
        focused_ms: 10 * MINUTE,
        background_ms: 60 * MINUTE,
        reason: "linking a sub-issue or dependency moves no date and the issue does not come \
                 back in the `since` list (api-proof.md, part 1): no REST probe is proven, so \
                 every open issue's links are read again, batched across repositories and \
                 sized by the cached open issues (ceil(sum(first) / 50) points per query, at \
                 most 100 issues and 2 points per query, issue #31 Proof C)",
    },
    Allowed {
        calls: &["list_planning"],
        max_per_call: Usage {
            graphql_points: 1,
            rest_requests: 0,
        },
        scopes: 1,
        focused_ms: 60 * MINUTE,
        background_ms: 6 * 60 * MINUTE,
        reason: "no REST probe can tell that a repository's statuses, Priority or Effort \
                 options changed: `GET /user/issue-fields` needs `read:user`, which a `repo` \
                 token lacks (ADR-0012), so every chosen repository's definitions are read in \
                 one aliased query for 1 point, hourly focused and every 6 hours in the \
                 background",
    },
    Allowed {
        calls: &["read_project_workflows"],
        max_per_call: Usage {
            graphql_points: 1,
            rest_requests: 0,
        },
        scopes: 1,
        focused_ms: 10 * MINUTE,
        background_ms: 60 * MINUTE,
        reason: "a workflow edit moves neither the Project's REST ETag nor its /fields ETag \
                 (api-proof.md, Issue #31 Proof B), so every chosen Project's workflows are \
                 read in one batched GraphQL nodes(ids:) query, 1 point for all of them \
                 (ADR-0004 tier 2, issue #35); items, title and fields stay free 304 probes",
    },
];

/// Calls every idle hour must make, so the test cannot pass because a Reader stopped reading.
const EXPECTED: &[&str] = &[
    "list_issues",
    "list_issue_comments",
    "probe_project",
    "probe_project_fields",
    "read_project_workflows",
    "list_issue_links_batch",
    "list_notifications",
    "list_releases",
    "list_tags",
    "list_milestones",
    "list_workflows",
    "list_workflow_runs",
    "list_run_jobs",
    "probe_pull_requests",
    "read_pr_head_checks",
    "list_planning",
    "read_file",
];

/// Calls of Readers with a REST `ETag`: free when idle, with no allowlist entry.
const FREE_WHEN_IDLE: &[&str] = &[
    "list_issues",
    "list_issue_comments",
    "probe_project",
    "probe_project_fields",
    "list_project_items",
    "list_notifications",
    "list_releases",
    "list_tags",
    "list_milestones",
    "list_workflows",
    "list_workflow_runs",
    "get_workflow_run",
    "list_run_jobs",
    "probe_pull_requests",
    "list_pull_requests",
    "read_file",
    "repository_access",
];

/// The Reader a call belongs to, for the report.
fn reader_of(call: &str) -> &str {
    match call {
        "list_issues" => "issues",
        "list_issue_comments" => "comments",
        "probe_project" | "probe_project_fields" | "list_project_items" => "project_items",
        "read_project_workflows" => "project workflows",
        "list_planning" => "planning definitions",
        "list_issue_links" | "list_issue_links_batch" => "links",
        "list_notifications" => "notifications",
        "list_releases" => "releases",
        "list_tags" => "tags",
        "list_milestones" => "milestones",
        "list_workflows" => "actions workflows",
        "list_workflow_runs" | "get_workflow_run" | "list_run_jobs" => "actions runs",
        "probe_pull_requests" | "list_pull_requests" => "pull requests",
        "read_pr_head_checks" | "read_actions_job_steps" => "pr checks",
        "read_file" | "repository_access" | "write_file" => "project sync",
        other => other,
    }
}

/// `FakeGithub` with a log of every call's name and spend. A new `Github` method needs one
/// line in `metered!` (or a hand-written forward below it).
struct Recording {
    inner: Arc<FakeGithub>,
    log: Mutex<Vec<(&'static str, Usage)>>,
}

impl Recording {
    fn record<T>(&self, call: &'static str, answer: &Result<Metered<T>, GithubError>) {
        if let Ok(metered) = answer {
            self.log.lock().unwrap().push((call, metered.usage));
        }
    }

    fn len(&self) -> usize {
        self.log.lock().unwrap().len()
    }

    fn since(&self, start: usize) -> Vec<(&'static str, Usage)> {
        self.log.lock().unwrap()[start..].to_vec()
    }
}

macro_rules! metered {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $out:ty;)*) => {$(
        fn $name(&self, $($arg: $ty),*) -> BoxFuture<'_, Result<Metered<$out>, GithubError>> {
            Box::pin(async move {
                let answer = self.inner.$name($($arg),*).await;
                self.record(stringify!($name), &answer);
                answer
            })
        }
    )*};
}

impl Github for Recording {
    metered! {
        viewer() -> Viewer;
        list_issues(query: IssuesQuery) -> Conditional<IssuesPage>;
        list_issue_comments(query: CommentsQuery) -> Conditional<CommentsPage>;
        list_project_items(query: ProjectItemsQuery) -> Conditional<ProjectItemsPage>;
        probe_project(project_id: String, etag: Option<String>) -> Conditional<()>;
        probe_project_fields(project_id: String, etag: Option<String>) -> Conditional<()>;
        list_available(after: Option<String>) -> AvailablePage;
        list_copyable_projects() -> CopyableProjects;
        read_project_for_copy(query: CopyQuery) -> CopyAnswer;
        list_issue_links(query: LinksQuery) -> LinksPage;
        list_issue_links_batch(queries: Vec<LinksBatchItem>) -> LinksBatch;
        read_project_workflows(project_ids: Vec<String>) -> ProjectWorkflowsRead;
        set_item_field(change: ItemFieldChange) -> RemoteProjectItem;
        edit_issue(edit: IssueEdit) -> RemoteIssue;
        set_issue_state(issue_id: String, state: IssueState) -> RemoteIssue;
        set_issue_planning(change: IssuePlanningChange) -> RemoteIssue;
        list_planning(repos: Vec<RepoRef>) -> Vec<RepoPlanning>;
        list_repo_options(repo: RepoRef) -> RepoIssueOptions;
        add_issue_labels(change: IssueLabelChange) -> RemoteIssue;
        remove_issue_labels(change: IssueLabelChange) -> RemoteIssue;
        add_issue_assignees(change: IssueAssigneeChange) -> RemoteIssue;
        remove_issue_assignees(change: IssueAssigneeChange) -> RemoteIssue;
        batch_issue_writes(mutations: Vec<BatchIssueMutation>) -> BatchIssueResults;
        create_issue(new: NewIssue) -> RemoteIssue;
        add_to_project(add: ProjectAdd) -> RemoteProjectItem;
        batch_project_item_writes(mutations: Vec<BatchItemMutation>) -> BatchItemResults;
        find_created_issue(query: CreatedIssueQuery) -> Option<RemoteIssue>;
        add_comment(comment: NewComment) -> PostedComment;
        update_comment(edit: CommentEdit) -> Comment;
        delete_comment(comment_id: String) -> ();
        list_comments_of_issue(query: IssueCommentsQuery) -> Vec<Comment>;
        create_project(new: NewProject) -> CreatedProject;
        set_field_options(change: FieldOptions) -> ProjectField;
        create_field(new: NewField) -> ProjectField;
        set_project_readme(change: ReadmeChange) -> String;
        link_repository(link: RepositoryLink) -> RepoRef;
        find_created_project(query: CreatedProjectQuery) -> Option<CreatedProject>;
        read_project(project_id: String) -> Option<RemoteProject>;
        list_notifications(query: NotificationsQuery) -> NotificationsResponse;
        list_releases(query: ReleasesQuery) -> Conditional<ReleasesPage>;
        list_tags(query: TagsQuery) -> Conditional<TagsPage>;
        list_milestones(query: MilestonesQuery) -> Conditional<MilestonesPage>;
        compare_release_commits(query: CompareCommitsQuery) -> CompareCommitsResult;
        list_milestone_candidates(query: MilestoneCandidatesQuery) -> Vec<MilestoneCandidate>;
        generate_release_notes(input: GenerateNotesInput) -> GeneratedNotesResponse;
        create_release_draft(draft: NewReleaseDraft) -> RemoteRelease;
        update_release(patch: ReleasePatch) -> RemoteRelease;
        get_release(repo: RepoRef, database_id: u64) -> Option<RemoteRelease>;
        list_workflows(query: WorkflowsQuery) -> Conditional<WorkflowsPage>;
        list_workflow_runs(query: WorkflowRunsQuery) -> Conditional<WorkflowRunsPage>;
        get_workflow_run(repo: RepoRef, run_id: u64) -> WorkflowRun;
        list_run_jobs(query: RunJobsQuery) -> Conditional<RunJobsPage>;
        get_workflow_file(repo: RepoRef, path: String, git_ref: String) -> String;
        dispatch_workflow(dispatch: WorkflowDispatchCall) -> ();
        rerun_workflow_run(rerun: RerunWorkflowCall) -> ();
        cancel_workflow_run(repo: RepoRef, run_id: u64) -> ();
        get_job_log_redirect(repo: RepoRef, job_id: u64) -> String;
        probe_pull_requests(repo: RepoRef, etag: Option<String>) -> Conditional<()>;
        list_pull_requests(query: PullRequestsQuery) -> PullRequestsPage;
        read_pr_head_checks(pr_ids: Vec<String>) -> Vec<PrHeadChecks>;
        read_pr_detail_collection(query: PrDetailQuery) -> PrDetailCollectionPage;
        read_actions_job_steps(job: ActionsJobRef) -> Vec<FailedStep>;
        add_pr_comment(pr_id: String, body: String) -> PrComment;
        submit_pr_review(review: NewPrReview) -> SubmittedPrReview;
        set_pr_draft(pr_id: String, is_draft: bool) -> RemotePullRequest;
        rerun_failed_actions_jobs(repo: RepoRef, run_id: u64) -> ();
        rerequest_check_suite(repo: RepoRef, check_suite_id: u64) -> ();
        merge_pr(req: MergePrRequest) -> RemotePullRequest;
        delete_pr_branch(req: DeleteRefRequest) -> ();
        request_pr_reviewer(repo: RepoRef, number: u64, reviewer_login: String) -> RequestedReviewer;
        repository_access(repo: RepoRef) -> RepoAccess;
        create_private_repository(name: String) -> RepoRef;
        read_file(query: FileQuery) -> FileRead;
        write_file(write: FileWrite) -> FileWritten;
    }

    fn mark_notification_read(
        &self,
        thread_id: &str,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        let thread_id = thread_id.to_string();
        Box::pin(async move {
            let answer = self.inner.mark_notification_read(&thread_id).await;
            self.record("mark_notification_read", &answer);
            answer
        })
    }

    fn mark_notification_done(
        &self,
        thread_id: &str,
    ) -> BoxFuture<'_, Result<Metered<()>, GithubError>> {
        let thread_id = thread_id.to_string();
        Box::pin(async move {
            let answer = self.inner.mark_notification_done(&thread_id).await;
            self.record("mark_notification_done", &answer);
            answer
        })
    }

    fn head_signed_url(
        &self,
        signed_url: String,
    ) -> BoxFuture<'_, Result<SignedHeadResponse, GithubError>> {
        self.inner.head_signed_url(signed_url)
    }

    fn get_signed_url_range(
        &self,
        signed_url: String,
        start: u64,
        end: u64,
        max_bytes: u64,
    ) -> BoxFuture<'_, Result<SignedRangeResponse, GithubError>> {
        self.inner
            .get_signed_url_range(signed_url, start, end, max_bytes)
    }

    fn cached_project(&self, project_id: &str) -> Option<RemoteProject> {
        self.inner.cached_project(project_id)
    }

    fn forget_project(&self, project_id: &str) {
        self.inner.forget_project(project_id);
    }

    fn rate_limits(&self) -> Vec<RateReading> {
        self.inner.rate_limits()
    }

    fn take_unreported_usage(&self) -> Usage {
        let usage = self.inner.take_unreported_usage();
        if usage != Usage::NONE {
            self.log
                .lock()
                .unwrap()
                .push(("take_unreported_usage", usage));
        }
        usage
    }
}

fn repo(i: usize) -> RepoRef {
    RepoRef::new("kuxyy", &format!("idle-{i}"))
}

fn iso(ms: i64) -> String {
    Timestamp(ms).to_iso()
}

fn pr(i: usize, at: &str) -> RemotePullRequest {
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
        check_rollup: CheckRollupState::Success,
        merge_eligibility: MergeEligibility::Mergeable,
        closing_issue_ids: Vec::new(),
        url: format!("https://github.com/kuxyy/idle-{i}/pull/100"),
        created_at: at.to_string(),
        updated_at: at.to_string(),
        merged_at: None,
        closed_at: None,
    }
}

fn run(i: usize, id: u64, status: RunStatus, at: &str) -> WorkflowRun {
    let completed = status.is_completed();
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
        conclusion: completed.then_some(RunConclusion::Success),
        head_sha: format!("head_{i}"),
        head_branch: "main".into(),
        event: "push".into(),
        actor_login: "codex-bot".into(),
        actor_avatar_url: String::new(),
        html_url: String::new(),
        created_at: at.to_string(),
        started_at: Some(at.to_string()),
        updated_at: at.to_string(),
        completed_at: completed.then(|| at.to_string()),
        last_transition_at: 0,
        last_active_observed_at: None,
    }
}

/// Ten repositories with something for every Reader, and a Project over all their issues.
fn load(github: &FakeGithub) {
    let earlier = iso(START.0 - HOUR);
    github.put_project(RemoteProject {
        id: PROJECT.into(),
        title: "Idle".into(),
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
            github.put_issue(RemoteIssue {
                node_id: format!("I_{i}_{n}"),
                repo: repo(i),
                number: n,
                title: format!("Issue {n}"),
                body: String::new(),
                state: IssueState::Open,
                labels: Vec::new(),
                assignees: Vec::new(),
                updated_at: earlier.clone(),
                planning: Default::default(),
            });
            github.put_project_item(RemoteProjectItem {
                node_id: format!("PVTI_{i}_{n}"),
                project_id: PROJECT.into(),
                content_id: Some(format!("I_{i}_{n}")),
                fields: BTreeMap::new(),
                updated_at: earlier.clone(),
            });
        }
        github.put_links(
            &repo(i),
            RemoteIssueLinks {
                node_id: format!("I_{i}_1"),
                sub_issues: vec![format!("I_{i}_2")],
                blocked_by: vec![format!("I_{i}_3")],
            },
        );
        for id in 1..=2u64 {
            github.put_comment(Comment {
                node_id: format!("IC_{i}_{id}"),
                database_id: 10_000 + (i as u64) * 10 + id,
                repo: repo(i),
                issue_number: id,
                author_login: "octo".into(),
                author_avatar_url: String::new(),
                body: format!("Comment {id}"),
                created_at: earlier.clone(),
                updated_at: earlier.clone(),
            });
        }
        github.put_pr(pr(i, &earlier));
        github.put_workflow(Workflow {
            id: 10,
            node_id: format!("W_{i}"),
            repo: repo(i),
            name: "CI".into(),
            path: ".github/workflows/ci.yml".into(),
            state: WorkflowState::Active,
            dispatchable: false,
            html_url: String::new(),
            updated_at: earlier.clone(),
        });
        github.put_run(run(i, 2_000 + i as u64, RunStatus::Completed, &earlier));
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
            created_at: earlier.clone(),
            published_at: Some(earlier.clone()),
            updated_at: earlier.clone(),
            html_url: String::new(),
        });
        github.put_tag(Tag {
            repo: repo(i),
            name: "v1.0.0".into(),
            commit_oid: format!("aaa{i}"),
        });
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
            updated_at: earlier.clone(),
        });
    }
    // One run stays in progress all along: the active-run path (10 s focused) and, once it has
    // gone 30 minutes without a transition, the stuck-run job reads.
    github.put_run(run(0, ACTIVE_RUN, RunStatus::InProgress, &earlier));
    github.put_job(WorkflowJob {
        id: 7_000,
        run_id: ACTIVE_RUN,
        run_attempt: 1,
        repo: repo(0),
        name: "test".into(),
        status: RunStatus::InProgress,
        conclusion: None,
        started_at: Some(earlier.clone()),
        completed_at: None,
        html_url: String::new(),
        steps: Vec::new(),
    });
    for id in 1..=30u64 {
        github.put_notification(RemoteNotification {
            thread_id: id.to_string(),
            repo: repo(id as usize % REPOS),
            repo_id: Some(format!("R_{}", id as usize % REPOS)),
            reason: "mention".into(),
            subject_type: "Issue".into(),
            subject_title: format!("Thread {id}"),
            subject_url: None,
            latest_comment_url: None,
            subject_id: None,
            subject_number: Some(1),
            unread: true,
            updated_at: earlier.clone(),
            last_read_at: None,
        });
    }
}

/// Runs `advance` for `ms` with `attention`, waking when the engine asks. Returns the reads
/// that failed.
async fn run_for(engine: &Engine, clock: &FakeClock, attention: Attention, ms: i64) -> Vec<String> {
    let end = clock.now().0 + ms;
    let mut failed = Vec::new();
    while clock.now().0 < end {
        let now = clock.now().0;
        let advanced = engine.advance(attention).await;
        if !advanced.failed.is_empty() {
            failed.push(format!("{}: {:?}", iso(now), advanced.failed));
        }
        let next = advanced
            .next_wake
            .0
            .clamp(now + SECOND, end.max(now + SECOND));
        clock.advance(next - now);
    }
    failed
}

/// Per call: (calls, free calls, spend).
fn by_call(log: &[(&'static str, Usage)]) -> BTreeMap<&'static str, (usize, usize, Usage)> {
    let mut out: BTreeMap<&'static str, (usize, usize, Usage)> = BTreeMap::new();
    for (call, usage) in log {
        let entry = out.entry(call).or_insert((0, 0, Usage::NONE));
        entry.0 += 1;
        if *usage == Usage::NONE {
            entry.1 += 1;
        }
        entry.2 = entry.2.plus(*usage);
    }
    out
}

fn report(label: &str, calls: &BTreeMap<&'static str, (usize, usize, Usage)>) {
    println!("{label}:");
    println!(
        "  {:<18} {:<20} {:>6} {:>6} {:>6} {:>8}",
        "reader", "call", "calls", "free", "REST", "GraphQL"
    );
    let mut total = Usage::NONE;
    for (call, (count, free, spent)) in calls {
        println!(
            "  {:<18} {:<20} {:>6} {:>6} {:>6} {:>8}",
            reader_of(call),
            call,
            count,
            free,
            spent.rest_requests,
            spent.graphql_points
        );
        total = total.plus(*spent);
    }
    println!(
        "  total: {} REST requests, {} GraphQL points",
        total.rest_requests, total.graphql_points
    );
}

/// What in `log`, one idle hour with `attention`, breaks the rule.
fn violations(attention: Attention, log: &[(&'static str, Usage)]) -> Vec<String> {
    let calls = by_call(log);
    let mut out = Vec::new();
    for expected in EXPECTED {
        // The planning definitions are read every 6 hours in the background: no read falls in
        // a one-hour window.
        if attention == Attention::Background && *expected == "list_planning" {
            continue;
        }
        if !calls.contains_key(expected) {
            out.push(format!(
                "`{expected}` ({}) was never called: the Reader stopped reading, so its idle \
                 cost is not measured",
                reader_of(expected)
            ));
        }
    }
    for (call, (count, _, spent)) in &calls {
        if *spent == Usage::NONE {
            continue;
        }
        let Some(allowed) = ALLOWED.iter().find(|a| a.calls.contains(call)) else {
            let note = if FREE_WHEN_IDLE.contains(call) {
                " (a REST ETag Reader: its idle reads must be free 304s)"
            } else {
                ""
            };
            out.push(format!(
                "`{call}` ({}) spent {spent:?} over {count} idle calls and is not allowlisted{note}",
                reader_of(call)
            ));
            continue;
        };
        for (_, usage) in log.iter().filter(|(c, _)| c == call) {
            if usage.rest_requests > allowed.max_per_call.rest_requests
                || usage.graphql_points > allowed.max_per_call.graphql_points
            {
                out.push(format!(
                    "`{call}` spent {usage:?} in one idle call, over its allowance of {:?} \
                     ({})",
                    allowed.max_per_call, allowed.reason
                ));
                break;
            }
        }
    }
    for allowed in ALLOWED {
        let spent = calls
            .iter()
            .filter(|(call, _)| allowed.calls.contains(call))
            .fold(Usage::NONE, |total, (_, (_, _, spent))| total.plus(*spent));
        let bound = allowed.hour_bound(attention);
        if spent.rest_requests > bound.rest_requests || spent.graphql_points > bound.graphql_points
        {
            out.push(format!(
                "{:?} spent {spent:?} in an idle {attention:?} hour, over its bound of \
                 {bound:?} ({})",
                allowed.calls, allowed.reason
            ));
        }
    }
    out
}

#[tokio::test]
async fn idle_readers_spend_nothing_unless_allowlisted() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let fake = Arc::new(FakeGithub::signed_in("kuxyy"));
    fake.set_clock(clock.clone());
    load(&fake);
    let github = Arc::new(Recording {
        inner: fake,
        log: Mutex::new(Vec::new()),
    });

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
    // Project sync (ADR-0013): a pard project is kept in the private repository. A missing file
    // costs a read every interval, so the warm-up writes it first, as any real use does.
    github
        .inner
        .put_file_repo(RepoRef::new("kuxyy", "pard-data"), true);
    engine
        .enable_project_sync(SyncTarget::Existing(RepoRef::new("kuxyy", "pard-data")))
        .await
        .unwrap();
    engine
        .save_pard_project(PardProjectDraft {
            id: None,
            name: "Backend".into(),
            icon: ProjectIcon::Cube,
            sources: vec![ProjectSource {
                repo: repo(0),
                label: None,
            }],
        })
        .unwrap();

    // Warm up: every Reader reads at least twice (the longest focused interval is 10 minutes),
    // so cursors and ETags are in place.
    let mut failed = run_for(&engine, &clock, Attention::Focused, HOUR).await;
    let warm = github.since(0);
    report("warm-up (focused hour, first reads)", &by_call(&warm));

    let mut problems = Vec::new();
    for attention in [Attention::Focused, Attention::Background] {
        let start = github.len();
        failed.extend(run_for(&engine, &clock, attention, HOUR).await);
        let log = github.since(start);
        report(
            &format!("idle {attention:?} hour, {REPOS} repositories and 1 Project"),
            &by_call(&log),
        );
        for problem in violations(attention, &log) {
            problems.push(format!("{attention:?}: {problem}"));
        }
        // The REST ETag Readers, named one by one: nothing at all once warm.
        for call in FREE_WHEN_IDLE {
            let spent = log
                .iter()
                .filter(|(c, _)| c == call)
                .fold(Usage::NONE, |total, (_, usage)| total.plus(*usage));
            assert_eq!(
                spent,
                Usage::NONE,
                "{attention:?}: `{call}` ({}) spent while nothing changed. {RULE}",
                reader_of(call)
            );
        }
        // Project items: the items, title and fields probes stay free 304s, REST and GraphQL;
        // only the batched workflows read spends (Issue #35).
        let project_items = log
            .iter()
            .filter(|(c, _)| {
                matches!(
                    *c,
                    "probe_project" | "probe_project_fields" | "list_project_items"
                )
            })
            .fold(Usage::NONE, |total, (_, usage)| total.plus(*usage));
        assert_eq!(
            project_items,
            Usage::NONE,
            "{attention:?}: Project items spent while nothing changed. {RULE}"
        );
    }

    assert_eq!(failed, Vec::<String>::new(), "no read failed");
    let unknown: BTreeSet<&str> = ALLOWED
        .iter()
        .flat_map(|a| a.calls.iter().copied())
        .filter(|call| reader_of(call) == *call)
        .collect();
    assert!(
        unknown.is_empty(),
        "allowlisted calls with no Reader: {unknown:?}"
    );
    assert!(
        problems.is_empty(),
        "idle Readers spent primary quota:\n  {}\n{RULE}",
        problems.join("\n  ")
    );
}

/// Issue #33: "Sync now" runs every free `304` probe at once. A second after the last read, a
/// refresh that finds nothing new spends nothing and leaves the GraphQL reads without a probe
/// (links, head checks, Project workflows) on their interval; a refresh after an agent
/// opened an issue and a pull request brings both at once, without waiting 25 s.
#[tokio::test]
async fn sync_now_probes_for_free_and_brings_new_items_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(FakeClock::at(START));
    let fake = Arc::new(FakeGithub::signed_in("kuxyy"));
    fake.set_clock(clock.clone());
    load(&fake);
    let github = Arc::new(Recording {
        inner: fake.clone(),
        log: Mutex::new(Vec::new()),
    });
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
    let failed = run_for(&engine, &clock, Attention::Focused, HOUR).await;
    assert_eq!(failed, Vec::<String>::new(), "no read failed");
    // Everything due now is read, so the next second has nothing due on its own.
    engine.advance(Attention::Focused).await;
    clock.advance(SECOND);

    let start = github.len();
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.len(),
        start,
        "without a refresh nothing is due a second after the last read"
    );

    engine.refresh_now().await;
    let refreshed = engine.advance(Attention::Focused).await;
    assert!(refreshed.failed.is_empty(), "{:?}", refreshed.failed);
    let log = github.since(start);
    report("sync now, nothing changed", &by_call(&log));
    let calls = by_call(&log);
    for probe in [
        "list_issues",
        "list_issue_comments",
        "probe_project",
        "probe_project_fields",
        "probe_pull_requests",
        "list_workflow_runs",
        "list_workflows",
        "list_releases",
        "list_tags",
        "list_milestones",
        "list_notifications",
    ] {
        assert!(calls.contains_key(probe), "`{probe}` was not probed");
    }
    for unprobed in [
        "list_issue_links_batch",
        "read_pr_head_checks",
        "read_project_workflows",
        "list_project_items",
        "list_pull_requests",
    ] {
        assert!(
            !calls.contains_key(unprobed),
            "`{unprobed}` ran on sync now"
        );
    }
    assert!(
        calls.contains_key("list_planning"),
        "sync now reads the planning definitions"
    );
    assert_eq!(
        refreshed.spent,
        Usage::graphql(1),
        "unchanged reads are free 304s; the planning definitions cost one point"
    );
    let spent = log
        .iter()
        .fold(Usage::NONE, |total, (_, usage)| total.plus(*usage));
    assert_eq!(
        spent,
        Usage::graphql(1),
        "unchanged reads are free 304s; the planning definitions cost one point"
    );

    // An agent opens an issue and a pull request in repo 3.
    clock.advance(SECOND);
    let opened = iso(clock.now().0);
    fake.put_issue(RemoteIssue {
        node_id: "I_3_new".into(),
        repo: repo(3),
        number: ISSUES_PER_REPO + 1,
        title: "Opened by an agent".into(),
        body: String::new(),
        state: IssueState::Open,
        labels: Vec::new(),
        assignees: Vec::new(),
        updated_at: opened.clone(),
        planning: Default::default(),
    });
    let mut new_pr = pr(3, &opened);
    new_pr.node_id = "PR_3_new".into();
    new_pr.number = 101;
    fake.put_pr(new_pr);

    engine.refresh_now().await;
    let seen = engine.advance(Attention::Focused).await;
    assert!(seen.failed.is_empty(), "{:?}", seen.failed);
    assert!(
        seen.changed.issues.iter().any(|id| id == "I_3_new"),
        "the new issue shows a second after it was opened: {:?}",
        seen.changed.issues
    );
    assert!(
        seen.changed.pull_requests.iter().any(|id| id == "PR_3_new"),
        "the new pull request shows a second after it was opened: {:?}",
        seen.changed.pull_requests
    );
}
