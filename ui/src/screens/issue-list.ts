import type { ItemWriteView, PrGroupView, StatusCategoryView } from "../ipc/bindings.ts";
import type { LabelView } from "../ipc/bindings.ts";
import type { PrIconState } from "../icons/GitHubIcons.tsx";
import { allIssues, issueKey, type Issue, type PullRequest, type Store } from "../store/store.ts";
import { pressed, type KeyPress, type ShortcutId } from "../shortcuts/registry.ts";
import { entryTone, groupOf, optionRank, priorityLevel, same, type PriorityLevel, type StatusEntry, type StatusTone } from "./planning.ts";

export type { PriorityLevel, StatusTone };
export { CLOSED, NO_STATUS, priorityLevel } from "./planning.ts";

// The issue list (docs/prd.md › Screens): grouped by the issue's own status, filtered by label,
// priority, milestone, repository and text, moved through with J/K. Pure: the screen only
// renders what these functions return. What a status, priority or milestone means is
// planning.ts's (ADR-0012).

/** An issue as the list shows it. */
export interface ListIssue {
  issue: Issue;
  /** `owner/name#12`: what focus and `onOpen` use. */
  key: string;
  /** The issue's own status; `null` when GitHub gave it none. */
  status: string | null;
  /** The status's category, which gives its marker's tone; `null` with no status. */
  category: StatusCategoryView | null;
  priority: string | null;
  /** GitHub's Effort field, shown as Estimate. */
  effort: string | null;
  milestone: string | null;
  /** The priority's marker, by its name. */
  level: PriorityLevel;
  /** The latest change made in pard to the issue, while unsettled or refused. */
  write: ItemWriteView | null;
}

export interface Filters {
  /** Part of the title, ignoring case; blank keeps everything. */
  text: string;
  /** Keeps issues with this status name (ignoring case); `null` or undefined keeps everything. */
  status?: string | null;
  /** Keeps issues with this label; `null` keeps everything. */
  label: string | null;
  /** Keeps issues with this priority; `null` keeps everything, `NO_PRIORITY` those without one. */
  priority: string | null;
  /** Keeps issues in this milestone; `null` keeps everything, `NO_MILESTONE` those without one. */
  milestone: string | null;
  /** Keeps issues of this repository (`owner/name`); `null` keeps all. */
  repo: string | null;
}

export const NO_PRIORITY = "";
export const NO_MILESTONE = "";
export const NO_FILTERS: Filters = { text: "", status: null, label: null, priority: null, milestone: null, repo: null };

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

/** The group a listed issue is in: its status, else Closed or No status. */
export function listGroup(i: Pick<ListIssue, "status" | "issue">): string {
  return i.status ?? groupOf(i.issue);
}

/** Every issue with its own status, priority, estimate and milestone. */
export function listIssues(store: Store): ListIssue[] {
  return allIssues(store).map((issue) => {
    const { status, priority, effort, milestone } = issue.planning;
    return {
      issue,
      key: issueKey(issue),
      status: status?.name ?? null,
      category: status?.category ?? null,
      priority,
      effort,
      milestone: milestone?.title ?? null,
      level: priorityLevel(priority),
      write: issue.write,
    };
  });
}

/**
 * Where a row stood before a change made in pard moved it: its group (with that group's category)
 * and the time it was ordered by. A held row keeps that place, with its new status and priority
 * drawn, so a wrong pick can be undone where it was made (owner, 2026-12-19).
 */
export interface Placement {
  group: string;
  category: StatusCategoryView | null;
  updatedAt: string;
}

/** The held rows, by key. */
export type Held = ReadonlyMap<string, Placement>;
export const NO_HELD: Held = new Map();

/**
 * `held` with every issue changed in pard between `before` and `after` that is not held yet: it
 * keeps the place it had in `before`. An issue `before` did not list (a new one) is not held.
 * Returns `held` itself when nothing new is held, so a screen can compare it.
 */
export function holdWritten(held: Held, before: readonly ListIssue[], after: readonly ListIssue[]): Held {
  let next: Map<string, Placement> | null = null;
  let prior: Map<string, ListIssue> | null = null;
  for (const i of after) {
    if (i.write === null || held.has(i.key)) continue;
    prior ??= new Map(before.map((b) => [b.key, b]));
    const was = prior.get(i.key);
    if (was === undefined) continue;
    next ??= new Map(held);
    next.set(i.key, placementOf(was, held));
  }
  return next ?? held;
}

function placementOf(i: ListIssue, held: Held): Placement {
  return held.get(i.key) ?? { group: listGroup(i), category: i.category, updatedAt: i.issue.updated_at };
}

/** The issues that pass every filter, in the order given. A held issue always passes. */
export function filterIssues(issues: readonly ListIssue[], filters: Filters, held: Held = NO_HELD): ListIssue[] {
  const text = filters.text.trim().toLowerCase();
  const status = filters.status?.trim().toLowerCase() ?? null;
  return issues.filter(
    (i) =>
      held.has(i.key) ||
      (text === "" || i.issue.title.toLowerCase().includes(text)) &&
      (status === null || listGroup(i).trim().toLowerCase() === status) &&
      (filters.label === null || i.issue.labels.some((l) => l.name === filters.label)) &&
      (filters.priority === null || (i.priority ?? NO_PRIORITY) === filters.priority) &&
      (filters.milestone === null || (i.milestone ?? NO_MILESTONE) === filters.milestone) &&
      (filters.repo === null || i.issue.repo === filters.repo),
  );
}

/**
 * The labels, priorities and milestones present, for the filter menus: labels by name;
 * priorities and milestones in the order their repositories offer them (`order`), any other by
 * name after them.
 */
export function facets(
  issues: readonly ListIssue[],
  order: { priorities: readonly string[]; milestones: readonly string[] } = { priorities: [], milestones: [] },
): { labels: string[]; priorities: string[]; milestones: string[] } {
  const labels = new Set<string>();
  const priorities = new Map<string, string>();
  const milestones = new Map<string, string>();
  for (const i of issues) {
    for (const l of i.issue.labels) labels.add(l.name);
    if (i.priority !== null && !priorities.has(i.priority.toLowerCase())) priorities.set(i.priority.toLowerCase(), i.priority);
    if (i.milestone !== null && !milestones.has(i.milestone.toLowerCase())) milestones.set(i.milestone.toLowerCase(), i.milestone);
  }
  const ordered = (found: Map<string, string>, options: readonly string[]) =>
    [...found.values()].sort((a, b) => optionRank(options, a) - optionRank(options, b) || a.localeCompare(b));
  return {
    labels: [...labels].sort((a, b) => a.localeCompare(b)),
    priorities: ordered(priorities, order.priorities),
    milestones: ordered(milestones, order.milestones),
  };
}

/**
 * The rows to show: a header per non-empty group, in the order of `entries` (`statusEntries`),
 * then its issues, most recently updated first. Empty groups are not shown. A group named in
 * `collapsedGroups` keeps its header, with the full count, but not its issues; the others keep
 * the places they have with every group open, so a screen reader's count does not change. A
 * `held` issue stays in the group and order of its placement, with the tone of its own status.
 */
export function buildRows(
  issues: readonly ListIssue[],
  entries: readonly StatusEntry[] = [],
  collapsedGroups: ReadonlySet<string> = NO_GROUPS,
  held: Held = NO_HELD,
): Row[] {
  const place = (i: ListIssue) => held.get(i.key);
  const groupName = (i: ListIssue) => place(i)?.group ?? listGroup(i);
  const updated = (i: ListIssue) => place(i)?.updatedAt ?? i.issue.updated_at;
  const groups = new Map<string, ListIssue[]>();
  for (const i of issues) {
    const key = groupName(i).trim().toLowerCase();
    const group = groups.get(key);
    if (group) group.push(i);
    else groups.set(key, [i]);
  }
  const rows: Row[] = [];
  let position = 0;
  const shown = new Set<string>();
  const listed = [
    ...entries,
    // Defensive: a group `entries` did not name still shows, after the others.
    ...[...groups.entries()]
      .filter(([key]) => !entries.some((e) => same(e.name, key)))
      .map(([, members]): StatusEntry => {
        const first = members[0] as ListIssue;
        return { name: groupName(first), category: place(first)?.category ?? first.category, offered: false };
      }),
  ];
  // A held issue's marker shows its own status, as its group would draw it.
  const ownTone = (i: ListIssue): StatusTone => {
    const name = listGroup(i);
    return entryTone(listed.find((e) => same(e.name, name)) ?? { name, category: i.category });
  };
  for (const entry of listed) {
    const key = entry.name.trim().toLowerCase();
    const members = groups.get(key);
    if (members === undefined || shown.has(key)) continue;
    shown.add(key);
    // `updated_at` is GitHub's ISO text, ordered as plain text; keys by number through one collator
    // (a `localeCompare` with options builds one per call: too slow for 2,000 issues).
    members.sort((a, b) => {
      const [ua, ub] = [updated(a), updated(b)];
      return (ua < ub ? 1 : ua > ub ? -1 : 0) || KEY_ORDER.compare(a.key, b.key);
    });
    const tone = entryTone(entry);
    rows.push({ kind: "group", name: entry.name, count: members.length, tone });
    if (collapsedGroups.has(entry.name)) {
      position += members.length;
      continue;
    }
    for (const item of members) {
      rows.push({ kind: "issue", item, group: entry.name, position: ++position, tone: held.has(item.key) ? ownTone(item) : tone });
    }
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
  | "select-all"
  | "open"
  | "search"
  | "leave"
  | "clear-search"
  | "status"
  | "priority"
  | "milestone"
  | "estimate"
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
  ["list.selectAll", "select-all"],
  ["list.open", "open"],
  ["list.search", "search"],
  ["list.status", "status"],
  ["list.priority", "priority"],
  ["list.milestone", "milestone"],
  ["list.estimate", "estimate"],
  ["list.labels", "labels"],
  ["list.assignees", "assignees"],
  ["list.edit", "edit"],
  ["list.toggleState", "toggle-state"],
  ["list.create", "create"],
  ["list.discard", "discard"],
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

/**
 * Whether a click on the row `key` opens it: the last click picked that same row and it is
 * still the focused one. Else the click only picks it.
 */
export function clickOpens(lastClicked: string | null, key: string, activeKey: string | null): boolean {
  return lastClicked === key && activeKey === key;
}
