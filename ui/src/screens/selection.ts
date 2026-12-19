import type { Row } from "./issue-list.ts";

// Multi-select state for the issue list (docs/prd.md › Keyboard: X, Shift, Esc). Pure: the list
// holds this state and passes it here on each key or click.

/**
 * Selected issue keys (`owner/name#12`), the anchor for Shift ranges, and the selection that
 * existed before the active Shift range started (so shrinking a Shift range unselects the rows
 * left behind without disturbing earlier disjoint selections).
 */
export interface SelectionState {
  keys: ReadonlySet<string>;
  anchor: string | null;
  rangeBase: ReadonlySet<string>;
}

const EMPTY_SET: ReadonlySet<string> = new Set();

export const NO_SELECTION: SelectionState = {
  keys: EMPTY_SET,
  anchor: null,
  rangeBase: EMPTY_SET,
};

/** Every key of `keys` selected, with `anchor` as the Shift anchor (select all). */
export function selectAll(keys: readonly string[], anchor: string | null): SelectionState {
  const all = new Set(keys);
  return { keys: all, anchor, rangeBase: all };
}

/** Clears all selected issues and the Shift anchor. */
export function clearSelection(): SelectionState {
  return NO_SELECTION;
}

/**
 * Toggles `key` in the selection (`X` or a checkbox click). Updates the Shift anchor to `key` and
 * commits the resulting set as the base for any subsequent Shift range.
 */
export function toggleSelection(state: SelectionState, key: string): SelectionState {
  const next = new Set(state.keys);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  return {
    keys: next,
    anchor: key,
    rangeBase: next,
  };
}

/**
 * Extends (or shrinks) a Shift range from `anchor` to `targetKey` in the current `rows` order,
 * skipping group headers.
 *
 * - If nothing is selected yet, starts a fresh range from `fallbackAnchor ?? targetKey` with an
 *   empty base.
 * - Otherwise, keeps `state.anchor` if it is still in `rows` (else `fallbackAnchor ?? targetKey`)
 *   and unions `state.rangeBase` with the inclusive range `[anchor .. targetKey]`.
 */
export function extendSelection(
  state: SelectionState,
  rows: readonly Row[],
  fallbackAnchor: string | null,
  targetKey: string,
): SelectionState {
  return extendSelectionOver(state, issueKeysInRows(rows), fallbackAnchor, targetKey);
}

/**
 * `extendSelection` over a plain list of keys in display order: the Inbox has no group headers,
 * so it hands its rows' keys directly.
 */
export function extendSelectionOver(
  state: SelectionState,
  ordered: readonly string[],
  fallbackAnchor: string | null,
  targetKey: string,
): SelectionState {
  const targetAt = ordered.indexOf(targetKey);
  if (targetAt === -1) return state;

  const startingFresh = state.keys.size === 0;
  const candidateAnchor = startingFresh ? (fallbackAnchor ?? targetKey) : (state.anchor ?? fallbackAnchor ?? targetKey);
  const anchorAt = ordered.indexOf(candidateAnchor);
  const resolvedAnchorAt = anchorAt !== -1 ? anchorAt : targetAt;
  const resolvedAnchor = ordered[resolvedAnchorAt] ?? targetKey;
  const base = startingFresh ? EMPTY_SET : state.rangeBase;

  const from = Math.min(resolvedAnchorAt, targetAt);
  const to = Math.max(resolvedAnchorAt, targetAt);
  const next = new Set(base);
  for (let i = from; i <= to; i++) {
    const key = ordered[i];
    if (key !== undefined) next.add(key);
  }
  return {
    keys: next,
    anchor: resolvedAnchor,
    rangeBase: base,
  };
}

/**
 * The selected keys that are currently visible in `rows`, in the list's display order. Hidden or
 * removed issues are never included in bulk actions or the selection count.
 */
export function visibleSelection(selected: ReadonlySet<string>, rows: readonly Row[]): string[] {
  if (selected.size === 0) return [];
  const out: string[] = [];
  for (const row of rows) {
    if (row.kind === "issue" && selected.has(row.item.key)) out.push(row.item.key);
  }
  return out;
}

function issueKeysInRows(rows: readonly Row[]): string[] {
  const out: string[] = [];
  for (const row of rows) {
    if (row.kind === "issue") out.push(row.item.key);
  }
  return out;
}
