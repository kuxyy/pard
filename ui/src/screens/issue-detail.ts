import type { IssueStateView, ItemWriteView, ProjectSourceView } from "../ipc/bindings.ts";
import {
  commentsOfIssue,
  issueById,
  issueByKey,
  issueKey,
  projectById,
  type Comment,
  type Issue,
  type Store,
} from "../store/store.ts";
import {
  mappedFields,
  mappedValues,
  moveFocus,
  orderedItems,
  projectPriorityLevel,
  projectStatusTone,
  type PriorityLevel,
  type Row,
  type StatusTone,
} from "./issue-list.ts";
import { pressed, type KeyPress, type ShortcutId } from "../shortcuts/registry.ts";

// The issue detail (docs/prd.md › Screens 3). Pure: the screen only renders what these functions
// return.

/** A field of a Project item, as the side panel shows it. */
export interface FieldValue {
  name: string;
  value: string;
}

/** One chosen Project's fields for the issue, without the status, priority and cycle shown on top. */
export interface ProjectFields {
  projectId: string;
  /** The Project's title; `Project` (or `Project 2`, ...) only while no title is known. */
  title: string;
  fields: FieldValue[];
}

/** A linked issue (sub-issue, blocked by). `key` is `null` when it is not in the store. */
export interface Related {
  nodeId: string;
  key: string | null;
  title: string | null;
  state: IssueStateView | null;
}

export interface IssueDetail {
  issue: Issue;
  key: string;
  /** From the first chosen Project that holds the issue, through its mapping, as in the list. */
  status: string | null;
  priority: string | null;
  cycle: string | null;
  /** The markers of `status` and `priority`, by the Project's option meanings and levels. */
  statusTone: StatusTone | null;
  priorityLevel: PriorityLevel;
  /** The latest change made in pard to the first Project's item, while unsettled or refused. */
  write: ItemWriteView | null;
  /** In source order. The first Project's list leaves out its status, priority and cycle fields. */
  projects: ProjectFields[];
  subIssues: Related[];
  blockedBy: Related[];
  /** Oldest first. */
  comments: readonly Comment[];
}

/**
 * What the detail shows for `key` (`owner/name#12`); `null` when the store no longer holds it.
 * `sources` are the chosen Projects in source order, with the titles they were chosen with.
 */
export function issueDetail(store: Store, key: string, sources: readonly ProjectSourceView[]): IssueDetail | null {
  const issue = issueByKey(store, key);
  if (issue === undefined) return null;
  const items = orderedItems(
    store,
    issue.node_id,
    sources.map((p) => p.id),
  );
  const first = mappedValues(store, items[0]);
  const projects = items.map((item, at) => {
    const names = mappedFields(projectById(store, item.project_id));
    const shownOnTop =
      at === 0 ? [names.status, names.priority, names.cycle].flatMap((n) => (n === null ? [] : [n.toLowerCase()])) : [];
    const fields = Object.entries(item.fields)
      .filter(([name, value]) => value.trim() !== "" && !shownOnTop.includes(name.toLowerCase()))
      .map(([name, value]) => ({ name, value }))
      .sort((a, b) => a.name.localeCompare(b.name));
    const title =
      projectById(store, item.project_id)?.title || sources.find((p) => p.id === item.project_id)?.title || "";
    return {
      projectId: item.project_id,
      title: title !== "" ? title : items.length > 1 ? `Project ${at + 1}` : "Project",
      fields,
    };
  });
  return {
    issue,
    key,
    status: first.status,
    priority: first.priority,
    cycle: first.cycle,
    statusTone: first.status === null ? null : projectStatusTone(first.project, first.status),
    priorityLevel: projectPriorityLevel(first.project, first.priority),
    write: items[0]?.write ?? null,
    projects,
    subIssues: issue.sub_issues.map((id) => related(store, id)),
    blockedBy: issue.blocked_by.map((id) => related(store, id)),
    comments: commentsOfIssue(store, key),
  };
}

function related(store: Store, nodeId: string): Related {
  const issue = issueById(store, nodeId);
  return issue === undefined
    ? { nodeId, key: null, title: null, state: null }
    : { nodeId, key: issueKey(issue), title: issue.title, state: issue.state };
}

/**
 * The issue `step` issues away from `key` in the list's order (`J`/`K` in the detail). `null`
 * when `key` is not in the list (opened from a link, or filtered out) or the move would stay put.
 */
export function stepOpen(rows: readonly Row[], key: string, step: number): string | null {
  if (!rows.some((r) => r.kind === "issue" && r.item.key === key)) return null;
  const next = moveFocus(rows, key, step);
  return next === key ? null : next;
}

/** What a key press does in the detail; `null` lets the browser have it (arrows scroll). */
export type DetailAction =
  | "back"
  | "next"
  | "previous"
  | "status"
  | "priority"
  | "labels"
  | "assignees"
  | "edit"
  | "create"
  /** `Shift+C`: closes an open issue, reopens a closed one. */
  | "toggle-state"
  | "comment"
  /** `Enter`: a new issue GitHub refused opens in the new-issue form again. */
  | "reopen"
  /** `Delete`: discards a new issue GitHub refused, after asking. */
  | "discard";

/** The detail's keys. Single letters never fire while typing in a field. */
export function detailAction(e: KeyPress, typing: boolean): DetailAction | null {
  if (typing) return null;
  return DETAIL_KEYS.find(([id]) => pressed(e, id))?.[1] ?? null;
}

const DETAIL_KEYS: readonly (readonly [ShortcutId, DetailAction])[] = [
  ["detail.back", "back"],
  ["detail.next", "next"],
  ["detail.previous", "previous"],
  ["detail.status", "status"],
  ["detail.priority", "priority"],
  ["detail.labels", "labels"],
  ["detail.assignees", "assignees"],
  ["detail.edit", "edit"],
  ["detail.toggleState", "toggle-state"],
  ["detail.create", "create"],
  ["detail.comment", "comment"],
  ["detail.reopen", "reopen"],
  ["detail.discard", "discard"],
];

/**
 * A label's dot color: GitHub's six hex digits as a CSS color, or `null` when GitHub sent none
 * (or something else), so the dot falls back to a token. The color is data, not theme
 * (docs/design.md › Icons, label dots).
 */
export function labelColor(color: string): string | null {
  return /^[0-9a-f]{6}$/i.test(color) ? `#${color}` : null;
}

/** The letter shown for an assignee without an avatar. */
export function initial(login: string): string {
  return login.trim().charAt(0).toUpperCase() || "?";
}

/** The detail's date, `Dec 9, 2026`. */
export function longDate(iso: string, timeZone?: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return new Intl.DateTimeFormat("en", { month: "short", day: "numeric", year: "numeric", timeZone }).format(date);
}
