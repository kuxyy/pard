// Keys that work across screens. Each screen's own keys live next to it (issue-list.ts,
// issue-detail.ts); single letters never fire while typing in a field.

/** The screens `G` followed by a letter jumps to (docs/prd.md › Keyboard). */
export type Jump = "issues" | "board" | "sources" | "inbox" | "releases" | "actions" | "prs";

/**
 * `G I` or `G L` opens the list, `G B` the board, `G P` the pull requests, `G R` releases, `G A` Actions,
 * `G S` the sources picker and `G N` the Inbox.
 */
export const GO_LETTERS: Readonly<Record<string, Jump>> = {
  i: "issues",
  l: "issues",
  b: "board",
  p: "prs",
  r: "releases",
  a: "actions",
  s: "sources",
  n: "inbox",
};

/** How long a pressed `G` waits for its letter. */
export const GO_TIMEOUT_MS = 1000;

export interface GoStep {
  /** Whether a `G` is now waiting for its letter. */
  pending: boolean;
  /** Where to go, when the key completed a sequence. */
  jump: Jump | null;
  /** The key belongs to the sequence: the screen must not act on it. */
  consumed: boolean;
}

/**
 * One key press in the `G` + letter sequence. `pending` says a `G` is waiting (for less than
 * `GO_TIMEOUT_MS`). A letter that maps to no screen cancels the `G` and is left to the screen.
 */
export function goKey(
  pending: boolean,
  e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean },
  typing: boolean,
): GoStep {
  if (typing || e.ctrlKey || e.metaKey || e.altKey) return { pending: false, jump: null, consumed: false };
  const key = e.key.toLowerCase();
  if (key === "shift") return { pending, jump: null, consumed: false };
  if (pending) {
    const jump = GO_LETTERS[key] ?? null;
    if (jump !== null) return { pending: false, jump, consumed: true };
  }
  if (key === "g") return { pending: true, jump: null, consumed: true };
  return { pending: false, jump: null, consumed: false };
}

/** Whether a key press lands in a place that takes text: a field, a menu or editable content. */
export function isTyping(target: EventTarget | null): boolean {
  if (typeof HTMLElement === "undefined" || !(target instanceof HTMLElement)) return false;
  return (
    target instanceof HTMLInputElement ||
    target instanceof HTMLSelectElement ||
    target instanceof HTMLTextAreaElement ||
    target.isContentEditable
  );
}

/**
 * `Ctrl+R` (`Cmd+R` on macOS) syncs now: the engine runs its free `304` probes at once instead
 * of waiting for the next interval (Issue #33). The webview would otherwise reload the page, so
 * the caller prevents that default. `Shift` or `Alt` leaves the chord alone.
 */
export function isRefreshShortcut(e: {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}): boolean {
  return (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "r";
}
