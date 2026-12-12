import type { StatusMeaningView } from "../ipc/bindings.ts";
import type { Project, ProjectItem, Store } from "../store/store.ts";
import {
  bulkEditPlan,
  resolveBulkChoice,
  type FieldChoice,
  type ResolvedBulkChange,
} from "./field-edit.ts";
import {
  CLOSED,
  groupOf,
  NO_STATUS,
  statusTone,
  type ListIssue,
  type StatusTone,
} from "./issue-list.ts";

// The status board (docs/prd.md › Screens, roadmap 05): columns by Project status, moved by
// keyboard or drag/drop through the optimistic write queue. Pure: the screen only renders what
// these functions return.

/** Fixed card height and vertical gap in px, for per-column virtualization. */
export const BOARD_CARD_HEIGHT = 92;
export const BOARD_CARD_GAP = 8;
export const BOARD_CARD_STRIDE = BOARD_CARD_HEIGHT + BOARD_CARD_GAP;

/** One column of the status board. */
export interface BoardColumn {
  /** Column heading ("Backlog", "Todo", ..., "No status", "Closed"). */
  name: string;
  /**
   * Target Status value when dropping/moving here: a status name sets that option, `null` clears
   * status (`No status`), and `undefined` marks a non-droppable column (`Closed`).
   */
  targetStatus: string | null | undefined;
  /** Whether cards can be dropped or keyboard-moved into this column. */
  droppable: boolean;
  /** Status icon tone. */
  tone: StatusTone;
  /** Semantic meaning from the Project's status option, when known. */
  meaning: StatusMeaningView | null;
  /** Issues in this column, most recently updated first (same order as the list). */
  items: ListIssue[];
}

export interface BoardLocation {
  col: number;
  row: number;
}

export type BoardMovePlan =
  | { kind: "move"; updates: ResolvedBulkChange[]; unchanged: number; skipped: number; targetName: string }
  | { kind: "noop" }
  | { kind: "invalid"; reason: string };

const MEANING_TONE: Record<StatusMeaningView, StatusTone> = {
  Backlog: "backlog",
  Todo: "todo",
  InProgress: "in-progress",
  Done: "done",
  Canceled: "canceled",
};

const FALLBACK_ORDER: readonly RegExp[] = [
  /^(backlog|icebox|triage)$/,
  /^(todo|to do|ready|planned|next)$/,
  /^(in progress|doing|started|wip)$/,
  /^(in review|review|blocked)$/,
  /^(done|completed|closed|shipped)$/,
  /^(canceled|cancelled|won'?t do|duplicate)$/,
];

const KEY_ORDER = new Intl.Collator("en", { numeric: true });

function fallbackRank(name: string): number {
  const n = name.trim().toLowerCase();
  const at = FALLBACK_ORDER.findIndex((re) => re.test(n));
  return at === -1 ? FALLBACK_ORDER.length : at;
}

function sortItems(items: ListIssue[]): ListIssue[] {
  return items.sort(
    (a, b) =>
      (a.issue.updated_at < b.issue.updated_at ? 1 : a.issue.updated_at > b.issue.updated_at ? -1 : 0) ||
      KEY_ORDER.compare(a.key, b.key),
  );
}

/**
 * Builds the board columns in Project status order, keeping empty Project status columns so users
 * can drag or move issues into them. Extra statuses from issues follow in usual order, then
 * `No status` (droppable) and `Closed` (non-droppable) when present.
 */
export function buildColumns(issues: readonly ListIssue[], projects: readonly Project[] = []): BoardColumn[] {
  const byKey = new Map<string, BoardColumn>();
  const projectOrder: BoardColumn[] = [];

  for (const project of projects) {
    for (const option of project.status_options) {
      const key = option.name.trim().toLowerCase();
      if (byKey.has(key)) continue;
      const col: BoardColumn = {
        name: option.name,
        targetStatus: option.name,
        droppable: true,
        tone: MEANING_TONE[option.meaning],
        meaning: option.meaning,
        items: [],
      };
      byKey.set(key, col);
      projectOrder.push(col);
    }
  }

  const extras = new Map<string, BoardColumn>();
  let noStatus: BoardColumn | null = null;
  let closed: BoardColumn | null = null;

  for (const item of issues) {
    const group = groupOf(item);
    if (group === NO_STATUS) {
      if (noStatus === null) {
        noStatus = {
          name: NO_STATUS,
          targetStatus: null,
          droppable: true,
          tone: statusTone(NO_STATUS),
          meaning: null,
          items: [],
        };
      }
      noStatus.items.push(item);
      continue;
    }
    if (group === CLOSED) {
      if (closed === null) {
        closed = {
          name: CLOSED,
          targetStatus: undefined,
          droppable: false,
          tone: statusTone(CLOSED),
          meaning: null,
          items: [],
        };
      }
      closed.items.push(item);
      continue;
    }
    const key = group.trim().toLowerCase();
    const known = byKey.get(key);
    if (known) {
      known.items.push(item);
      continue;
    }
    let extra = extras.get(key);
    if (!extra) {
      extra = {
        name: group,
        targetStatus: group,
        droppable: true,
        tone: statusTone(group),
        meaning: null,
        items: [],
      };
      extras.set(key, extra);
    }
    extra.items.push(item);
  }

  const extraOrder = [...extras.values()].sort(
    (a, b) => fallbackRank(a.name) - fallbackRank(b.name) || a.name.localeCompare(b.name),
  );
  const columns: BoardColumn[] = [
    ...projectOrder,
    ...extraOrder,
    ...(noStatus ? [noStatus] : []),
    ...(closed ? [closed] : []),
  ];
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
 * Validates and resolves moving `keys` to `column` under `projectOrder`, ensuring every write
 * uses an optionId that belongs to the issue's own Project and rejecting invalid drops cleanly.
 */
export function planBoardMove(
  store: Store,
  keys: readonly string[],
  column: Pick<BoardColumn, "name" | "targetStatus" | "droppable" | "meaning">,
  projectOrder: readonly string[],
): BoardMovePlan {
  if (!column.droppable || column.targetStatus === undefined) {
    return { kind: "invalid", reason: `Cannot move issues into ${column.name}. Use Shift+C to close.` };
  }
  if (keys.length === 0) return { kind: "noop" };

  const plan = bulkEditPlan(store, keys, "Status", projectOrder);
  if (plan.kind === "note") return { kind: "invalid", reason: plan.text };

  const choice: FieldChoice =
    column.targetStatus === null
      ? { id: null, name: NO_STATUS, tone: statusTone(NO_STATUS), level: null, meaning: null, priorityLevel: null }
      : (plan.target.choices.find(
          (c) => c.id !== null && c.name.trim().toLowerCase() === column.targetStatus?.trim().toLowerCase(),
        ) ?? {
          id: column.targetStatus,
          name: column.targetStatus,
          tone: null,
          level: null,
          meaning: column.meaning,
          priorityLevel: null,
        });

  const { updates, unchanged, skipped } = resolveBulkChoice(plan.target, choice);
  if (updates.length === 0) {
    if (unchanged > 0 && skipped === 0) return { kind: "noop" };
    return {
      kind: "invalid",
      reason: `Cannot move to ${column.name}: no matching status option in the issue's Project.`,
    };
  }
  return { kind: "move", updates, unchanged, skipped, targetName: column.name };
}

/** Whether dropping `keys` on `column` is valid, a same-column no-op, or invalid. */
export function dropDisposition(
  store: Store,
  keys: readonly string[],
  column: Pick<BoardColumn, "name" | "targetStatus" | "droppable" | "meaning">,
  projectOrder: readonly string[],
): "valid" | "noop" | "invalid" {
  const plan = planBoardMove(store, keys, column, projectOrder);
  if (plan.kind === "move") return "valid";
  return plan.kind;
}

/** Applies a local optimistic item overlay (used when no external `onMoveStatus` handler is wired). */
export function applyBoardOverlay(store: Store, overlay: ReadonlyMap<string, ProjectItem>): Store {
  if (overlay.size === 0) return store;
  const items = new Map(store.items);
  for (const [id, item] of overlay) items.set(id, item);
  return { ...store, items };
}
