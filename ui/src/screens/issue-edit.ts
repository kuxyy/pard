import type { IssueStateView } from "../ipc/bindings.ts";
import { isNew, type Issue, type Store } from "../store/store.ts";

// Editing an issue's title and body, and closing or reopening it (docs/prd.md › Keyboard: E).
// Pure: the editor only renders what these functions return. Plain Markdown text for now; the
// rich editor is milestone 11.

/** What a key press does in the editor, or in the new-issue form. */
export type EditorAction = "save" | "cancel";

/** `Ctrl+Enter` (`Cmd+Enter` on macOS) saves; `Esc` cancels. */
export function editorAction(e: {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}): EditorAction | null {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey) return "save";
  if (e.key === "Escape" && !e.ctrlKey && !e.metaKey && !e.altKey) return "cancel";
  return null;
}

/** The texts to send: each one that differs from the issue's, `null` for one left as it is. */
export interface TextChange {
  title: string | null;
  body: string | null;
}

/**
 * What saving the editor changes. `null` when nothing differs, so nothing is sent. The title is
 * trimmed: GitHub keeps no spaces around it.
 */
export function textChange(issue: Pick<Issue, "title" | "body">, title: string, body: string): TextChange | null {
  const newTitle = title.trim();
  const change = {
    title: newTitle !== issue.title ? newTitle : null,
    body: body !== issue.body ? body : null,
  };
  return change.title === null && change.body === null ? null : change;
}

/** Whether the editor holds text that leaving would drop. */
export function hasEdits(issue: Pick<Issue, "title" | "body">, title: string, body: string): boolean {
  return textChange(issue, title, body) !== null;
}

/** Why the issue cannot be edited, closed or reopened now; `null` when it can. */
export function cannotWrite(issue: Pick<Issue, "node_id">): string | null {
  return isNew(issue) ? "This issue is not on GitHub yet. Change it once it has its number." : null;
}

/**
 * The store as it is once the edit is made: the issue shows the new texts and a pending write,
 * at once, before the engine answers (ADR-0005 point 1).
 */
export function withText(store: Store, issueId: string, change: TextChange): Store {
  return withIssue(store, issueId, (issue) => ({
    ...issue,
    title: change.title ?? issue.title,
    body: change.body ?? issue.body,
  }));
}

/** The other state: an open issue closes, a closed one reopens. */
export function toggled(state: IssueStateView): IssueStateView {
  return state === "Open" ? "Closed" : "Open";
}

/** The store as it is once the issue is closed or reopened. */
export function withState(store: Store, issueId: string, state: IssueStateView): Store {
  return withIssue(store, issueId, (issue) => ({ ...issue, state }));
}

function withIssue(store: Store, issueId: string, change: (issue: Issue) => Issue): Store {
  const issue = store.issues.get(issueId);
  if (issue === undefined) return store;
  const issues = new Map(store.issues);
  issues.set(issueId, { ...change(issue), write: { state: "Pending" } });
  return { ...store, issues };
}
