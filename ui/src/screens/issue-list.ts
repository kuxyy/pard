import type { IssueView } from "../ipc/bindings.ts";
import { allIssues, issueKey, itemsOfIssue, type ProjectItem, type Store } from "../store/store.ts";

// The issue list (docs/prd.md › Screens): grouped by Project status, filtered by label, priority
// and text, moved through with J/K. Pure: the screen only renders what these functions return.

/** The Project fields the list reads, matched by name, ignoring case. */
export const STATUS_FIELD = "Status";
export const PRIORITY_FIELD = "Priority";

/** Groups for issues with no Project status: open ones, then closed ones. */
export const NO_STATUS = "No status";
export const CLOSED = "Closed";

/** An issue as the list shows it. */
export interface ListIssue {
  issue: IssueView;
  /** `owner/name#12`: what focus and `onOpen` use. */
  key: string;
  /** From the first chosen Project that holds the issue; `null` when none sets it. */
  status: string | null;
  priority: string | null;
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
}

export const NO_PRIORITY = "";
export const NO_FILTERS: Filters = { text: "", label: null, priority: null };

export type Row =
  | { kind: "group"; name: string; count: number; tone: StatusTone }
  | { kind: "issue"; item: ListIssue };

/** Height of each row kind, in px (docs/design.md › Component measurements). */
export const GROUP_HEIGHT = 36;
export const ISSUE_HEIGHT = 44;

/**
 * Every issue with the Status and Priority of the first Project in `projectOrder` (the order the
 * sources were chosen in) that holds it. Items of Projects outside the order come last.
 */
export function listIssues(store: Store, projectOrder: readonly string[]): ListIssue[] {
  return allIssues(store).map((issue) => {
    const first = orderedItems(store, issue.node_id, projectOrder)[0];
    return {
      issue,
      key: issueKey(issue),
      status: first ? field(first.fields, STATUS_FIELD) : null,
      priority: first ? field(first.fields, PRIORITY_FIELD) : null,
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
      (filters.label === null || i.issue.labels.includes(filters.label)) &&
      (filters.priority === null || (i.priority ?? NO_PRIORITY) === filters.priority),
  );
}

/** The labels and priorities present, sorted, for the filter menus. */
export function facets(issues: readonly ListIssue[]): { labels: string[]; priorities: string[] } {
  const labels = new Set<string>();
  const priorities = new Set<string>();
  for (const i of issues) {
    for (const l of i.issue.labels) labels.add(l);
    if (i.priority !== null) priorities.add(i.priority);
  }
  return {
    labels: [...labels].sort((a, b) => a.localeCompare(b)),
    priorities: [...priorities].sort((a, b) => priorityRank(a) - priorityRank(b) || a.localeCompare(b)),
  };
}

/** The group an issue goes in: its status, or `No status` / `Closed` without one. */
export function groupOf(i: ListIssue): string {
  return i.status ?? (i.issue.state === "Closed" ? CLOSED : NO_STATUS);
}

// The cache keeps each item's value, not the order of the Project's Status options, so groups
// follow this fixed order of the usual names; other statuses come after them, by name.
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

/** The marker colour of a status group. */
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

function priorityRank(value: string): number {
  const at = PRIORITY_LEVELS.findIndex(([re]) => re.test(value.trim().toLowerCase()));
  return at === -1 ? PRIORITY_LEVELS.length : at;
}

/**
 * The rows to show: a header per non-empty group, in status order, then its issues, most
 * recently updated first. Empty groups are not shown.
 */
export function buildRows(issues: readonly ListIssue[]): Row[] {
  const groups = new Map<string, ListIssue[]>();
  for (const i of issues) {
    const name = groupOf(i);
    const group = groups.get(name);
    if (group) group.push(i);
    else groups.set(name, [i]);
  }
  const names = [...groups.keys()].sort((a, b) => statusRank(a) - statusRank(b) || a.localeCompare(b));
  const rows: Row[] = [];
  for (const name of names) {
    const members = groups.get(name) ?? [];
    members.sort(
      (a, b) =>
        b.issue.updated_at.localeCompare(a.issue.updated_at) || a.key.localeCompare(b.key, "en", { numeric: true }),
    );
    rows.push({ kind: "group", name, count: members.length, tone: statusTone(name) });
    for (const item of members) rows.push({ kind: "issue", item });
  }
  return rows;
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

/** What a key press does on the list; `null` lets the browser have it. */
export type ListAction = "down" | "up" | "open" | "search" | "leave" | "clear-search";

/**
 * The list's keys. `field` says where the key was pressed: the text filter, another form control
 * (a filter menu), or neither. Single letters never fire while typing in a field.
 */
export function listAction(
  e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean },
  field: "search" | "control" | null,
  searchText: string,
): ListAction | null {
  if (e.ctrlKey || e.metaKey || e.altKey) return null;
  if (field === "search") {
    if (e.key === "Escape") return searchText === "" ? "leave" : "clear-search";
    if (e.key === "ArrowDown" || e.key === "Enter") return "leave";
    return null;
  }
  if (field === "control") return e.key === "Escape" ? "leave" : null;
  switch (e.key) {
    case "j":
    case "J":
    case "ArrowDown":
      return "down";
    case "k":
    case "K":
    case "ArrowUp":
      return "up";
    case "Enter":
      return "open";
    case "/":
      return "search";
    default:
      return null;
  }
}

/** The row's date, `Dec 9`, with the year when it is not `now`'s. */
export function shortDate(iso: string, now: Date, timeZone?: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  const year = (d: Date) => new Intl.DateTimeFormat("en", { year: "numeric", timeZone }).format(d);
  const sameYear = year(date) === year(now);
  return new Intl.DateTimeFormat("en", {
    month: "short",
    day: "numeric",
    year: sameYear ? undefined : "numeric",
    timeZone,
  }).format(date);
}
