// The one place that draws keyboard keys: the chips and the footer's hint bar (docs/design.md › Key, Shortcuts).

import "./Keys.css";
import { useLayoutEffect, useState, useSyncExternalStore } from "react";
import { KeyChips } from "./KeyChips.tsx";
import { hintStore, type Hint, type Level } from "./hint-store.ts";
import { chips } from "./registry.ts";

/** Hints as `J K move`, one after the other. */
export function KeyHints({ hints, className, chipClassName }: {
  hints: readonly Hint[];
  className: string;
  chipClassName?: string;
}) {
  return (
    <>
      {hints.map((h) => (
        <span key={h.label} className={className}>
          <KeyChips keys={h.keys.flatMap(chips)} className={chipClassName} /> {h.label}
        </span>
      ))}
    </>
  );
}

/**
 * Shows `hints` in the footer bar while the caller is mounted. Pass an empty list to show none.
 * The list may be rebuilt on each render: only a change in what it says re-registers it.
 */
export function useHints(level: Level, hints: readonly Hint[]) {
  const said = JSON.stringify(hints);
  useLayoutEffect(() => {
    const list = JSON.parse(said) as Hint[];
    return list.length === 0 ? undefined : hintStore.show(level, list);
  }, [level, said]);
}

/**
 * Hints of a text box, shown while it holds the focus. Spread the result on the box.
 */
export function useFocusHints(hints: readonly Hint[]) {
  const [focused, setFocused] = useState(false);
  useHints("focus", focused ? hints : []);
  return { onFocus: () => setFocused(true), onBlur: () => setFocused(false) };
}

/** The bar at the foot of the page. Nothing to say, no bar. */
export function HintBar() {
  const hints = useSyncExternalStore(hintStore.subscribe, hintStore.current);
  if (hints.length === 0) return null;
  return (
    <footer className="hint-bar" aria-label="Keyboard hints">
      <KeyHints hints={hints} className="hint" />
    </footer>
  );
}
