import type { StatusCategoryView } from "../ipc/bindings.ts";
import type { Store } from "../store/store.ts";
import { CLOSED, NO_STATUS, type ListIssue, type StatusTone, listGroup } from "./issue-list.ts";
import { entryTone, planningPlan, same, type StatusEntry } from "./planning.ts";

// The status board (docs/prd.md › Screens, roadmap 05): a column per status the repositories in
// view offer, moved by keyboard or drag and drop. Pure: the screen only renders what these
// functions return. What a status means and what a repository offers is planning.ts's.

/** Fixed card height and vertical gap in px, for per-column virtualization. */
export const BOARD_CARD_HEIGHT = 104;
export const BOARD_CARD_GAP = 8;
export const BOARD_CARD_STRIDE = BOARD_CARD_HEIGHT + BOARD_CARD_GAP;

/** One column of the status board. */
export interface BoardColumn {
  /** Column heading ("Backlog", "In progress", ..., "No status", "Closed"). */
  name: string;
  /** The status a drop sets: its name. */
  status: string;
  /** Whether cards can be dropped or keyboard-moved into this column. */
  droppable: boolean;
  /** Why a drop here is refused, said in a note; `null` for a column that takes drops. */
  refusal: string | null;
  /** The status's category; `null` for No status and Closed. */
  category: StatusCategoryView | null;
  /** Status icon tone, from the category. */
  tone: StatusTone;
  /** Issues in this column, most recently updated first (same order as the list). */
  items: ListIssue[];
}

export interface BoardLocation {
  col: number;
  row: number;
}

export type BoardMovePlan =
  | { kind: "move"; issueIds: string[]; name: string; skipped: number }
  | { kind: "noop" }
  | { kind: "invalid"; reason: string };

const KEY_ORDER = new Intl.Collator("en", { numeric: true });

function sortItems(items: ListIssue[]): ListIssue[] {
  return items.sort(
    (a, b) =>
      (a.issue.updated_at < b.issue.updated_at ? 1 : a.issue.updated_at > b.issue.updated_at ? -1 : 0) ||
      KEY_ORDER.compare(a.key, b.key),
  );
}

/** Why a column that never takes a drop refuses it. */
function refusalOf(entry: StatusEntry): string | null {
  if (entry.name === NO_STATUS) return "A status cannot be cleared. Drop the issue on the status it should have.";
  if (entry.name === CLOSED) return "Closed has no status of its own. Drop the issue on Done or Not planned.";
  if (entry.category === "Duplicate") return "Duplicate needs the other issue: set it on GitHub.";
  return null;
}

/**
 * The columns, in the order of `entries` (`statusEntries`): a column per status the repositories
 * in view offer, empty ones included so cards can be moved into them; Duplicate, No status and
 * Closed only when an issue has them, and none of the three takes a drop.
 */
export function buildColumns(issues: readonly ListIssue[], entries: readonly StatusEntry[]): BoardColumn[] {
  const columns = entries.map((entry): BoardColumn => {
    const refusal = refusalOf(entry);
    return {
      name: entry.name,
      status: entry.name,
      droppable: refusal === null,
      refusal,
      category: entry.category,
      tone: entryTone(entry),
      items: [],
    };
  });
  const byKey = new Map(columns.map((c) => [c.name.trim().toLowerCase(), c]));
  for (const item of issues) byKey.get(listGroup(item).trim().toLowerCase())?.items.push(item);
  for (const col of columns) sortItems(col.items);
  return columns;
}

/** Finds `key` in `columns`, or falls back to the first card in the first non-empty column. */
export function boardFocusLocation(columns: readonly BoardColumn[], key: string | null): BoardLocation | null {
  if (key !== null) {
    for (let col = 0; col < columns.length; col++) {
      const items = columns[col]?.items;
      if (!items) continue;
      const row = items.findIndex((i) => i.key === key);
      if (row !== -1) return { col, row };
    }
  }
  for (let col = 0; col < columns.length; col++) {
    if ((columns[col]?.items.length ?? 0) > 0) return { col, row: 0 };
  }
  return null;
}

/** Moves focus up or down within the current column, stopping at the column's ends. */
export function moveBoardFocusVertical(
  columns: readonly BoardColumn[],
  key: string | null,
  step: 1 | -1,
): string | null {
  const loc = boardFocusLocation(columns, key);
  if (loc === null) return null;
  const items = columns[loc.col]?.items ?? [];
  const next = Math.min(Math.max(loc.row + step, 0), items.length - 1);
  return items[next]?.key ?? null;
}

/** Moves focus to the nearest non-empty column in `step` direction, preserving row index when possible. */
export function moveBoardFocusHorizontal(
  columns: readonly BoardColumn[],
  key: string | null,
  step: 1 | -1,
): string | null {
  const loc = boardFocusLocation(columns, key);
  if (loc === null) return null;
  for (let col = loc.col + step; col >= 0 && col < columns.length; col += step) {
    const items = columns[col]?.items;
    if (items && items.length > 0) {
      const row = Math.min(loc.row, items.length - 1);
      return items[row]?.key ?? null;
    }
  }
  return columns[loc.col]?.items[loc.row]?.key ?? null;
}

/**
 * The adjacent droppable column (including empty ones) for a direct keyboard move from `key`'s
 * column, or `null` at the edge.
 */
export function adjacentMoveTarget(
  columns: readonly BoardColumn[],
  key: string | null,
  step: 1 | -1,
): BoardColumn | null {
  const loc = boardFocusLocation(columns, key);
  if (loc === null) return null;
  for (let col = loc.col + step; col >= 0 && col < columns.length; col += step) {
    const candidate = columns[col];
    if (candidate?.droppable) return candidate;
  }
  return null;
}

/**
 * Validates and resolves moving `keys` to `column`: the issues that are not there yet, or why
 * the move is refused. Dropping on Done or Not planned closes, on an open status reopens: the
 * engine does it with the status. A selection across repositories is one change, so every
 * repository must offer the status (the engine is all or nothing).
 */
export function planBoardMove(
  store: Store,
  keys: readonly string[],
  column: Pick<BoardColumn, "name" | "status" | "droppable" | "refusal">,
): BoardMovePlan {
  if (!column.droppable) return { kind: "invalid", reason: column.refusal ?? `Cannot move issues into ${column.name}.` };
  if (keys.length === 0) return { kind: "noop" };
  const plan = planningPlan(store, keys, "Status");
  if (plan.kind === "note") return { kind: "invalid", reason: plan.text };
  const { target } = plan;
  if (target.empty !== null) return { kind: "invalid", reason: target.empty };
  const wanted = target.choices.find((c) => c.id !== null && same(c.id, column.status));
  if (wanted === undefined || wanted.disabled) {
    return { kind: "invalid", reason: wanted?.reason ?? `Cannot move to ${column.name}: no repository of the selection offers it.` };
  }
  const issueIds = target.issueIds.filter((id) => {
    const status = store.issues.get(id)?.planning.status;
    return status === null || status === undefined || !same(status.name, wanted.name);
  });
  if (issueIds.length === 0) return { kind: "noop" };
  return { kind: "move", issueIds, name: wanted.name, skipped: target.skipped };
}

/** Whether dropping `keys` on `column` is valid, a same-column no-op, or invalid. */
export function dropDisposition(
  store: Store,
  keys: readonly string[],
  column: Pick<BoardColumn, "name" | "status" | "droppable" | "refusal">,
): "valid" | "noop" | "invalid" {
  const plan = planBoardMove(store, keys, column);
  if (plan.kind === "move") return "valid";
  return plan.kind;
}
