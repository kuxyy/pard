import type { IssueStateView } from "../ipc/bindings.ts";
import {
  commentsOfIssue,
  issueById,
  issueByKey,
  issueKey,
  type Comment,
  type Issue,
  type Store,
} from "../store/store.ts";
import { moveFocus, type Row } from "./issue-list.ts";
import { categoryTone, dueText, isOverdue, priorityLevel, same, type PriorityLevel, type StatusTone } from "./planning.ts";
import { pressed, type KeyPress, type ShortcutId } from "../shortcuts/registry.ts";

// The issue detail (docs/prd.md › Screens 3). Pure: the screen only renders what these functions
// return. What a status, priority, estimate and milestone mean is planning.ts's (ADR-0012).

/** A linked issue (sub-issue, blocked by). `key` is `null` when it is not in the store. */
export interface Related {
  nodeId: string;
  key: string | null;
  title: string | null;
  state: IssueStateView | null;
}

/** The milestone as the detail shows it: its title, and its date with `overdue` in words. */
export interface DetailMilestone {
  title: string;
  /** `Dec 30`, `Dec 10 · overdue`; `null` with no due date. */
  detail: string | null;
  overdue: boolean;
}

export interface IssueDetail {
  issue: Issue;
  key: string;
  status: string | null;
  /** The status marker's tone, from its category. */
  statusTone: StatusTone | null;
  priority: string | null;
  priorityLevel: PriorityLevel;
  /** GitHub's Effort field, shown as Estimate. */
  estimate: string | null;
  milestone: DetailMilestone | null;
  subIssues: Related[];
  blockedBy: Related[];
  /** Oldest first. */
  comments: readonly Comment[];
}

/** What the detail shows for `key` (`owner/name#12`); `null` when the store no longer holds it. */
export function issueDetail(store: Store, key: string, now: Date = new Date()): IssueDetail | null {
  const issue = issueByKey(store, key);
  if (issue === undefined) return null;
  const { status, priority, effort, milestone } = issue.planning;
  return {
    issue,
    key,
    status: status?.name ?? null,
    statusTone: status === null ? null : categoryTone(status.category),
    priority,
    priorityLevel: priorityLevel(priority),
    estimate: effort,
    milestone: milestone === null ? null : detailMilestone(store, issue.repo, milestone.title, now),
    subIssues: issue.sub_issues.map((id) => related(store, id)),
    blockedBy: issue.blocked_by.map((id) => related(store, id)),
    comments: commentsOfIssue(store, key),
  };
}

function detailMilestone(store: Store, repo: string, title: string, now: Date): DetailMilestone {
  // Any state: an issue can stay in a milestone that has since closed.
  const found = [...store.milestones.values()].find((m) => same(m.repo, repo) && same(m.title, title));
  const due = found?.due_on == null || found.due_on === "" ? null : found.due_on.slice(0, 10);
  return { title, detail: dueText(due, now), overdue: isOverdue(due, now) };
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
  | "milestone"
  | "estimate"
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
  ["detail.milestone", "milestone"],
  ["detail.estimate", "estimate"],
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
