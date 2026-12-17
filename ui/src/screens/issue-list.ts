import type { ItemWriteView, PriorityLevelView, PrGroupView, StatusMeaningView } from "../ipc/bindings.ts";
import type { LabelView } from "../ipc/bindings.ts";
import type { PrIconState } from "../icons/GitHubIcons.tsx";
import {
  allIssues,
  issueKey,
  itemsOfIssue,
  projectById,
  type Issue,
  type Project,
  type ProjectItem,
  type PullRequest,
  type Store,
} from "../store/store.ts";
import { pressed, type KeyPress, type ShortcutId } from "../shortcuts/registry.ts";

// The issue list (docs/prd.md › Screens): grouped by Project status, filtered by label, priority,
// cycle and text, moved through with J/K. Pure: the screen only renders what these functions
// return.

/**
 * The Project fields read while a Project's fields are not loaded yet (or the Project is not in
 * the store), matched by name, ignoring case. Once loaded, the Project's mapping names them.
 */
export const STATUS_FIELD = "Status";
export const PRIORITY_FIELD = "Priority";

/** Groups for issues with no Project status: open ones, then closed ones. */
export const NO_STATUS = "No status";
export const CLOSED = "Closed";

/** An issue as the list shows it. */
export interface ListIssue {
  issue: Issue;
  /** `owner/name#12`: what focus and `onOpen` use. */
  key: string;
  /** From the first chosen Project that holds the issue; `null` when none sets it. */
  status: string | null;
  priority: string | null;
  cycle: string | null;
  /** The priority's marker: from the Project's priority options, else from the value's name. */
  level: PriorityLevel;
  /** The latest change made in pard to the issue (title, body, state, creation), else to that
   * Project's item, while unsettled or refused.
   */
  write: ItemWriteView | null;
  /** The active chosen Project giving this issue its status/priority/cycle, or `null` when none. */
  projectId: string | null;
  /** Title of `projectId`, or `null` when none or not loaded yet. */
  projectTitle: string | null;
  /** All Project ids holding this issue, in `projectOrder` order. */
  projectIds: readonly string[];
}

/** The colour family of a status or priority marker, one of the `status/*` and `priority/*` tokens. */
export type StatusTone = "backlog" | "todo" | "in-progress" | "done" | "canceled";
export type PriorityLevel = "urgent" | "high" | "medium" | "low" | "none";

export interface Filters {
  /** Part of the title, ignoring case; blank keeps everything. */
  text: string;
  /** Keeps issues with this label; `null` keeps everything. */
  label: string | null;
  /** Keeps issues with this priority; `null` keeps everything, `NO_PRIORITY` those without one. */
  priority: string | null;
  /** Keeps issues in this cycle; `null` keeps everything, `NO_CYCLE` those without one. */
  cycle: string | null;
  /** Keeps issues in this Project; `null` keeps all, `NO_PROJECT` those in no chosen Project. */
  project: string | null;
  /** Keeps issues of this repository (`owner/name`); `null` keeps all. */
  repo: string | null;
}

export const NO_PRIORITY = "";
export const NO_CYCLE = "";
export const NO_PROJECT = "";
export const NO_FILTERS: Filters = { text: "", label: null, priority: null, cycle: null, project: null, repo: null };

/**
 * The effective Project order for display and editing: when scoped to a single Project, that
 * Project takes precedence so status, priority, cycle and edits target it (ADR-0011).
 */
export function scopedProjectOrder(projectOrder: readonly string[], projectFilter: string | null): readonly string[] {
  return projectFilter !== null && projectFilter !== NO_PROJECT ? [projectFilter] : projectOrder;
}

/**
 * A list row. An issue row carries its group's name and its place among all the issues (from 1),
 * because the list is virtualized: a screen reader hears them from the option itself, since the
 * group header may not be in the DOM and is hidden from it anyway (a listbox holds only options).
 */
export type Row =
  | { kind: "group"; name: string; count: number; tone: StatusTone }
  | { kind: "issue"; item: ListIssue; group: string; position: number; tone: StatusTone };

/** Height of each row kind, in px (docs/design.md › Component measurements). */
export const GROUP_HEIGHT = 36;
export const ISSUE_HEIGHT = 44;

/** The names of the fields that play status, priority and cycle in a Project; `null` when none. */
export interface MappedFields {
  status: string | null;
  priority: string | null;
  cycle: string | null;
}

/**
 * The fields a Project maps (ADR-0011). Until its fields are loaded, or when the Project is not in
 * the store, the usual `Status` and `Priority` names are read, and no cycle.
 */
export function mappedFields(project: Project | undefined): MappedFields {
  if (project === undefined || !project.fields_loaded) {
    return { status: STATUS_FIELD, priority: PRIORITY_FIELD, cycle: null };
  }
  return { status: project.status_field_name, priority: project.priority_field_name, cycle: project.cycle_field_name };
}

/** The status, priority and cycle a Project item gives its issue, through its Project's mapping. */
export function mappedValues(
  store: Store,
  item: ProjectItem | undefined,
): { status: string | null; priority: string | null; cycle: string | null; project: Project | undefined } {
  if (item === undefined) return { status: null, priority: null, cycle: null, project: undefined };
  const project = projectById(store, item.project_id);
  const names = mappedFields(project);
  const read = (name: string | null) => (name === null ? null : field(item.fields, name));
  return { status: read(names.status), priority: read(names.priority), cycle: read(names.cycle), project };
}

/**
 * Every issue with the status, priority and cycle of the first Project in `projectOrder` (the
 * order the sources were chosen in) that holds it, read through that Project's mapping. Items of
 * Projects outside the order come last.
 */
export function listIssues(store: Store, projectOrder: readonly string[]): ListIssue[] {
  return allIssues(store).map((issue) => {
    const items = orderedItems(store, issue.node_id, projectOrder);
    const item = items[0];
    const { status, priority, cycle, project } = mappedValues(store, item);
    return {
      issue,
      key: issueKey(issue),
      status,
      priority,
      cycle,
      level: projectPriorityLevel(project, priority),
      // The issue's own change (title, body, state, creation) first, else its item's.
      write: issue.write ?? item?.write ?? null,
      projectId: item?.project_id ?? null,
      projectTitle: project?.title || null,
      projectIds: items.map((it) => it.project_id),
    };
  });
}

/**
 * The issue's Project items in `projectOrder` (source order); items of Projects outside it come
 * last. The first one sets the issue's Status and Priority, here and in the detail.
 */
export function orderedItems(store: Store, nodeId: string, projectOrder: readonly string[]): ProjectItem[] {
  const rank = (projectId: string) => {
    const at = projectOrder.indexOf(projectId);
    return at === -1 ? projectOrder.length : at;
  };
  return [...itemsOfIssue(store, nodeId)].sort((a, b) => rank(a.project_id) - rank(b.project_id));
}

/** A field's value by name, ignoring case; blank counts as unset. */
export function field(fields: Record<string, string>, name: string): string | null {
  const wanted = name.toLowerCase();
  for (const [key, value] of Object.entries(fields)) {
    if (key.toLowerCase() === wanted && value.trim() !== "") return value;
  }
  return null;
}

/** The issues that pass every filter, in the order given. */
export function filterIssues(issues: readonly ListIssue[], filters: Filters): ListIssue[] {
  const text = filters.text.trim().toLowerCase();
  return issues.filter(
    (i) =>
      (text === "" || i.issue.title.toLowerCase().includes(text)) &&
      (filters.label === null || i.issue.labels.some((l) => l.name === filters.label)) &&
      (filters.priority === null || (i.priority ?? NO_PRIORITY) === filters.priority) &&
      (filters.cycle === null || (i.cycle ?? NO_CYCLE) === filters.cycle) &&
      (filters.repo === null || i.issue.repo === filters.repo) &&
      (filters.project === null ||
        (filters.project === NO_PROJECT ? i.projectIds.length === 0 : i.projectIds.includes(filters.project))),
  );
}

/**
 * The labels, priorities and cycles present, for the filter menus: labels by name, priorities
 * from urgent down, cycles in the chosen Projects' iteration order, then any other by name.
 */
export function facets(
  issues: readonly ListIssue[],
  projects: readonly Project[] = [],
): { labels: string[]; priorities: string[]; cycles: string[] } {
  const labels = new Set<string>();
  const priorities = new Map<string, PriorityLevel>();
  const cycles = new Set<string>();
  for (const i of issues) {
    for (const l of i.issue.labels) labels.add(l.name);
    if (i.priority !== null && !priorities.has(i.priority)) priorities.set(i.priority, i.level);
    if (i.cycle !== null) cycles.add(i.cycle);
  }
  const iterationOrder = new Map<string, number>();
  for (const project of projects) {
    for (const iteration of project.iterations) {
      if (!iterationOrder.has(iteration.title)) iterationOrder.set(iteration.title, iterationOrder.size);
    }
  }
  const cycleRank = (c: string) => iterationOrder.get(c) ?? iterationOrder.size;
  return {
    labels: [...labels].sort((a, b) => a.localeCompare(b)),
    priorities: [...priorities.keys()].sort(
      (a, b) =>
        LEVEL_RANK[priorities.get(a) ?? "none"] - LEVEL_RANK[priorities.get(b) ?? "none"] || a.localeCompare(b),
    ),
    cycles: [...cycles].sort((a, b) => cycleRank(a) - cycleRank(b) || a.localeCompare(b)),
  };
}

/** The group an issue goes in: its status, or `No status` / `Closed` without one. */
export function groupOf(i: ListIssue): string {
  return i.status ?? (i.issue.state === "Closed" ? CLOSED : NO_STATUS);
}

// Groups follow the chosen Projects' Status option order. A status no Project lists (or every
// status, while no Project's fields are loaded) follows this fixed order of the usual names, then
// comes by name.
const STATUS_ORDER: readonly [RegExp, StatusTone][] = [
  [/^(backlog|icebox|triage)$/, "backlog"],
  [/^(todo|to do|ready|planned|next)$/, "todo"],
  [/^(in progress|doing|started|wip)$/, "in-progress"],
  [/^(in review|review|blocked)$/, "in-progress"],
  [/^(done|completed|closed|shipped)$/, "done"],
  [/^(canceled|cancelled|won'?t do|duplicate)$/, "canceled"],
];

function statusRank(name: string): number {
  if (name === NO_STATUS) return STATUS_ORDER.length + 1;
  if (name === CLOSED) return STATUS_ORDER.length + 2;
  const n = name.trim().toLowerCase();
  const at = STATUS_ORDER.findIndex(([re]) => re.test(n));
  return at === -1 ? STATUS_ORDER.length : at;
}

const MEANING_TONE: Record<StatusMeaningView, StatusTone> = {
  Backlog: "backlog",
  Todo: "todo",
  InProgress: "in-progress",
  Done: "done",
  Canceled: "canceled",
};

const LEVEL: Record<PriorityLevelView, PriorityLevel> = {
  Urgent: "urgent",
  High: "high",
  Medium: "medium",
  Low: "low",
};

const LEVEL_RANK: Record<PriorityLevel, number> = { urgent: 0, high: 1, medium: 2, low: 3, none: 4 };

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

/** The marker colour of a status: by the meaning the Project gives its option, else by its name. */
export function projectStatusTone(project: Project | undefined, name: string): StatusTone {
  const option = project?.status_options.find((o) => same(o.name, name));
  return option ? MEANING_TONE[option.meaning] : statusTone(name);
}

/** The marker of a priority value: by the level the Project gives its option, else by its name. */
export function projectPriorityLevel(project: Project | undefined, value: string | null): PriorityLevel {
  if (value === null) return "none";
  const option = project?.priority_options.find((o) => same(o.name, value));
  return option ? LEVEL[option.level] : priorityLevel(value);
}

/**
 * Each status the chosen Projects list, by lowercased name, with its place and tone: the first
 * Project's options in their order, then the next Project's new ones.
 */
function projectStatuses(projects: readonly Project[]): Map<string, { rank: number; tone: StatusTone }> {
  const statuses = new Map<string, { rank: number; tone: StatusTone }>();
  for (const project of projects) {
    for (const option of project.status_options) {
      const name = option.name.trim().toLowerCase();
      if (!statuses.has(name)) statuses.set(name, { rank: statuses.size, tone: MEANING_TONE[option.meaning] });
    }
  }
  return statuses;
}

/** The marker colour of a status group, by its name. */
export function statusTone(name: string): StatusTone {
  if (name === NO_STATUS) return "backlog";
  if (name === CLOSED) return "done";
  const n = name.trim().toLowerCase();
  return STATUS_ORDER.find(([re]) => re.test(n))?.[1] ?? "todo";
}

const PRIORITY_LEVELS: readonly [RegExp, PriorityLevel][] = [
  [/^(p0|urgent|critical)$/, "urgent"],
  [/^(p1|high)$/, "high"],
  [/^(p2|medium|normal)$/, "medium"],
  [/^(p[3-9]|low)$/, "low"],
];

/** The marker of a priority value: `P0`/`Urgent` to `P3`/`Low`; anything else is `none`. */
export function priorityLevel(value: string | null): PriorityLevel {
  if (value === null) return "none";
  const n = value.trim().toLowerCase();
  return PRIORITY_LEVELS.find(([re]) => re.test(n))?.[1] ?? "none";
}

/**
 * The rows to show: a header per non-empty group, in the chosen Projects' status order (`projects`
 * in source order), then its issues, most recently updated first. Statuses no Project lists come
 * after, then `No status` and `Closed`. Empty groups are not shown. A group named in
 * `collapsedGroups` keeps its header, with the full count, but not its issues; the others keep
 * the places they have with every group open, so a screen reader's count does not change.
 */
export function buildRows(
  issues: readonly ListIssue[],
  projects: readonly Project[] = [],
  collapsedGroups: ReadonlySet<string> = NO_GROUPS,
): Row[] {
  const groups = new Map<string, ListIssue[]>();
  for (const i of issues) {
    const name = groupOf(i);
    const group = groups.get(name);
    if (group) group.push(i);
    else groups.set(name, [i]);
  }
  const listed = projectStatuses(projects);
  // [band, place]: the Projects' statuses, then the others, then No status, then Closed.
  const rank = (name: string): [number, number] => {
    if (name === NO_STATUS) return [2, 0];
    if (name === CLOSED) return [3, 0];
    const known = listed.get(name.trim().toLowerCase());
    return known ? [0, known.rank] : [1, statusRank(name)];
  };
  const tone = (name: string) =>
    name === NO_STATUS || name === CLOSED ? statusTone(name) : (listed.get(name.trim().toLowerCase())?.tone ?? statusTone(name));
  const names = [...groups.keys()].sort((a, b) => {
    const [ba, pa] = rank(a);
    const [bb, pb] = rank(b);
    return ba - bb || pa - pb || a.localeCompare(b);
  });
  const rows: Row[] = [];
  let position = 0;
  for (const name of names) {
    const members = groups.get(name) ?? [];
    // `updated_at` is GitHub's ISO text, ordered as plain text; keys by number through one collator
    // (a `localeCompare` with options builds one per call: too slow for 2,000 issues).
    members.sort(
      (a, b) =>
        (a.issue.updated_at < b.issue.updated_at ? 1 : a.issue.updated_at > b.issue.updated_at ? -1 : 0) ||
        KEY_ORDER.compare(a.key, b.key),
    );
    const groupTone = tone(name);
    rows.push({ kind: "group", name, count: members.length, tone: groupTone });
    if (collapsedGroups.has(name)) {
      position += members.length;
      continue;
    }
    for (const item of members) rows.push({ kind: "issue", item, group: name, position: ++position, tone: groupTone });
  }
  return rows;
}

const KEY_ORDER = new Intl.Collator("en", { numeric: true });
const NO_GROUPS: ReadonlySet<string> = new Set();

/** A pull request that closes an issue, as the issue's row shows it. */
export interface LinkedPr {
  /** `owner/name#12`. */
  key: string;
  number: number;
  title: string;
  state: PrIconState;
  /** What an open pull request waits for (the engine's group); `null` once merged or closed. */
  group: PrGroupView | null;
}

/** The icon a pull request takes: open, draft (open but a draft), merged or closed. */
export function prIconState(pr: Pick<PullRequest, "state" | "is_draft">): PrIconState {
  if (pr.state === "merged") return "merged";
  if (pr.state === "open") return pr.is_draft ? "draft" : "open";
  return "closed";
}

const PR_STATE_RANK: Record<PrIconState, number> = { open: 0, draft: 1, merged: 2, closed: 3 };

/**
 * The pull requests that close each issue (its `closing_issue_ids`), by the issue's node id:
 * open first, then drafts, merged and closed, each by number.
 */
export function linkedPrsByIssue(prs: ReadonlyMap<string, PullRequest>): ReadonlyMap<string, readonly LinkedPr[]> {
  const byIssue = new Map<string, LinkedPr[]>();
  for (const pr of prs.values()) {
    const linked: LinkedPr = { key: `${pr.repo}#${pr.number}`, number: pr.number, title: pr.title, state: prIconState(pr), group: pr.group };
    for (const issueId of pr.closing_issue_ids) {
      const list = byIssue.get(issueId);
      if (list) list.push(linked);
      else byIssue.set(issueId, [linked]);
    }
  }
  for (const list of byIssue.values()) {
    list.sort((a, b) => PR_STATE_RANK[a.state] - PR_STATE_RANK[b.state] || a.number - b.number);
  }
  return byIssue;
}

/** The labels a row shows as pills (at most `max`), and how many more there are. */
export function rowLabels(labels: readonly LabelView[], max: number): { shown: readonly LabelView[]; more: number } {
  return { shown: labels.slice(0, max), more: Math.max(0, labels.length - max) };
}

/** Full `owner/name` repos whose short `name` appears under more than one owner. */
export function ambiguousRepos(issues: readonly ListIssue[]): ReadonlySet<string> {
  const ownersByName = new Map<string, Set<string>>();
  for (const i of issues) {
    const slash = i.issue.repo.indexOf("/");
    const name = i.issue.repo.slice(slash + 1);
    let set = ownersByName.get(name);
    if (!set) {
      set = new Set<string>();
      ownersByName.set(name, set);
    }
    set.add(i.issue.repo);
  }
  const dupes = new Set<string>();
  for (const repos of ownersByName.values()) {
    if (repos.size > 1) {
      for (const r of repos) dupes.add(r);
    }
  }
  return dupes;
}

/** The issue's short key in the list: the repository's name (with owner when ambiguous) and number. */
export function numberLabel(issue: { repo: string; number: number }, disambiguate = false): string {
  // A new issue shows `#new` until GitHub gives it its number.
  const repo = disambiguate ? issue.repo : issue.repo.slice(issue.repo.indexOf("/") + 1);
  return `${repo}#${issue.number === 0 ? "new" : issue.number}`;
}

/**
 * The width of the number column, in characters of the mono font: the longest short key among
 * all the issues, so the titles start on one line and a filter never moves them.
 */
export function numberWidth(issues: readonly ListIssue[]): number {
  const dupes = ambiguousRepos(issues);
  let width = 0;
  for (const i of issues) width = Math.max(width, numberLabel(i.issue, dupes.has(i.issue.repo)).length);
  return width;
}

export function rowHeight(row: Row): number {
  return row.kind === "group" ? GROUP_HEIGHT : ISSUE_HEIGHT;
}

/** Where the focused issue is: its row index, or the first issue's when `key` is gone. */
export function focusIndex(rows: readonly Row[], key: string | null): number {
  if (key !== null) {
    const at = rows.findIndex((r) => r.kind === "issue" && r.item.key === key);
    if (at !== -1) return at;
  }
  return rows.findIndex((r) => r.kind === "issue");
}

/**
 * The key of the issue `step` issues away from the focused one, skipping group headers and
 * stopping at the first and last issue. `null` when there is no issue.
 */
export function moveFocus(rows: readonly Row[], key: string | null, step: number): string | null {
  const issueRows = rows.filter((r): r is Extract<Row, { kind: "issue" }> => r.kind === "issue");
  if (issueRows.length === 0) return null;
  const current = key === null ? -1 : issueRows.findIndex((r) => r.item.key === key);
  const next = current === -1 ? 0 : Math.min(Math.max(current + step, 0), issueRows.length - 1);
  return issueRows[next]?.item.key ?? null;
}

/**
 * Where the focus goes when the issue `key` leaves the list: the next issue, else the previous
 * one; `null` when it was the only one.
 */
export function neighbour(rows: readonly Row[], key: string): string | null {
  const next = moveFocus(rows, key, 1);
  if (next !== null && next !== key) return next;
  const previous = moveFocus(rows, key, -1);
  return previous !== null && previous !== key ? previous : null;
}

/** What a key press does on the list; `null` lets the browser have it. */
export type ListAction =
  | "down"
  | "up"
  | "left"
  | "right"
  | "move-left"
  | "move-right"
  | "select-down"
  | "select-up"
  | "toggle-select"
  | "clear-selection"
  | "open"
  | "search"
  | "leave"
  | "clear-search"
  | "status"
  | "priority"
  | "labels"
  | "assignees"
  | "edit"
  | "create"
  /** `Shift+C`: closes open issues, or reopens when all targeted issues are closed. */
  | "toggle-state"
  /** `Delete`: discards a new issue GitHub refused, after asking. */
  | "discard"
  /** `Shift+F10` or the menu key: the context menu of the focused row. */
  | "menu";

/**
 * The list's (and board's) keys. `field` says where the key was pressed: the text filter, another
 * form control (a filter menu), or neither. Single letters never fire while typing in a field.
 */
export function listAction(
  e: KeyPress,
  field: "search" | "control" | null,
  searchText: string,
  hasSelection = false,
  board = false,
): ListAction | null {
  if (field === "search") {
    if (pressed(e, "field.leave")) return searchText === "" ? "leave" : "clear-search";
    return pressed(e, "field.down", "field.submit") ? "leave" : null;
  }
  if (field === "control") return pressed(e, "field.leave") ? "leave" : null;
  const keys = board ? [...BOARD_KEYS, ...LIST_KEYS] : LIST_KEYS;
  const action = keys.find(([id]) => pressed(e, id))?.[1] ?? null;
  return action === "clear-selection" && !hasSelection ? null : action;
}

const BOARD_KEYS: readonly (readonly [ShortcutId, ListAction])[] = [
  ["list.moveLeft", "move-left"],
  ["list.moveRight", "move-right"],
  ["list.left", "left"],
  ["list.right", "right"],
];

const LIST_KEYS: readonly (readonly [ShortcutId, ListAction])[] = [
  ["list.selectDown", "select-down"],
  ["list.down", "down"],
  ["list.selectUp", "select-up"],
  ["list.up", "up"],
  ["list.toggleSelect", "toggle-select"],
  ["list.clearSelection", "clear-selection"],
  ["list.open", "open"],
  ["list.search", "search"],
  ["list.status", "status"],
  ["list.priority", "priority"],
  ["list.labels", "labels"],
  ["list.assignees", "assignees"],
  ["list.edit", "edit"],
  ["list.toggleState", "toggle-state"],
  ["list.create", "create"],
  ["list.discard", "discard"],
  ["list.menu", "menu"],
  ["list.menu", "menu"],
];

/** The row's date, `Dec 9`, with the year when it is not `now`'s. */
export function shortDate(iso: string, now: Date, timeZone?: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  const year = formatter("year", timeZone);
  const sameYear = year.format(date) === year.format(now);
  return formatter(sameYear ? "day" : "day-year", timeZone).format(date);
}

// Building an `Intl.DateTimeFormat` costs far more than using one, and every visible row asks
// for its date on each render: one per shape and time zone, kept.
const FORMATS = {
  year: { year: "numeric" },
  day: { month: "short", day: "numeric" },
  "day-year": { month: "short", day: "numeric", year: "numeric" },
} as const satisfies Record<string, Intl.DateTimeFormatOptions>;
const formatters = new Map<string, Intl.DateTimeFormat>();

function formatter(shape: keyof typeof FORMATS, timeZone: string | undefined): Intl.DateTimeFormat {
  const key = `${shape} ${timeZone ?? ""}`;
  let made = formatters.get(key);
  if (made === undefined) {
    made = new Intl.DateTimeFormat("en", { ...FORMATS[shape], timeZone });
    formatters.set(key, made);
  }
  return made;
}
