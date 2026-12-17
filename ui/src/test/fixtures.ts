// Engine answers for the unit tests, in the shapes of src/ipc/bindings.ts.

import type {
  CheckContextView_Serialize,
  StatusCategoryView,
  MappedPriorityOptionView,
  MappedStatusOptionView,
  ProjectFieldView,
} from "../ipc/bindings.ts";
import { EMPTY_STORE, NO_PLANNING, type Comment, type Issue, type Project, type ProjectItem, type PullRequest, type RepoMilestone, type RepoPlanning } from "../store/store.ts";

/** Issue `number` of kuxyy/pard, open, with nothing set. */
export function issue(number: number, extra: Partial<Issue> = {}): Issue {
  return {
    node_id: `I_${number}`,
    repo: "kuxyy/pard",
    number,
    title: `Issue ${number}`,
    body: "",
    state: "Open",
    labels: [],
    assignees: [],
    updated_at: "2026-12-09T00:00:00Z",
    sub_issues: [],
    blocked_by: [],
    planning: NO_PLANNING,
    write: null,
    ...extra,
  };
}

/** Comment `id` on issue `number` of kuxyy/pard, written at minute `minute` of 2026-12-09. */
export function comment(id: number, number: number, minute: number, extra: Partial<Comment> = {}): Comment {
  const at = `2026-12-09T${String(Math.floor(minute / 60)).padStart(2, "0")}:${String(minute % 60).padStart(2, "0")}:00Z`;
  return {
    node_id: `IC_${id}`,
    repo: "kuxyy/pard",
    issue_number: number,
    author_login: "octo",
    author_avatar_url: "",
    body: `Comment ${id}`,
    created_at: at,
    updated_at: at,
    write: null,
    ...extra,
  };
}

/** The item of issue `I_${number}` in `project`, with these field values. */
export function item(number: number, project: string, fields: Record<string, string>): ProjectItem {
  return {
    node_id: `PVTI_${project}_${number}`,
    project_id: project,
    content_id: `I_${number}`,
    fields,
    updated_at: "2026-12-09T00:00:00Z",
    write: null,
  };
}

/** A single-select field with these options. */
export function selectField(id: string, name: string, options: readonly string[]): ProjectFieldView {
  return {
    id,
    name,
    data_type: "SingleSelect",
    options: options.map((o, at) => ({ id: `${id}_${at}`, name: o })),
    iterations: [],
  };
}

/** An iteration field with these iterations, a week apart. */
export function iterationField(id: string, name: string, titles: readonly string[]): ProjectFieldView {
  return {
    id,
    name,
    data_type: "Iteration",
    options: [],
    iterations: titles.map((title, at) => ({
      id: `${id}_${at}`,
      title,
      start_date: `2026-12-${String(1 + 7 * at).padStart(2, "0")}`,
      duration: 7,
    })),
  };
}

/**
 * A chosen Project with its fields read: `status` options (name and meaning), `priority`
 * options (name and level) on the field named `priorityName`, and cycles on `cycleName`.
 */
export function project(
  id: string,
  title: string,
  options: {
    status?: readonly [string, MappedStatusOptionView["meaning"]][];
    priorityName?: string | null;
    priority?: readonly [string, MappedPriorityOptionView["level"]][];
    cycleName?: string | null;
    cycles?: readonly string[];
    extraFields?: readonly ProjectFieldView[];
    repositories?: readonly string[];
  } = {},
): Project {
  const status = options.status ?? [];
  const priority = options.priority ?? [];
  const priorityName = options.priorityName === undefined ? "Priority" : options.priorityName;
  const cycleName = options.cycleName ?? null;
  const fields: ProjectFieldView[] = [
    selectField(`${id}_status`, "Status", status.map(([n]) => n)),
    ...(priorityName === null ? [] : [selectField(`${id}_priority`, priorityName, priority.map(([n]) => n))]),
    ...(cycleName === null ? [] : [iterationField(`${id}_cycle`, cycleName, options.cycles ?? [])]),
    ...(options.extraFields ?? []),
  ];
  return {
    id,
    title,
    fields,
    mapping: {
      status_field_id: `${id}_status`,
      priority_field_id: priorityName === null ? null : `${id}_priority`,
      cycle_field_id: cycleName === null ? null : `${id}_cycle`,
      estimate_field_id: null,
    },
    status_field_name: "Status",
    priority_field_name: priorityName,
    cycle_field_name: cycleName,
    estimate_field_name: null,
    status_options: status.map(([name, meaning], at) => ({ id: `${id}_status_${at}`, name, meaning })),
    priority_options: priority.map(([name, level], at) => ({ id: `${id}_priority_${at}`, name, level })),
    iterations: cycleName === null ? [] : (fields.find((f) => f.data_type === "Iteration")?.iterations ?? []),
    fields_loaded: true,
    repositories: [...(options.repositories ?? ["kuxyy/pard"])],
    url: "https://github.com/users/kuxyy/projects/1",
    readme: null,
    short_description: null,
    views: [],
    initial_status: null,
    status_set_by_github: false,
    github_status: null,
    write: null,
  };
}

/** A chosen Project whose fields were not read yet. */
export function unreadProject(id: string, title = ""): Project {
  return {
    id,
    title,
    fields: [],
    mapping: { status_field_id: null, priority_field_id: null, cycle_field_id: null, estimate_field_id: null },
    status_field_name: null,
    priority_field_name: null,
    cycle_field_name: null,
    estimate_field_name: null,
    status_options: [],
    priority_options: [],
    iterations: [],
    fields_loaded: false,
    repositories: [],
    url: null,
    readme: null,
    short_description: null,
    views: [],
    initial_status: null,
    status_set_by_github: false,
    github_status: null,
    write: null,
  };
}

/** Open pull request `number` of kuxyy/pard by `author`, waiting for review, with passing checks. */
export function pullRequest(number: number, overrides: Partial<PullRequest> = {}): PullRequest {
  return {
    node_id: `PR_${number}`,
    repo: "kuxyy/pard",
    repo_id: "R_pard",
    number,
    title: `PR ${number}`,
    author: { login: "octo-agent[bot]", avatar_url: "", is_bot: true },
    labels: [],
    state: "open",
    is_draft: false,
    head_oid: `sha${number}aaaaaaa`,
    head_ref_name: `agent/pr-${number}`,
    head_ref_id: `REF_${number}`,
    head_repo: "kuxyy/pard",
    head_repo_id: "R_pard",
    base_ref_name: "main",
    is_head_default_branch: false,
    head_branch_deleted: false,
    default_merge_method: "Squash",
    review_decision: "review_required",
    requested_reviewers: [],
    check_rollup: "success",
    merge_eligibility: "mergeable",
    group: "NeedsReview",
    closing_issue_ids: [],
    url: `https://github.com/kuxyy/pard/pull/${number}`,
    created_at: "2026-12-12T10:00:00Z",
    updated_at: `2026-12-12T11:${String(number % 60).padStart(2, "0")}:00Z`,
    merged_at: null,
    closed_at: null,
    write: null,
    ...overrides,
  };
}

/** A failed Actions check on `head_oid`, from run 20123456789, with its failed step named. */
export function failedCheck(head_oid: string, overrides: Partial<CheckContextView_Serialize> = {}): CheckContextView_Serialize {
  return {
    repo: "kuxyy/pard",
    head_oid,
    context_key: "check_run:555",
    kind: "check_run",
    name: "CI / test",
    status: "completed",
    conclusion: "failure",
    details_url: "https://github.com/kuxyy/pard/actions/runs/20123456789/job/57000000001",
    provider: "GitHub Actions",
    actions_job: { repo: "kuxyy/pard", run_id: "20123456789", job_id: "57000000001", check_suite_id: "48000000002" },
    step_info: { kind: "Available", failed_steps: [{ name: "Run cargo test", number: 4, conclusion: "failure" }] },
    retry_capability: { kind: "ActionsRun", run_id: "20123456789" },
    updated_at: "2026-12-12T11:30:00Z",
    started_at: "2026-12-12T11:21:35Z",
    completed_at: "2026-12-12T11:30:00Z",
    ...overrides,
  };
}


/** GitHub's statuses, in its order, as a repository with statuses on offers them. */
export const GITHUB_STATUSES: readonly [string, StatusCategoryView][] = [
  ["Backlog", "Backlog"],
  ["Todo", "Planned"],
  ["In progress", "Started"],
  ["In review", "Started"],
  ["Done", "Completed"],
  ["Not planned", "NotPlanned"],
];

/**
 * What `repo` offers to plan with: GitHub's statuses unless told otherwise, and the owner's
 * Priority and Effort options (`null`: the owner has no such field).
 */
export function repoPlanning(
  repo: string,
  options: {
    statuses?: readonly [string, StatusCategoryView][];
    priority?: readonly string[] | null;
    effort?: readonly string[] | null;
  } = {},
): RepoPlanning {
  const field = (name: string, names: readonly string[] | null | undefined) =>
    names === null || names === undefined
      ? null
      : { id: `F_${repo}_${name}`, options: names.map((n, at) => ({ id: `${repo}_${name}_${at}`, name: n, color: "" })) };
  return {
    repo,
    statuses: (options.statuses ?? GITHUB_STATUSES).map(([name, category], at) => ({
      id: `IS_${repo}_${at}`,
      name,
      category,
    })),
    priority: field("priority", options.priority === undefined ? ["Urgent", "High", "Medium", "Low"] : options.priority),
    effort: field("effort", options.effort === undefined ? ["S", "M", "L"] : options.effort),
  };
}

/** An open (or `state`) milestone of `repo`, due `due` (`2026-12-20`) or with no date. */
export function milestone(
  repo: string,
  number: number,
  title: string,
  due: string | null = null,
  state = "open",
): RepoMilestone {
  return {
    node_id: `MI_${repo}_${number}`,
    repo,
    number,
    title,
    description: "",
    state,
    due_on: due === null ? null : `${due}T00:00:00Z`,
    open_issues: 0,
    closed_issues: 0,
    updated_at: "2026-12-09T00:00:00Z",
  };
}

/** Issue `number` of kuxyy/pard with its own planning: `status` as `[name, category]`. */
export function planned(
  number: number,
  planning: {
    status?: readonly [string, StatusCategoryView] | null;
    priority?: string | null;
    effort?: string | null;
    milestone?: readonly [number, string] | null;
  },
  extra: Partial<Issue> = {},
): Issue {
  const { status = null, priority = null, effort = null, milestone = null } = planning;
  return issue(number, {
    state: status !== null && ["Completed", "NotPlanned", "Duplicate"].includes(status[1]) ? "Closed" : "Open",
    planning: {
      status: status === null ? null : { name: status[0], category: status[1] },
      priority,
      effort,
      milestone: milestone === null ? null : { number: milestone[0], title: milestone[1] },
    },
    ...extra,
  });
}

/** A store holding these issues, planning and milestones. */
export function planningStore(
  issues: readonly Issue[],
  plannings: readonly RepoPlanning[],
  milestones: readonly RepoMilestone[] = [],
) {
  return {
    ...EMPTY_STORE,
    issues: new Map(issues.map((i) => [i.node_id, i])),
    planning: new Map(plannings.map((p) => [p.repo, p])),
    milestones: new Map(milestones.map((m) => [m.node_id, m])),
  };
}
