// The pure part of <ContextMenu> (ContextMenu.tsx): the entries, which levels are open and how
// the keys walk them, and where a menu goes. It knows nothing of what the entries do.

import type { ReactNode } from "react";
import type { ShortcutId } from "../shortcuts/registry.ts";

export interface MenuItem {
  label: string;
  /** Run when the item is chosen; an item with `children` opens them instead. */
  run?: () => void;
  children?: readonly MenuEntry[];
  disabled?: boolean | undefined;
  /** Why a disabled item cannot be chosen, shown under its label. */
  reason?: string | undefined;
  /** Shown as key chips; pressing it with the menu open chooses the item. */
  shortcut?: ShortcutId;
  /** Drawn before the label. */
  icon?: ReactNode;
  /** The current value among siblings: it gets a check. */
  checked?: boolean;
}

export type MenuEntry = MenuItem | { separator: true };

/**
 * The active entry of each open level, the root first; `-1` when a level has none. A level past
 * the first is the submenu of the active item of the one before.
 */
export type MenuState = readonly number[];

export function isItem(entry: MenuEntry | undefined): entry is MenuItem {
  return entry !== undefined && !("separator" in entry);
}

function enabled(entry: MenuEntry | undefined): entry is MenuItem {
  return isItem(entry) && entry.disabled !== true;
}

/** The entries of each open level, the root first. */
export function openLevels(entries: readonly MenuEntry[], state: MenuState): (readonly MenuEntry[])[] {
  const levels = [entries];
  for (let depth = 0; depth < state.length - 1; depth++) {
    const parent = levels[depth]?.[state[depth] ?? -1];
    if (!enabled(parent) || parent.children === undefined) break;
    levels.push(parent.children);
  }
  return levels;
}

/** The next item that can be chosen from `from`, `by` one step, around the ends; `-1` if none. */
function walk(level: readonly MenuEntry[], from: number, by: 1 | -1): number {
  const count = level.length;
  const start = from >= 0 ? from : by === 1 ? -1 : 0;
  for (let step = 1; step <= count; step++) {
    const at = (((start + by * step) % count) + count) % count;
    if (enabled(level[at])) return at;
  }
  return -1;
}

/** Where a submenu starts: the checked item, or the first one that can be chosen. */
function initial(level: readonly MenuEntry[]): number {
  const checked = level.findIndex((entry) => enabled(entry) && entry.checked === true);
  return checked >= 0 ? checked : walk(level, -1, 1);
}

export type MenuMove = "up" | "down" | "first" | "last" | "in" | "out";

/** The state after a key: `up`/`down`/`first`/`last` move, `in`/`out` open and leave a submenu. */
export function moveMenu(entries: readonly MenuEntry[], state: MenuState, move: MenuMove): MenuState {
  const levels = openLevels(entries, state);
  const depth = levels.length - 1;
  const level = levels[depth] ?? [];
  const at = state[depth] ?? -1;
  const set = (next: number) => [...state.slice(0, depth), next];
  switch (move) {
    case "down":
      return set(walk(level, at, 1));
    case "up":
      return set(walk(level, at, -1));
    case "first":
      return set(walk(level, -1, 1));
    case "last":
      return set(walk(level, -1, -1));
    case "in": {
      const item = level[at];
      if (!enabled(item) || item.children === undefined) return state;
      return [...set(at), initial(item.children)];
    }
    case "out":
      return depth === 0 ? state : state.slice(0, depth);
  }
}

/** The pointer is over an entry: it becomes active, and its submenu shows with nothing active. */
export function hoverMenu(entries: readonly MenuEntry[], state: MenuState, depth: number, index: number): MenuState {
  const entry = openLevels(entries, state)[depth]?.[index];
  if (!enabled(entry)) return state;
  const path = [...state.slice(0, depth), index];
  if (entry.children === undefined) return path;
  // Already open under the pointer: what is active inside it stays.
  return state[depth] === index && state.length > depth + 1 ? state : [...path, -1];
}

/** How far into its row a menu opened by a key starts. */
const KEYBOARD_MENU_INDENT = 48;

/**
 * Where a row's menu opens: at the pointer, or under the row when a key opened it. Such a menu
 * flips above the row (`flipY`), never over it.
 */
export function menuAt(
  pointer: { x: number; y: number } | null,
  row: { left: number; top: number; bottom: number } | undefined,
  view: Box,
): { x: number; y: number; keyboard: boolean; flipY?: number } {
  if (pointer !== null) return { ...pointer, keyboard: false };
  if (row !== undefined) return { x: row.left + KEYBOARD_MENU_INDENT, y: row.bottom, keyboard: true, flipY: row.top };
  return { x: view.width / 2, y: view.height / 3, keyboard: true };
}

export interface Box {
  width: number;
  height: number;
}

export interface Placement {
  left: number;
  top: number;
  /** The corner the menu grows from, as `--surface-origin` takes it. */
  origin: `${"left" | "right"} ${"top" | "bottom"}`;
}

/** Room kept between a menu and the window's edge. */
const MARGIN = 8;

/**
 * Where a menu opening at a point goes: right and down from it, or to the other side when it would
 * leave the window, then clamped inside it. A submenu passes its parent's left edge as `flipAt`,
 * so that on the left it sits beside the parent and not over it. `flipY` does the same upwards.
 */
export function placeAt(
  point: { x: number; y: number },
  box: Box,
  view: Box,
  flipAt: number = point.x,
  flipY: number = point.y,
): Placement {
  const fitsRight = point.x + box.width + MARGIN <= view.width;
  const fitsBelow = point.y + box.height + MARGIN <= view.height;
  const clamp = (value: number, size: number, room: number) =>
    Math.max(MARGIN, Math.min(value, room - size - MARGIN));
  return {
    left: clamp(fitsRight ? point.x : flipAt - box.width, box.width, view.width),
    top: clamp(fitsBelow ? point.y : flipY - box.height, box.height, view.height),
    origin: `${fitsRight ? "left" : "right"} ${fitsBelow ? "top" : "bottom"}`,
  };
}
