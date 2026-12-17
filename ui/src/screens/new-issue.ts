import type { NewIssueProjectView_Deserialize, ProjectSourceView, RefusedCreateView_Serialize } from "../ipc/bindings.ts";
import { isNew, NEW_ISSUE_PREFIX, NO_PLANNING, projectById, type Issue, type Project, type ProjectItem, type Store } from "../store/store.ts";

// The new-issue form (docs/prd.md › Keyboard: C; ADR-0011 decision 5). Pure: the form only
// renders what these functions return.

/** One option of the form's status or priority menu; `id` is `null` for "No status"/"No priority". */
export interface NewIssueChoice {
  id: string | null;
  name: string;
}

/**
 * The repositories a new issue can go to: the chosen repositories, then those linked to the
 * chosen Projects, each once, in that order.
 */
export function repoChoices(repos: readonly string[], projects: readonly Project[]): string[] {
  return [...new Set([...repos, ...projects.flatMap((p) => p.repositories)])];
}

/** The chosen Projects the store holds, in source order. */
export function chosenProjects(store: Store, sources: readonly ProjectSourceView[]): Project[] {
  return sources.flatMap((s) => {
    const project = projectById(store, s.id);
    return project === undefined ? [] : [project];
  });
}

/**
 * The repository the form starts on: the first chosen Project's only linked repository, else the
 * one the last issue went to, else the first choice (ADR-0011 decision 5). `null` with no choice.
 */
export function defaultRepo(choices: readonly string[], projects: readonly Project[], lastUsed: string | null): string | null {
  const only = projects[0]?.repositories.length === 1 ? projects[0].repositories[0] : undefined;
  if (only !== undefined && choices.includes(only)) return only;
  if (lastUsed !== null && choices.includes(lastUsed)) return lastUsed;
  return choices[0] ?? null;
}

/**
 * The Project a new issue in `repo` goes into: the first chosen one, in source order, that links
 * the repository. `null`: it is created without a Project.
 */
export function targetProject(repo: string, projects: readonly Project[]): Project | null {
  return projects.find((p) => p.repositories.includes(repo)) ?? null;
}

/** The status menu: the Project's mapped options in its order, then "No status". */
export function statusChoices(project: Project): NewIssueChoice[] {
  return [...project.status_options.map((o) => ({ id: o.id, name: o.name })), { id: null, name: "No status" }];
}

/** The priority menu: "No priority", then the Project's mapped options in its order. */
export function priorityChoices(project: Project): NewIssueChoice[] {
  return [{ id: null, name: "No priority" }, ...project.priority_options.map((o) => ({ id: o.id, name: o.name }))];
}

/**
 * The status a new issue starts with: the Project's initial status, from one source (owner,
 * 2026-12-11). While GitHub's "Item added to project" is on, the status it puts, as pard learned
 * it (Todo, else the first option, until then); while it is off, the one chosen in Sources, else
 * the first option.
 */
export function defaultStatus(project: Project): string | null {
  const find = (id: string | null) => project.status_options.find((o) => o.id === id);
  const first = project.status_options[0];
  if (project.status_set_by_github) {
    const todo = project.status_options.find((o) => o.meaning === "Todo");
    return (find(project.github_status) ?? todo ?? first)?.id ?? null;
  }
  return (find(project.initial_status) ?? first)?.id ?? null;
}

/** What the form sends, once its title is set. */
export interface NewIssueDraft {
  repo: string;
  title: string;
  body: string;
  /** `null`: no chosen Project links the repository. */
  project: Project | null;
  /** The status the form shows. */
  statusId: string | null;
  /** Whether the user chose the status, rather than leaving the Project's default. */
  statusPicked: boolean;
  priorityId: string | null;
}

/** The form's status and priority for one Project, and whether the user chose the status. */
export interface NewIssuePick {
  status: string | null;
  priority: string | null;
  statusPicked: boolean;
}

/**
 * Where the form's picks start for `project`: its default status, untouched, or what a refused
 * issue was made with. A refused issue sent with no status while GitHub decides starts untouched
 * again on the default.
 */
export function initialPick(project: Project, start: NewIssueStart | null): NewIssuePick {
  const untouched = { status: defaultStatus(project), priority: null, statusPicked: false };
  if (start === null || start.projectId !== project.id) return untouched;
  if (start.statusId === null && project.status_set_by_github) return { ...untouched, priority: start.priorityId };
  return { status: start.statusId, priority: start.priorityId, statusPicked: true };
}

/**
 * The status the new issue is sent with: none while GitHub's "Item added to project" sets it and
 * the user left the default (owner, 2026-12-11: one source for the initial status, GitHub's
 * then), else the one shown.
 */
export function statusToSend(draft: NewIssueDraft): string | null {
  return draft.project?.status_set_by_github === true && !draft.statusPicked ? null : draft.statusId;
}

/** Why the form cannot create the issue yet; `null` when it can. */
export function draftProblem(draft: Pick<NewIssueDraft, "repo" | "title">): string | null {
  if (draft.repo === "") return "Choose a repository.";
  if (draft.title.trim() === "") return "An issue needs a title.";
  return null;
}

/** Whether cancelling would drop text the user typed. */
export function hasTypedText(title: string, body: string): boolean {
  return title.trim() !== "" || body.trim() !== "";
}

/** A temporary id for a new issue: `new-` and a random UUID, unique in this app. */
export function temporaryId(random: () => string = () => crypto.randomUUID()): string {
  return `${NEW_ISSUE_PREFIX}${random()}`;
}

/** The temporary id of a new issue's item, as the engine gives it (`model::new_item_id`). */
export function temporaryItemId(issueId: string): string {
  return `${issueId}:item`;
}

/** The Project part of the `create_issue` command. */
export function projectArgument(draft: NewIssueDraft): NewIssueProjectView_Deserialize | null {
  return draft.project === null
    ? null
    : { project_id: draft.project.id, status_option_id: statusToSend(draft), priority_option_id: draft.priorityId };
}

/**
 * The store as it is once the issue is created: the new issue, number 0 and a pending write, and
 * its item in the Project with the status and priority sent, at once, before the engine answers.
 * The engine then shows the same ids until GitHub answers. A status left to GitHub shows once a
 * read brings it.
 */
export function withNewIssue(store: Store, issueId: string, draft: NewIssueDraft): Store {
  const issue: Issue = {
    node_id: issueId,
    repo: draft.repo,
    number: 0,
    title: draft.title.trim(),
    body: draft.body,
    state: "Open",
    labels: [],
    assignees: [],
    updated_at: "",
    sub_issues: [],
    blocked_by: [],
    planning: NO_PLANNING,
    write: { state: "Pending" },
  };
  const issues = new Map(store.issues);
  issues.set(issueId, issue);
  const project = draft.project;
  if (project === null) return { ...store, issues };
  const fields: Record<string, string> = {};
  const name = (options: readonly { id: string; name: string }[], id: string | null) =>
    options.find((o) => o.id === id)?.name ?? null;
  const status = name(project.status_options, statusToSend(draft));
  const priority = name(project.priority_options, draft.priorityId);
  if (project.status_field_name !== null && status !== null) fields[project.status_field_name] = status;
  if (project.priority_field_name !== null && priority !== null) fields[project.priority_field_name] = priority;
  const item: ProjectItem = {
    node_id: temporaryItemId(issueId),
    project_id: project.id,
    content_id: issueId,
    fields,
    updated_at: "",
    write: { state: "Pending" },
  };
  const items = new Map(store.items);
  items.set(item.node_id, item);
  return { ...store, issues, items };
}

/** Whether the issue is a new one GitHub refused: `Enter` makes it again, `Delete` discards it. */
export function isRefusedNew(issue: Pick<Issue, "node_id" | "write">): boolean {
  return isNew(issue) && issue.write?.state === "Rejected";
}

/**
 * The form opened again on a refused new issue (decision log 2026-12-11, a refused create): what
 * it was made with and GitHub's reason. Creating from it replaces it; discarding the form
 * discards it.
 */
export interface NewIssueStart {
  /** The refused issue's temporary `node_id`. */
  replaces: string;
  repo: string;
  title: string;
  body: string;
  /** The Project it was going into, with the status and priority picked. */
  projectId: string | null;
  statusId: string | null;
  priorityId: string | null;
  reason: string;
}

/** The form's start from what `refused_create` answers for the issue `issueId`. */
export function refusedStart(issueId: string, made: RefusedCreateView_Serialize): NewIssueStart {
  return {
    replaces: issueId,
    repo: made.repo,
    title: made.title,
    body: made.body,
    projectId: made.project_id,
    statusId: made.status_option_id,
    priorityId: made.priority_option_id,
    reason: made.reason,
  };
}

/** The repositories the form offers: a refused issue's own comes first when no longer chosen. */
export function startRepos(repos: readonly string[], start: NewIssueStart | null): readonly string[] {
  return start === null || repos.includes(start.repo) ? repos : [start.repo, ...repos];
}

/** The store without the new issue `issueId` and its item: it was discarded or made again. */
export function withoutNewIssue(store: Store, issueId: string): Store {
  const issues = new Map(store.issues);
  issues.delete(issueId);
  const items = new Map(store.items);
  items.delete(temporaryItemId(issueId));
  return { ...store, issues, items };
}
