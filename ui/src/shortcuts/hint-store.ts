// Which keyboard hints the footer bar shows. Each screen part announces its own; the most specific
// one wins: what holds the focus over what is open over the page under it.

import type { ShortcutId } from "./registry.ts";

/** What the keys do, and the shortcuts that do it: `J K move`. */
export interface Hint {
  label: string;
  keys: readonly ShortcutId[];
}

export function hint(label: string, ...keys: ShortcutId[]): Hint {
  return { label, keys };
}

/** A page, something open over it (a detail), or a box holding the focus. */
export type Level = "page" | "over" | "focus";

const RANK: Readonly<Record<Level, number>> = { page: 0, over: 1, focus: 2 };
const NONE: readonly Hint[] = [];

export function createHintStore() {
  const layers = new Map<object, { level: Level; hints: readonly Hint[] }>();
  const listeners = new Set<() => void>();
  let current: readonly Hint[] = NONE;
  const update = () => {
    let best: { level: Level; hints: readonly Hint[] } | undefined;
    // In insertion order: of two at one level, the later one is the newer.
    for (const layer of layers.values()) {
      if (best === undefined || RANK[layer.level] >= RANK[best.level]) best = layer;
    }
    const next = best?.hints ?? NONE;
    if (next === current) return;
    current = next;
    for (const listener of listeners) listener();
  };
  return {
    /** Shows `hints` until the returned function is called. */
    show(level: Level, hints: readonly Hint[]): () => void {
      const token = {};
      layers.set(token, { level, hints });
      update();
      return () => {
        layers.delete(token);
        update();
      };
    },
    current: () => current,
    subscribe(listener: () => void): () => void {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

export const hintStore = createHintStore();
