import type { NewIssuePlanningView_Deserialize, RefusedCreateView_Serialize } from "../ipc/bindings.ts";
import { isNew, NEW_ISSUE_PREFIX, NO_PLANNING, type Issue, type Store } from "../store/store.ts";
import { closesIssue, fieldOptions, milestoneOf, milestoneOptions, planningFor, same, type MilestoneOption } from "./planning.ts";
import { inSource, labelsForNewIssue, type PardProject } from "./project-sources.ts";

// The new-issue form (docs/prd.md › Keyboard: C; ADR-0012, ADR-0013). Pure: the form only
// renders what these functions return. The issue's own planning is picked by name, and a pard
// project's label rides on the issue so it shows in that project.

/**
 * The repositories a new issue can go to: those of the scope's pard project first, then every
 * chosen one, each once.
 */
export function newIssueRepos(inScope: readonly string[], chosen: readonly string[]): string[] {
  return [...new Set([...inScope, ...chosen])];
}

/**
 * The repository the form starts on: the only one of the scope's project, else the one the last
 * issue went to, else the first choice. `null` with no choice.
 */
export function defaultRepo(choices: readonly string[], scoped: readonly string[], lastUsed: string | null): string | null {
  const only = scoped.length === 1 ? scoped[0] : undefined;
  if (only !== undefined && choices.includes(only)) return only;
  if (lastUsed !== null && choices.includes(lastUsed)) return lastUsed;
  return choices[0] ?? null;
}

/** What one repository offers a new issue; each part only when it has it. */
export interface RepoOffer {
  /** The statuses a person can pick, in GitHub's order. */
  statuses: string[];
  /** The status GitHub gives a new issue: Backlog. Shown as the default, sent only if picked. */
  defaultStatus: string | null;
  priorities: string[];
  estimates: string[];
  milestones: MilestoneOption[];
}

export function repoOffer(store: Store, repo: string): RepoOffer {
  const planning = planningFor(store, repo);
  const statuses = planning?.statuses ?? [];
  const backlog = statuses.find((s) => same(s.name, "Backlog")) ?? statuses.find((s) => s.category === "Backlog");
  return {
    statuses: statuses.map((s) => s.name),
    defaultStatus: backlog?.name ?? null,
    priorities: fieldOptions(store, [repo], "priority"),
    estimates: fieldOptions(store, [repo], "effort"),
    milestones: milestoneOptions(store, [repo]),
  };
}

/** What the form picked, by name; `null` leaves a field to GitHub. */
export interface NewIssuePicks {
  status: string | null;
  priority: string | null;
  effort: string | null;
  milestone: string | null;
  labels: readonly string[];
}

export const NO_PICKS: NewIssuePicks = { status: null, priority: null, effort: null, milestone: null, labels: [] };

const inList = (names: readonly string[], name: string | null): string | null =>
  name === null ? null : (names.find((n) => same(n, name)) ?? null);

/**
 * The picks that still hold in another repository: each one whose name exists there, in that
 * repository's spelling, and none of the others. Labels exist where `labels` names them.
 */
export function keepPicks(picks: NewIssuePicks, offer: RepoOffer, labels: readonly string[]): NewIssuePicks {
  return {
    status: inList(offer.statuses, picks.status),
    priority: inList(offer.priorities, picks.priority),
    effort: inList(offer.estimates, picks.effort),
    milestone: inList(offer.milestones.map((m) => m.title), picks.milestone),
    labels: picks.labels.flatMap((label) => inList(labels, label) ?? []),
  };
}

/** The labels a new issue in `repo` starts with inside the scope's project, so it shows up there. */
export function startLabels(project: PardProject | null, repo: string): string[] {
  return project === null ? [] : labelsForNewIssue(project, repo);
}

/** `first`, then the labels of `more` it lacks: GitHub has one label whatever its case. */
export function mergeLabels(first: readonly string[], more: readonly string[]): string[] {
  return [...first, ...more.filter((label) => !first.some((l) => same(l, label)))];
}

/**
 * A line saying the issue will not show in the project, when the labels picked no longer let it
 * in; `null` when it will, or when there is no project.
 */
export function leavesProject(project: PardProject | null, repo: string, labels: readonly string[]): string | null {
  if (project === null) return null;
  const asIssue = { repo, labels: labels.map((name) => ({ name, color: "" })) };
  if (project.sources.some((source) => inSource(asIssue, source))) return null;
  const needed = project.sources.flatMap((s) => (same(s.repo, repo) && s.label !== null ? [s.label] : []));
  const which = needed.length === 0 ? "its repository" : needed.map((n) => `“${n}”`).join(" or ");
  return `Without ${which} this issue will not show in ${project.name}.`;
}

/** Labels of the issues in the store for `repo`, plus `extra`, each once, by name. */
export function knownLabels(store: Store, repo: string, extra: readonly string[]): string[] {
  const names = new Map<string, string>();
  for (const name of extra) names.set(name.toLowerCase(), name);
  for (const issue of store.issues.values()) {
    if (!same(issue.repo, repo)) continue;
    for (const label of issue.labels) if (!names.has(label.name.toLowerCase())) names.set(label.name.toLowerCase(), label.name);
  }
  return [...names.values()].sort((a, b) => a.localeCompare(b));
}

/** What the form sends, once its title is set. */
export interface NewIssueDraft {
  repo: string;
  title: string;
  body: string;
  /** Only what the user picked: no status unless one was chosen (GitHub starts an issue in Backlog). */
  planning: NewIssuePlanningView_Deserialize;
  labels: string[];
}

/** The draft for `picks`: by name, `null` for what was left alone. */
export function draftOf(repo: string, title: string, body: string, picks: NewIssuePicks): NewIssueDraft {
  return {
    repo,
    title,
    body,
    planning: { status: picks.status, priority: picks.priority, effort: picks.effort, milestone: picks.milestone },
    labels: [...picks.labels],
  };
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

/**
 * The store as it is once the issue is created: the new issue, number 0 and a pending write,
 * with every pick on it, at once, before the engine answers. A status left to GitHub shows once
 * a read brings it.
 */
export function withNewIssue(store: Store, issueId: string, draft: NewIssueDraft): Store {
  const planning = planningFor(store, draft.repo);
  const status = draft.planning.status == null ? undefined : planning?.statuses.find((s) => same(s.name, draft.planning.status ?? ""));
  const milestone = draft.planning.milestone == null ? undefined : milestoneOf(store, draft.repo, draft.planning.milestone);
  const issue: Issue = {
    node_id: issueId,
    repo: draft.repo,
    number: 0,
    title: draft.title.trim(),
    body: draft.body,
    state: status !== undefined && closesIssue(status.category) ? "Closed" : "Open",
    labels: draft.labels.map((name) => ({ name, color: labelColor(store, draft.repo, name) })),
    assignees: [],
    updated_at: "",
    sub_issues: [],
    blocked_by: [],
    planning: {
      ...NO_PLANNING,
      status: status === undefined ? null : { name: status.name, category: status.category },
      priority: draft.planning.priority ?? null,
      effort: draft.planning.effort ?? null,
      milestone:
        draft.planning.milestone == null
          ? null
          : { number: milestone?.number ?? 0, title: milestone?.title ?? draft.planning.milestone },
    },
    write: { state: "Pending" },
  };
  const issues = new Map(store.issues);
  issues.set(issueId, issue);
  return { ...store, issues };
}

/** A label's color as an issue of `repo` in the store already shows it; empty when none does. */
function labelColor(store: Store, repo: string, name: string): string {
  for (const issue of store.issues.values()) {
    if (!same(issue.repo, repo)) continue;
    const found = issue.labels.find((l) => same(l.name, name));
    if (found !== undefined) return found.color;
  }
  return "";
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
  picks: NewIssuePicks;
  reason: string;
}

/** The form's start from what `refused_create` answers for the issue `issueId`. */
export function refusedStart(issueId: string, made: RefusedCreateView_Serialize): NewIssueStart {
  return {
    replaces: issueId,
    repo: made.repo,
    title: made.title,
    body: made.body,
    picks: {
      status: made.planning.status ?? null,
      priority: made.planning.priority ?? null,
      effort: made.planning.effort ?? null,
      milestone: made.planning.milestone ?? null,
      labels: made.labels,
    },
    reason: made.reason,
  };
}

/** The repositories the form offers: a refused issue's own comes first when no longer chosen. */
export function startRepos(repos: readonly string[], start: NewIssueStart | null): readonly string[] {
  return start === null || repos.includes(start.repo) ? repos : [start.repo, ...repos];
}

/** The store without the new issue `issueId`: it was discarded or made again. */
export function withoutNewIssue(store: Store, issueId: string): Store {
  const issues = new Map(store.issues);
  issues.delete(issueId);
  return { ...store, issues };
}
