import type { PlanningChangeView_Deserialize, StatusCategoryView } from "../ipc/bindings.ts";
import { issueByKey, planningOf, type Issue, type RepoMilestone, type RepoPlanning, type Store } from "../store/store.ts";
import { cannotWrite } from "./issue-edit.ts";

// The rules of an issue's own planning (ADR-0012): the tone of a status, the order of statuses,
// priorities, estimates and milestones, what a menu offers for one issue or many, and the store
// as it is once a change is made. The only place that decides them: the list, the board, the
// detail, the menus and the new-issue form only render what these functions return.

/** The colour family of a status marker, one of the `status/*` tokens. */
export type StatusTone = "backlog" | "todo" | "in-progress" | "done" | "canceled";
/** The marker of a priority, one of the `priority/*` tokens. */
export type PriorityLevel = "urgent" | "high" | "medium" | "low" | "none";
/** What `S`, `P`, `M` and `Shift E` change. GitHub's Effort field is called Estimate on screen. */
export type PlanningField = "Status" | "Priority" | "Estimate" | "Milestone";

/** The groups of issues with no status: open ones, then closed ones. */
export const NO_STATUS = "No status";
export const CLOSED = "Closed";

/** The only table that turns a status into a colour: by its category, never by its name. */
const CATEGORY_TONE: Record<StatusCategoryView, StatusTone> = {
  Backlog: "backlog",
  Planned: "todo",
  Started: "in-progress",
  Completed: "done",
  NotPlanned: "canceled",
  Duplicate: "canceled",
  Other: "todo",
};

/** The order of statuses no repository offers: by stage, the closed ones last. */
const CATEGORY_ORDER: readonly StatusCategoryView[] = [
  "Backlog",
  "Planned",
  "Started",
  "Other",
  "Completed",
  "NotPlanned",
  "Duplicate",
];

export function categoryTone(category: StatusCategoryView): StatusTone {
  return CATEGORY_TONE[category];
}

/** Whether GitHub closes an issue that has a status of this category. */
export function closesIssue(category: StatusCategoryView): boolean {
  return category === "Completed" || category === "NotPlanned" || category === "Duplicate";
}

/** Names compare as GitHub does: ignoring case and the spaces around them. */
export const same = (a: string, b: string): boolean => a.trim().toLowerCase() === b.trim().toLowerCase();
const keyOf = (name: string): string => name.trim().toLowerCase();

/** What `repo` offers to plan with, found ignoring case; `undefined` until it is first read. */
export function planningFor(store: Store, repo: string): RepoPlanning | undefined {
  const exact = planningOf(store, repo);
  if (exact !== undefined) return exact;
  for (const planning of store.planning.values()) if (same(planning.repo, repo)) return planning;
  return undefined;
}

/** One status group or board column. */
export interface StatusEntry {
  name: string;
  /** `null` for No status and Closed, which GitHub has no category for. */
  category: StatusCategoryView | null;
  /** Some repository in view offers it (so a person can pick it). */
  offered: boolean;
}

export function entryTone(entry: Pick<StatusEntry, "name" | "category">): StatusTone {
  if (entry.category !== null) return CATEGORY_TONE[entry.category];
  return entry.name === CLOSED ? "done" : "backlog";
}

/** The group an issue is in: its status, else Closed or No status. */
export function groupOf(issue: Pick<Issue, "planning" | "state">): string {
  return issue.planning.status?.name ?? (issue.state === "Closed" ? CLOSED : NO_STATUS);
}

function categoryRank(category: StatusCategoryView | null): number {
  return category === null ? CATEGORY_ORDER.length : CATEGORY_ORDER.indexOf(category);
}

/**
 * The statuses to show, in order: those the repositories in view offer, in GitHub's order (the
 * first repository first, then the new names of the next); then a status an issue shows that no
 * repository offers, by category and then name; then "No status" for an open issue GitHub gave
 * none, and "Closed" for a closed one. The last two only when an issue needs them.
 */
export function statusEntries(
  store: Store,
  repos: readonly string[],
  issues: readonly Pick<Issue, "planning" | "state">[],
): StatusEntry[] {
  const entries = new Map<string, StatusEntry>();
  for (const repo of repos) {
    for (const status of planningFor(store, repo)?.statuses ?? []) {
      const key = keyOf(status.name);
      if (!entries.has(key)) entries.set(key, { name: status.name, category: status.category, offered: true });
    }
  }
  const extras = new Map<string, StatusEntry>();
  let noStatus = false;
  let closed = false;
  for (const { planning, state } of issues) {
    const status = planning.status;
    if (status === null) {
      if (state === "Closed") closed = true;
      else noStatus = true;
      continue;
    }
    const key = keyOf(status.name);
    if (!entries.has(key) && !extras.has(key)) {
      extras.set(key, { name: status.name, category: status.category, offered: false });
    }
  }
  const unlisted = [...extras.values()].sort(
    (a, b) => categoryRank(a.category) - categoryRank(b.category) || a.name.localeCompare(b.name),
  );
  return [
    ...entries.values(),
    ...unlisted,
    ...(noStatus ? [{ name: NO_STATUS, category: null, offered: false }] : []),
    ...(closed ? [{ name: CLOSED, category: null, offered: false }] : []),
  ];
}

/** The options of the owner's Priority or Effort field of each repository, in their own order, each name once. */
export function fieldOptions(store: Store, repos: readonly string[], field: "priority" | "effort"): string[] {
  const names = new Map<string, string>();
  for (const repo of repos) {
    for (const option of planningFor(store, repo)?.[field]?.options ?? []) {
      if (!names.has(keyOf(option.name))) names.set(keyOf(option.name), option.name);
    }
  }
  return [...names.values()];
}

const PRIORITY_LEVELS: readonly [RegExp, PriorityLevel][] = [
  [/^(p0|urgent|critical)$/, "urgent"],
  [/^(p1|high)$/, "high"],
  [/^(p2|medium|normal)$/, "medium"],
  [/^(p[3-9]|low)$/, "low"],
];

/** The marker of a priority, by its name: `P0`/`Urgent` to `P3`/`Low`; anything else has none. */
export function priorityLevel(value: string | null): PriorityLevel {
  if (value === null) return "none";
  const n = value.trim().toLowerCase();
  return PRIORITY_LEVELS.find(([re]) => re.test(n))?.[1] ?? "none";
}

/** The place of `name` among `options` (their own order); a name no option has goes last. */
export function optionRank(options: readonly string[], name: string): number {
  const at = options.findIndex((o) => same(o, name));
  return at === -1 ? options.length : at;
}

/** A milestone a person can pick. */
export interface MilestoneOption {
  title: string;
  /** `2026-12-20`, or `null` with no due date. */
  due: string | null;
}

const dueDay = (milestone: Pick<RepoMilestone, "due_on">): string | null =>
  milestone.due_on == null || milestone.due_on === "" ? null : milestone.due_on.slice(0, 10);

/**
 * The open milestones of the repositories, each title once (one that several repositories share
 * by title is one choice, with the earliest date): dated ones first by due date, then the rest
 * by title.
 */
export function milestoneOptions(store: Store, repos: readonly string[]): MilestoneOption[] {
  const found = new Map<string, MilestoneOption>();
  for (const milestone of store.milestones.values()) {
    if (!same(milestone.state, "open") || !repos.some((repo) => same(repo, milestone.repo))) continue;
    const key = keyOf(milestone.title);
    const due = dueDay(milestone);
    const known = found.get(key);
    if (known === undefined) found.set(key, { title: milestone.title, due });
    else if (due !== null && (known.due === null || due < known.due)) known.due = due;
  }
  return [...found.values()].sort((a, b) => {
    if (a.due !== null && b.due !== null) return a.due.localeCompare(b.due) || a.title.localeCompare(b.title);
    if (a.due !== null || b.due !== null) return a.due === null ? 1 : -1;
    return a.title.localeCompare(b.title);
  });
}

/** Whether a due date has passed: the day before today or earlier. */
export function isOverdue(due: string | null, now: Date): boolean {
  if (due === null) return false;
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
  return due < today;
}

const DUE_FORMAT = new Intl.DateTimeFormat("en", { month: "short", day: "numeric", timeZone: "UTC" });
const DUE_FORMAT_YEAR = new Intl.DateTimeFormat("en", { month: "short", day: "numeric", year: "numeric", timeZone: "UTC" });

/** What goes next to a milestone: its date, and `overdue` in words when it has passed. */
export function dueText(due: string | null, now: Date): string | null {
  if (due === null) return null;
  const date = new Date(`${due}T00:00:00Z`);
  const text = (date.getUTCFullYear() === now.getFullYear() ? DUE_FORMAT : DUE_FORMAT_YEAR).format(date);
  return isOverdue(due, now) ? `${text} · overdue` : text;
}

/** The open milestone of `repo` titled `title`, found ignoring case. */
export function milestoneOf(store: Store, repo: string, title: string): RepoMilestone | undefined {
  for (const milestone of store.milestones.values()) {
    if (same(milestone.repo, repo) && same(milestone.state, "open") && same(milestone.title, title)) return milestone;
  }
  return undefined;
}

/** One option of a planning menu. `id` is what it sends (`null`: it clears the field). */
export interface PlanningChoice {
  id: string | null;
  name: string;
  /** The status marker; `null` for the other fields. */
  tone: StatusTone | null;
  /** The priority marker; `null` for the other fields. */
  level: PriorityLevel | null;
  /** Next to a milestone: its date, `overdue` in words when it has passed. */
  detail: string | null;
  overdue: boolean;
  /** Some repository of the selection cannot take it; `reason` says which. */
  disabled: boolean;
  reason: string | null;
}

/** What a planning menu is for: one issue, or a selection that may span repositories. */
export interface PlanningMenu {
  field: PlanningField;
  /** `owner/name#1` for one issue, `N issues` for many. */
  label: string;
  /** Stable key for React remounting when the target changes. */
  menuKey: string;
  /** The options list's accessible name. */
  fieldName: string;
  choices: PlanningChoice[];
  /** The option every issue shares; `null` when they differ. */
  current: PlanningChoice | null;
  /** Said where the list would be empty: the options are not read yet, or no repository has the field. */
  empty: string | null;
  /** The issues the change goes to. */
  issueIds: string[];
  /** Selected issues that cannot be changed (not on GitHub yet, not loaded). */
  skipped: number;
}

export type PlanningPlan = { kind: "menu"; target: PlanningMenu } | { kind: "note"; text: string };

export const READING = "Reading the options from GitHub…";

const FIELD_NAME: Record<PlanningField, string> = {
  Status: "Status",
  Priority: "Priority",
  Estimate: "Estimate",
  Milestone: "Milestone",
};
export const CLEAR_NAME: Record<Exclude<PlanningField, "Status">, string> = {
  Priority: "No priority",
  Estimate: "No estimate",
  Milestone: "No milestone",
};

const choice = (id: string | null, name: string, extra: Partial<PlanningChoice> = {}): PlanningChoice => ({
  id,
  name,
  tone: null,
  level: null,
  detail: null,
  overdue: false,
  disabled: false,
  reason: null,
  ...extra,
});

/** What an issue shows for `field`, as the name an option would have; `null` when empty. */
export function valueOf(issue: Pick<Issue, "planning">, field: PlanningField): string | null {
  const p = issue.planning;
  switch (field) {
    case "Status":
      return p.status?.name ?? null;
    case "Priority":
      return p.priority;
    case "Estimate":
      return p.effort;
    case "Milestone":
      return p.milestone?.title ?? null;
  }
}

/** The repositories of these issues, each once, in the order they first appear. */
function reposOf(issues: readonly Issue[]): string[] {
  const repos: string[] = [];
  for (const { repo } of issues) if (!repos.some((r) => same(r, repo))) repos.push(repo);
  return repos;
}

function listOf(repos: readonly string[]): string {
  return repos.length <= 2 ? repos.join(" and ") : `${repos[0]} and ${repos.length - 1} more`;
}

/** The repositories that do not offer `value` of `field`, each with what it lacks. */
function lacking(
  store: Store,
  repos: readonly string[],
  field: PlanningField,
  value: string | null,
): string | null {
  const missing: string[] = [];
  for (const repo of repos) {
    const planning = planningFor(store, repo);
    if (planning === undefined) continue;
    if (field === "Status") {
      if (value !== null && !planning.statuses.some((s) => same(s.name, value))) missing.push(repo);
    } else if (field === "Milestone") {
      if (value !== null && milestoneOf(store, repo, value) === undefined) missing.push(repo);
    } else {
      const offered = field === "Priority" ? planning.priority : planning.effort;
      if (offered === null || (value !== null && !offered.options.some((o) => same(o.name, value)))) {
        missing.push(repo);
      }
    }
  }
  if (missing.length === 0) return null;
  const who = listOf(missing);
  if (field === "Priority" || field === "Estimate") {
    const withoutField = missing.filter((repo) => {
      const planning = planningFor(store, repo);
      return (field === "Priority" ? planning?.priority : planning?.effort) === null;
    });
    if (withoutField.length === missing.length) return `${who} has no ${field} field`;
  }
  const what = field === "Milestone" ? `open milestone “${value}”` : `${field.toLowerCase()} “${value}”`;
  return `${who} has no ${what}`;
}

/**
 * Plans the menu of `field` for the issues `keys` names, one or many, across repositories.
 *
 * - A value is offered when at least one repository of the selection offers it. The engine is
 *   all or nothing, so one that some of them lack is listed disabled, saying which.
 * - The current value is checked only when every issue shares it.
 * - While a repository's options are not read yet, the list says so instead of showing nothing.
 */
export function planningPlan(
  store: Store,
  keys: readonly string[],
  field: PlanningField,
  now: Date = new Date(),
): PlanningPlan {
  if (keys.length === 0) return { kind: "note", text: "No issues selected." };
  const issues: Issue[] = [];
  let skipped = 0;
  let firstReason: string | null = null;
  for (const key of keys) {
    const issue = issueByKey(store, key);
    const why = issue === undefined ? `${key} is not loaded.` : cannotWrite(issue);
    if (issue === undefined || why !== null) {
      skipped++;
      firstReason ??= why;
      continue;
    }
    issues.push(issue);
  }
  if (issues.length === 0) {
    return { kind: "note", text: keys.length === 1 ? (firstReason ?? "") : `None of the ${keys.length} selected issues can be changed yet.` };
  }

  const repos = reposOf(issues);
  const label = keys.length === 1 ? (keys[0] as string) : `${keys.length} issues`;
  const base = {
    field,
    label,
    menuKey: keys.length === 1 ? `${label} ${field}` : `bulk:${keys.length}:${field}:${repos.join(",")}`,
    fieldName: FIELD_NAME[field],
    issueIds: issues.map((i) => i.node_id),
    skipped,
  };
  if (repos.some((repo) => planningFor(store, repo) === undefined)) {
    return { kind: "menu", target: { ...base, choices: [], current: null, empty: READING } };
  }

  const offer = (id: string, name: string, extra: Partial<PlanningChoice> = {}): PlanningChoice => {
    const reason = lacking(store, repos, field, id);
    return choice(id, name, { ...extra, disabled: reason !== null, reason });
  };
  const choices: PlanningChoice[] = [];
  let empty: string | null = null;
  switch (field) {
    case "Status": {
      const seen = new Set<string>();
      for (const repo of repos) {
        for (const s of planningFor(store, repo)?.statuses ?? []) {
          if (seen.has(keyOf(s.name))) continue;
          seen.add(keyOf(s.name));
          choices.push(offer(s.name, s.name, { tone: CATEGORY_TONE[s.category] }));
        }
      }
      break;
    }
    case "Priority":
    case "Estimate": {
      const clear = choice(null, CLEAR_NAME[field], { level: field === "Priority" ? "none" : null });
      const reason = lacking(store, repos, field, null);
      choices.push({ ...clear, disabled: reason !== null, reason });
      const names = fieldOptions(store, repos, field === "Priority" ? "priority" : "effort");
      for (const name of names) {
        choices.push(offer(name, name, { level: field === "Priority" ? priorityLevel(name) : null }));
      }
      if (names.length === 0) {
        choices.length = 0;
        empty = `${lacking(store, repos, field, null) ?? `No ${field} options`}.`;
      }
      break;
    }
    case "Milestone": {
      choices.push(choice(null, CLEAR_NAME.Milestone));
      for (const m of milestoneOptions(store, repos)) {
        choices.push(offer(m.title, m.title, { detail: dueText(m.due, now), overdue: isOverdue(m.due, now) }));
      }
      break;
    }
  }

  const values = issues.map((i) => valueOf(i, field));
  const first = values[0] ?? null;
  const shared = values.every((v) => (v === null ? first === null : first !== null && same(v, first)));
  const current = !shared
    ? null
    : (choices.find((c) => (first === null ? c.id === null : c.id !== null && same(c.id, first))) ?? null);
  return { kind: "menu", target: { ...base, choices, current, empty } };
}

/** The command that makes `choice` the value of `field`. */
export function planningChange(field: PlanningField, picked: Pick<PlanningChoice, "id">): PlanningChangeView_Deserialize {
  switch (field) {
    case "Status":
      return { kind: "Status", name: picked.id ?? "" };
    case "Priority":
      return { kind: "Priority", name: picked.id };
    case "Estimate":
      return { kind: "Effort", name: picked.id };
    case "Milestone":
      return { kind: "Milestone", title: picked.id };
  }
}

/**
 * The store as it is once the change is made: each issue shows the new value and a pending
 * write, and a status also opens or closes it, at once, before the engine answers (ADR-0005
 * point 1). The engine's `changed` then replaces the issue with its own copy.
 */
export function withPlanning(store: Store, issueIds: readonly string[], change: PlanningChangeView_Deserialize): Store {
  const issues = new Map(store.issues);
  let changed = false;
  for (const id of issueIds) {
    const issue = issues.get(id);
    if (issue === undefined) continue;
    const planning = { ...issue.planning };
    let state = issue.state;
    switch (change.kind) {
      case "Status": {
        const known = planningFor(store, issue.repo)?.statuses.find((s) => same(s.name, change.name));
        // Without the repository's options the category is not known: the status is shown, the state kept.
        planning.status = { name: known?.name ?? change.name, category: known?.category ?? issue.planning.status?.category ?? "Other" };
        if (known !== undefined) state = closesIssue(known.category) ? "Closed" : "Open";
        break;
      }
      case "Priority":
        planning.priority = change.name ?? null;
        break;
      case "Effort":
        planning.effort = change.name ?? null;
        break;
      case "Milestone": {
        const found = change.title == null ? undefined : milestoneOf(store, issue.repo, change.title);
        planning.milestone = change.title == null ? null : { number: found?.number ?? 0, title: found?.title ?? change.title };
        break;
      }
    }
    issues.set(id, { ...issue, planning, state, write: { state: "Pending" } });
    changed = true;
  }
  return changed ? { ...store, issues } : store;
}

/** Where to turn on Priority, for an owner that has no such field. */
export interface PriorityHint {
  owner: string;
  text: string;
  /** The settings page on github.com. */
  url: string;
}

/**
 * One hint per owner of the repositories in view that has no Priority field: the account's own
 * issue fields page for the signed-in user, the organization's for an organization. Nothing for
 * a repository whose options are not read yet, an owner that has the field, or another person's
 * account: only they can turn it on.
 */
export function priorityHints(store: Store, repos: readonly string[], viewer: string | null): PriorityHint[] {
  const hints: PriorityHint[] = [];
  for (const repo of repos) {
    const planning = planningFor(store, repo);
    if (planning === undefined || planning.priority !== null) continue;
    const owner = repo.slice(0, repo.indexOf("/"));
    if (hints.some((h) => same(h.owner, owner))) continue;
    const own = viewer !== null && same(owner, viewer);
    if (!own && !planning.in_organization) continue;
    hints.push({
      owner,
      text: `Turn on Priority for ${owner} on GitHub`,
      url: own
        ? "https://github.com/settings/issue-fields"
        : `https://github.com/organizations/${owner}/settings/issue-fields`,
    });
  }
  return hints;
}
