import type { IssueStateView, IssueView } from "../ipc/bindings.ts";
import { issueById, issueByKey, issueKey, type Store } from "../store/store.ts";
import { field, moveFocus, orderedItems, PRIORITY_FIELD, STATUS_FIELD, type Row } from "./issue-list.ts";

// The issue detail (docs/prd.md › Screens 3), read-only for now. Pure: the screen only renders
// what these functions return.

/** A field of a Project item, as the side panel shows it. */
export interface FieldValue {
  name: string;
  value: string;
}

/** One chosen Project's fields for the issue, without the Status and Priority shown on top. */
export interface ProjectFields {
  projectId: string;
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
  issue: IssueView;
  key: string;
  /** From the first chosen Project that holds the issue, as in the list. */
  status: string | null;
  priority: string | null;
  /** In source order. The first Project's list leaves out its Status and Priority. */
  projects: ProjectFields[];
  subIssues: Related[];
  blockedBy: Related[];
}

/** What the detail shows for `key` (`owner/name#12`); `null` when the store no longer holds it. */
export function issueDetail(store: Store, key: string, projectOrder: readonly string[]): IssueDetail | null {
  const issue = issueByKey(store, key);
  if (issue === undefined) return null;
  const items = orderedItems(store, issue.node_id, projectOrder);
  const first = items[0];
  const projects = items.map((item, at) => {
    const shownOnTop = at === 0 ? [STATUS_FIELD, PRIORITY_FIELD].map((n) => n.toLowerCase()) : [];
    const fields = Object.entries(item.fields)
      .filter(([name, value]) => value.trim() !== "" && !shownOnTop.includes(name.toLowerCase()))
      .map(([name, value]) => ({ name, value }))
      .sort((a, b) => a.name.localeCompare(b.name));
    return { projectId: item.project_id, fields };
  });
  return {
    issue,
    key,
    status: first ? field(first.fields, STATUS_FIELD) : null,
    priority: first ? field(first.fields, PRIORITY_FIELD) : null,
    projects,
    subIssues: issue.sub_issues.map((id) => related(store, id)),
    blockedBy: issue.blocked_by.map((id) => related(store, id)),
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
export type DetailAction = "back" | "next" | "previous";

/** The detail's keys. Single letters never fire while typing in a field. */
export function detailAction(
  e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean },
  typing: boolean,
): DetailAction | null {
  if (e.ctrlKey || e.metaKey || e.altKey || typing) return null;
  switch (e.key) {
    case "Escape":
      return "back";
    case "j":
    case "J":
      return "next";
    case "k":
    case "K":
      return "previous";
    default:
      return null;
  }
}

/** The detail's date, `Dec 9, 2026`. */
export function longDate(iso: string, timeZone?: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return new Intl.DateTimeFormat("en", { month: "short", day: "numeric", year: "numeric", timeZone }).format(date);
}
