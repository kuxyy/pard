import type { IssueStateView } from "../ipc/bindings.ts";
import { isNew, issueByKey, type Issue, type Store } from "../store/store.ts";
import { pressed, type KeyPress } from "../shortcuts/registry.ts";

// Editing an issue's title and body, and closing or reopening it (docs/prd.md › Keyboard: E).
// Pure: the editor only renders what these functions return. Plain Markdown text for now; the
// rich editor is milestone 11.

/** What a key press does in the editor, or in the new-issue form. */
export type EditorAction = "save" | "cancel";

/** `Ctrl+Enter` (`Cmd+Enter` on macOS) saves; `Esc` cancels. */
export function editorAction(e: KeyPress): EditorAction | null {
  if (pressed(e, "editor.save")) return "save";
  if (pressed(e, "editor.cancel")) return "cancel";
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

/** Plan for closing or reopening one or many issues (`Shift+C`). */
export interface BulkStatePlan {
  /** `"Closed"` if any eligible issue is open; `"Open"` when all eligible issues are closed. */
  state: IssueStateView;
  /** Node ids of eligible issues that actually need to change state. */
  issueIds: string[];
  /** Selected issues skipped because they are not on GitHub yet or not loaded. */
  skipped: number;
  /** When no issue can be changed, the reason to show in a note. */
  note: string | null;
}

/**
 * Plans a bulk (or single-issue) close/reopen for `keys`.
 * If any eligible issue is open, closes all open ones; if all eligible issues are closed, reopens
 * all of them. Issues not yet on GitHub are skipped.
 */
export function bulkStatePlan(store: Store, keys: readonly string[]): BulkStatePlan {
  const eligible: Issue[] = [];
  let skipped = 0;
  let firstReason: string | null = null;

  for (const key of keys) {
    const issue = issueByKey(store, key);
    if (issue === undefined) {
      skipped++;
      continue;
    }
    const why = cannotWrite(issue);
    if (why !== null) {
      skipped++;
      firstReason ??= why;
      continue;
    }
    eligible.push(issue);
  }

  if (eligible.length === 0) {
    return {
      state: "Closed",
      issueIds: [],
      skipped,
      note:
        keys.length === 1
          ? firstReason
          : firstReason ?? `None of the ${keys.length} selected issues can be changed yet.`,
    };
  }

  const state: IssueStateView = eligible.some((i) => i.state === "Open") ? "Closed" : "Open";
  const issueIds = eligible.filter((i) => i.state !== state).map((i) => i.node_id);
  return { state, issueIds, skipped, note: null };
}

/**
 * Applies a state change to many issues in a single store update (one `Map` clone, one render)
 * so bulk `Shift+C` on 50+ issues shows immediately within the 50 ms budget (ADR-0005).
 */
export function withBulkState(store: Store, issueIds: readonly string[], state: IssueStateView): Store {
  if (issueIds.length === 0) return store;
  const issues = new Map(store.issues);
  let changedAny = false;
  for (const issueId of issueIds) {
    const issue = issues.get(issueId);
    if (issue === undefined) continue;
    issues.set(issueId, { ...issue, state, write: { state: "Pending" } });
    changedAny = true;
  }
  return changedAny ? { ...store, issues } : store;
}

function withIssue(store: Store, issueId: string, change: (issue: Issue) => Issue): Store {
  const issue = store.issues.get(issueId);
  if (issue === undefined) return store;
  const issues = new Map(store.issues);
  issues.set(issueId, { ...change(issue), write: { state: "Pending" } });
  return { ...store, issues };
}

/** The issues of `keys` that can be deleted: those GitHub has (a new one has no number yet). */
export function deletableIssues(store: Store, keys: readonly string[]): Issue[] {
  return keys.flatMap((key) => {
    const issue = issueByKey(store, key);
    return issue === undefined || isNew(issue) || issue.number === 0 ? [] : [issue];
  });
}

/**
 * The store once the issues are deleted: they leave every list at once, before the engine
 * answers (ADR-0005 point 1). A refusal brings them back with the engine's next answer.
 */
export function withoutIssues(store: Store, issueIds: readonly string[]): Store {
  if (!issueIds.some((id) => store.issues.has(id))) return store;
  const issues = new Map(store.issues);
  for (const id of issueIds) issues.delete(id);
  return { ...store, issues };
}

/** What the delete dialog asks. */
export function deleteQuestion(issues: readonly Pick<Issue, "repo" | "number">[]): string {
  const [only] = issues;
  return issues.length === 1 && only !== undefined
    ? `Delete ${only.repo}#${only.number}?`
    : `Delete ${issues.length} issues?`;
}
