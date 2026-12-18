// What typing does to the Markdown source. Every command takes a `{ state, dispatch }` target,
// so tests feed an EditorState directly and the editor feeds its EditorView.

import { insertNewlineContinueMarkupCommand } from "@codemirror/lang-markdown";
import { EditorSelection, type ChangeSpec, type EditorState, type TransactionSpec } from "@codemirror/state";

const continueTight = insertNewlineContinueMarkupCommand({ nonTightLists: false });

export interface Target {
  state: EditorState;
  dispatch: (spec: TransactionSpec) => void;
}

/** Enter: continue a list, a task list or a quote; an empty item ends it. False elsewhere. */
export function continueMarkup(target: Target): boolean {
  // Tight lists only: an empty item ends the list at once, instead of first making it loose.
  return continueTight(target);
}

const ITEM = /^(\s*)([-*+]|\d+[.)])(\s+)/;

/** The width a nested item is pushed by: its parent's marker and the space after it. */
function itemWidth(line: string): number | null {
  const match = ITEM.exec(line);
  if (match === null) return null;
  return (match[2] as string).length + 1;
}

/** Tab: nest the list items the selection touches. False outside a list, so Tab leaves the field. */
export function indentItems(target: Target): boolean {
  const { state } = target;
  const changes: ChangeSpec[] = [];
  for (const range of state.selection.ranges) {
    for (let n = state.doc.lineAt(range.from).number; n <= state.doc.lineAt(range.to).number; n++) {
      const line = state.doc.line(n);
      const width = itemWidth(line.text);
      if (width !== null) changes.push({ from: line.from, insert: " ".repeat(width) });
    }
  }
  if (changes.length === 0) return false;
  target.dispatch({ changes, userEvent: "input.indent" });
  return true;
}

/** Shift+Tab: lift the list items the selection touches by one level. */
export function outdentItems(target: Target): boolean {
  const { state } = target;
  const changes: ChangeSpec[] = [];
  let inList = false;
  for (const range of state.selection.ranges) {
    for (let n = state.doc.lineAt(range.from).number; n <= state.doc.lineAt(range.to).number; n++) {
      const line = state.doc.line(n);
      const width = itemWidth(line.text);
      if (width === null) continue;
      inList = true;
      const spaces = /^ */.exec(line.text)?.[0].length ?? 0;
      const take = Math.min(spaces, width);
      if (take > 0) changes.push({ from: line.from, to: line.from + take });
    }
  }
  if (!inList) return false;
  if (changes.length > 0) target.dispatch({ changes, userEvent: "delete.dedent" });
  return true;
}

/**
 * Ctrl/Cmd+B, I and E: wrap the selection in `mark`, or take the mark off when it is already
 * there. With nothing selected, the marks go in and the cursor between them.
 */
export function wrapSelection(target: Target, mark: string): boolean {
  const { state } = target;
  const spec = state.changeByRange((range) => {
    const before = state.sliceDoc(Math.max(0, range.from - mark.length), range.from);
    const after = state.sliceDoc(range.to, range.to + mark.length);
    if (!range.empty && before === mark && after === mark) {
      return {
        changes: [
          { from: range.from - mark.length, to: range.from },
          { from: range.to, to: range.to + mark.length },
        ],
        range: EditorSelection.range(range.from - mark.length, range.to - mark.length),
      };
    }
    return {
      changes: [
        { from: range.from, insert: mark },
        { from: range.to, insert: mark },
      ],
      range: EditorSelection.range(range.from + mark.length, range.to + mark.length),
    };
  });
  target.dispatch({ ...spec, userEvent: "input.format", scrollIntoView: true });
  return true;
}

/** Ctrl/Cmd+K: turn the selection into a link's text and leave the cursor where the URL goes. */
export function insertLink(target: Target): boolean {
  const { state } = target;
  const spec = state.changeByRange((range) => {
    const text = state.sliceDoc(range.from, range.to);
    return {
      changes: { from: range.from, to: range.to, insert: `[${text}]()` },
      range: EditorSelection.cursor(range.from + text.length + 3),
    };
  });
  target.dispatch({ ...spec, userEvent: "input.format", scrollIntoView: true });
  return true;
}

const URL_ONLY = /^https?:\/\/\S+$/;

/** Pasting a URL over a selection makes the selection the link's text. Null when it does not apply. */
export function pasteLink(state: EditorState, pasted: string): TransactionSpec | null {
  const url = pasted.trim();
  if (!URL_ONLY.test(url) || state.selection.ranges.length !== 1 || state.selection.main.empty) return null;
  const { from, to } = state.selection.main;
  if (state.sliceDoc(from, to).includes("\n")) return null;
  const insert = `[${state.sliceDoc(from, to)}](${url})`;
  return {
    changes: { from, to, insert },
    selection: EditorSelection.cursor(from + insert.length),
    userEvent: "input.paste",
    scrollIntoView: true,
  };
}

/** Clicking a task list's checkbox: the change that flips `[ ]` and `[x]` at `from`. Null when it is not one. */
export function toggleTask(state: EditorState, from: number): TransactionSpec | null {
  const mark = state.sliceDoc(from, from + 3);
  if (!/^\[[ xX]\]$/.test(mark)) return null;
  return { changes: { from: from + 1, to: from + 2, insert: mark[1] === " " ? "x" : " " }, userEvent: "input.toggle" };
}
