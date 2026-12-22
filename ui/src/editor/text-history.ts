// The undo history of a one-line field edited in place (the title). Pure: the webview's own undo
// does not survive a controlled input.

export interface TextHistory {
  readonly past: readonly string[];
  readonly present: string;
  readonly future: readonly string[];
}

/** The step still being typed: the next character in the same place joins it. */
interface Run {
  kind: "type" | "delete";
  /** Where the caret was left. */
  at: number;
}

/** Kept beside the history, so its shape stays the three lists. A history without one starts a new step. */
const runs = new WeakMap<TextHistory, Run>();

export function startHistory(text: string): TextHistory {
  return { past: [], present: text, future: [] };
}

interface Change {
  removed: number;
  inserted: string;
  /** Every place it may have happened: `aab` to `ab` could have lost either `a`. */
  from: number;
  to: number;
}

function changeOf(before: string, after: string): Change {
  const shortest = Math.min(before.length, after.length);
  let head = 0;
  while (head < shortest && before[head] === after[head]) head++;
  let tail = 0;
  while (tail < shortest && before[before.length - 1 - tail] === after[after.length - 1 - tail]) tail++;
  const clipped = Math.min(tail, shortest - head);
  return {
    removed: before.length - head - clipped,
    inserted: after.slice(head, after.length - clipped),
    from: Math.max(0, shortest - tail),
    to: head,
  };
}

/**
 * A new text. Typing one character after another inside a word is one step, and so is deleting one
 * after another; anything else (a paste, a longer deletion, replacing a selection, a new word) is
 * its own step. Clears `future`. The same text changes nothing.
 */
export function record(history: TextHistory, text: string): TextHistory {
  const before = history.present;
  if (text === before) return history;
  const change = changeOf(before, text);
  const run = runs.get(history);
  const within = (at: number) => at >= change.from && at <= change.to;
  let next: Run | null = null;
  let joins = false;
  if (change.removed === 0 && change.inserted.length === 1) {
    let at = change.to;
    if (run?.kind === "type" && within(run.at)) {
      at = run.at;
      joins = !(/\s/.test(before[at - 1] ?? "") && !/\s/.test(change.inserted));
    }
    next = { kind: "type", at: at + 1 };
  } else if (change.removed === 1 && change.inserted === "") {
    let at = change.to;
    if (run?.kind === "delete") {
      // Backspace takes the character before the caret, Delete the one after it.
      if (within(run.at - 1)) [at, joins] = [run.at - 1, true];
      else if (within(run.at)) [at, joins] = [run.at, true];
    }
    next = { kind: "delete", at };
  }
  const result: TextHistory = { past: joins ? history.past : [...history.past, before], present: text, future: [] };
  if (next !== null) runs.set(result, next);
  return result;
}

export function undo(history: TextHistory): TextHistory {
  const present = history.past.at(-1);
  if (present === undefined) return history;
  return { past: history.past.slice(0, -1), present, future: [history.present, ...history.future] };
}

export function redo(history: TextHistory): TextHistory {
  const [present, ...future] = history.future;
  if (present === undefined) return history;
  return { past: [...history.past, history.present], present, future };
}
