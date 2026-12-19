import { useCallback, useMemo, useState } from "react";
import {
  clearSelection,
  extendSelectionOver,
  NO_SELECTION,
  selectAll as selectAllOf,
  toggleSelection,
  type SelectionState,
} from "./selection.ts";

/** `state` restricted to `ordered`: the same object when nothing was hidden. */
export function pruneSelection(state: SelectionState, ordered: readonly string[]): SelectionState {
  if (state.keys.size === 0 && state.anchor === null) return state;
  const shown = new Set(ordered);
  const keys = restrict(state.keys, shown);
  const rangeBase = restrict(state.rangeBase, shown);
  const anchor = state.anchor !== null && shown.has(state.anchor) ? state.anchor : null;
  if (keys === state.keys && rangeBase === state.rangeBase && anchor === state.anchor) return state;
  return { keys, anchor, rangeBase };
}

function restrict(set: ReadonlySet<string>, shown: ReadonlySet<string>): ReadonlySet<string> {
  if (set.size === 0) return set;
  const kept = new Set<string>();
  for (const key of set) if (shown.has(key)) kept.add(key);
  return kept.size === set.size ? set : kept;
}

export interface Selection {
  state: SelectionState;
  /** The checked keys that are shown, in display order: what a bulk command acts on. */
  selected: string[];
  has: (key: string) => boolean;
  toggle: (key: string) => void;
  /** The Shift range from the anchor (else `fallbackAnchor`) to `key`. */
  extend: (key: string, fallbackAnchor: string | null) => void;
  selectAll: (anchor: string | null) => void;
  clear: () => void;
  /** Unchecks every key but `keys` (what a bulk command leaves checked: the ones that failed). */
  retain: (keys: readonly string[]) => void;
}

/**
 * The multi-select state of a list (docs/design.md › Bulk selection), over the keys it shows in
 * display order. A key that leaves `orderedKeys` (a filter, a sync, a fold) is unchecked, so the
 * count and every bulk command only ever see what is on screen.
 */
export function useSelection(orderedKeys: readonly string[]): Selection {
  const [raw, setRaw] = useState<SelectionState>(NO_SELECTION);
  const state = useMemo(() => pruneSelection(raw, orderedKeys), [raw, orderedKeys]);
  // What leaves the list stays unchecked: lifting a filter does not bring it back.
  if (state !== raw) setRaw(state);
  const selected = useMemo(() => orderedKeys.filter((key) => state.keys.has(key)), [orderedKeys, state.keys]);
  const update = useCallback(
    (next: (prev: SelectionState) => SelectionState) => setRaw((prev) => next(pruneSelection(prev, orderedKeys))),
    [orderedKeys],
  );
  const clear = useCallback(() => setRaw(clearSelection()), []);
  return useMemo(() => ({
    state,
    selected,
    has: (key) => state.keys.has(key),
    toggle: (key) => update((prev) => toggleSelection(prev, key)),
    extend: (key, fallbackAnchor) => update((prev) => extendSelectionOver(prev, orderedKeys, fallbackAnchor, key)),
    selectAll: (anchor) => setRaw(selectAllOf(orderedKeys, anchor)),
    clear,
    retain: (keys) =>
      setRaw((prev) => {
        const kept = new Set(keys);
        const only = (set: ReadonlySet<string>) => new Set([...set].filter((k) => kept.has(k)));
        return { keys: only(prev.keys), anchor: prev.anchor, rangeBase: only(prev.rangeBase) };
      }),
  }), [state, selected, update, orderedKeys, clear]);
}
