// The `G` + letter sequence that jumps between screens (docs/prd.md › Keyboard). Each screen's own
// keys are in the registry and read by the screen; single letters never fire while typing.

import { pressed, type KeyPress, type ShortcutId } from "./registry.ts";

/** The screens `G` followed by a letter jumps to. */
export type Jump =
  | "issues"
  | "board"
  | "timeline"
  | "split"
  | "sources"
  | "inbox"
  | "releases"
  | "actions"
  | "prs"
  | "views";

/** `G L` is the list, another name for the issues. `G B`, `G T` and `G D` are the board, the timeline and the split. */
const JUMPS: readonly (readonly [ShortcutId, Jump])[] = [
  ["go.issues", "issues"],
  ["go.list", "issues"],
  ["go.board", "board"],
  ["go.timeline", "timeline"],
  ["go.split", "split"],
  ["go.prs", "prs"],
  ["go.releases", "releases"],
  ["go.actions", "actions"],
  ["go.sources", "sources"],
  ["go.inbox", "inbox"],
  ["go.views", "views"],
];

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
 * One key press in the sequence. `pending` says a `G` is waiting (for less than `GO_TIMEOUT_MS`).
 * A letter that maps to no screen cancels the `G` and is left to the screen.
 */
export function goKey(pending: boolean, e: KeyPress, typing: boolean): GoStep {
  if (typing || e.ctrlKey || e.metaKey || e.altKey) return { pending: false, jump: null, consumed: false };
  if (e.key === "Shift") return { pending, jump: null, consumed: false };
  if (pending) {
    const jump = JUMPS.find(([id]) => pressed(e, id))?.[1];
    if (jump !== undefined) return { pending: false, jump, consumed: true };
  }
  if (pressed(e, "go.prefix")) return { pending: true, jump: null, consumed: true };
  return { pending: false, jump: null, consumed: false };
}

/** Whether a key press lands in a place that takes text: a field, a menu or editable content. */
export function isTyping(target: EventTarget | null): boolean {
  if (typeof HTMLElement === "undefined" || !(target instanceof HTMLElement)) return false;
  return (
    target instanceof HTMLInputElement ||
    // <Select>'s trigger, and any other combobox: it has its own keys.
    target.getAttribute("role") === "combobox" ||
    target instanceof HTMLTextAreaElement ||
    target.isContentEditable
  );
}
