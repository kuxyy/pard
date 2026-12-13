import { CommandPalette } from "./CommandPalette.tsx";
import { syncNow } from "./SyncNowButton.tsx";
import type { ActionTarget } from "./command-palette.ts";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type UIEvent,
} from "react";
import { EMPTY_STORE, issueByKey, projectById, type Project, type Store } from "../store/store.ts";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import {
  ambiguousRepos,
  buildRows,
  facets,
  filterIssues,
  focusIndex,
  listAction,
  listIssues,
  moveFocus,
  neighbour,
  NO_CYCLE,
  NO_FILTERS,
  NO_PRIORITY,
  NO_PROJECT,
  numberLabel,
  numberWidth,
  rowHeight,
  scopedProjectOrder,
  shortDate,
  type Filters,
  type ListIssue,
  type Row,
} from "./issue-list.ts";
import { revealScroll, rowOffsets, visibleRange } from "./virtual-window.ts";
import { detailAction, stepOpen } from "./issue-detail.ts";
import { isTyping } from "../shortcuts/go.ts";
import { EmptyState } from "./EmptyState.tsx";
import { DisplayMenu } from "./DisplayMenu.tsx";
import { Avatar } from "./Avatar.tsx";
import { FieldNote, type Anchor } from "./FieldMenu.tsx";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { StatusIcon } from "../icons/StatusIcon.tsx";
import { writeNote, type FieldRole, type ResolvedBulkChange } from "./field-edit.ts";
import { isRefusedNew } from "./new-issue.ts";
import {
  clearSelection,
  extendSelection,
  NO_SELECTION,
  toggleSelection,
  visibleSelection,
  type SelectionState,
} from "./selection.ts";
import {
  adjacentMoveTarget,
  buildColumns,
  moveBoardFocusHorizontal,
  moveBoardFocusVertical,
  planBoardMove,
  type BoardColumn,
} from "./board.ts";
import { boardCardId, IssueBoard } from "./IssueBoard.tsx";
import { Tooltip } from "./Tooltip.tsx";
import "./IssueBoard.css";
import { useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { ariaKeys, chips, pressed } from "../shortcuts/registry.ts";

interface Props {
  filters: Filters;
  setFilters: React.Dispatch<React.SetStateAction<Filters>>;
  store: Store;
  /** The chosen Projects in source order: an issue in several takes the first one's status. */
  projectOrder: readonly string[];
  /** `Enter` (or a double click) on an issue, with its key `owner/name#12`; also `J`/`K` in the detail. */
  onOpen: (key: string) => void;
  /**
   * `S` or `P` on the selected issues (or the focused/open issue): opens the status or priority
   * menu under `anchor`. When scoped to a single Project, `scopeProjectOrder` names that Project
   * so editing targets it.
   */
  onEditField: (
    keys: string[],
    role: FieldRole,
    anchor: Element | null,
    scopeProjectOrder?: readonly string[],
  ) => void;
  /** Controlled board view mode (`false` = list, `true` = board). */
  board: boolean;
  /** Called when the user toggles between List and Board view. */
  onBoardChange: (board: boolean) => void;
  /**
   * Direct status move (board drag/drop or move shortcut), receiving the precomputed per-Project
   * `updates` from `planBoardMove`, the anchor element, and the count of skipped items.
   */
  onMoveStatus: (updates: ResolvedBulkChange[], anchor: Element | null, skipped: number) => void;
  /** `L` on the selected issues (or the focused/open issue): opens the labels menu. */
  onEditLabels: (keys: string[], anchor: Element | null) => void;
  /** `A` on the selected issues (or the focused/open issue): opens the assignees menu. */
  onEditAssignees: (keys: string[], anchor: Element | null) => void;
  /**
   * The issue open in the detail, or `null`. While one is open the list is covered but kept,
   * with its filters, focus and scroll, and it turns `J`/`K` into the next or previous issue in
   * its order and `Esc` into `onClose`.
   */
  open: string | null;
  onClose: () => void;
  /** `E` on the focused issue, or on the open one in the detail: its title and description. */
  onEditIssue: (key: string) => void;
  /** `C`, on the list or in the detail: the new-issue form. */
  onCreate: () => void;
  /** `Shift+C` on the list (selected or focused) or in the detail: closes or reopens issues. */
  onToggleState: (keys: string[], anchor: Element | null) => void;
  onAppearance: () => void;
  themeName: string;
  palette: boolean;
  onClosePalette: () => void;
  onOpenSources: () => void;
  onSignOut: () => void;
  /**
   * `Enter` on a new issue GitHub refused, focused in the list or open in the detail: the
   * new-issue form again. `next` is where the focus goes if it leaves the list.
   */
  onReopen: (key: string, next: string | null) => void;
  /** `Delete` on the focused or open issue: discards it if it is a new one GitHub refused. */
  onDiscard: (key: string, next: string | null) => void;
  /** While an editor or the new-issue form has the keys, the list and the detail have none. */
  keysOff: boolean;
  /** An issue to focus, such as one just created; a new value moves the focus to it. */
  reveal: string | null;
  /** Shown in the middle of the list while the sources hold no issue. */
  empty: ReactNode;
  /** The priority icon style (a preference), and its change from the Display menu. */
  priorityIcons: PriorityIconsView;
  onPriorityIcons: (icons: PriorityIconsView) => void;
}

/** Whether a key press lands on something with its own Enter: a button, a link or a summary. */
function focusesControl(target: HTMLElement | null): boolean {
  return target?.closest("button, a, summary") != null;
}

/** Rows rendered above and below the viewport, so a fast scroll shows no gap. */
const OVERSCAN = 8;

const NO_COMMENTS: Store["comments"] = new Map();

/** Avatars shown in a row at most; the rest are named in the row's tooltip. */
const ROW_AVATARS = 3;
/** The filter menus' "no filter" value: a label, priority or cycle can be any text, but not this. */
const ANY = "\u0000any";

function noteAnchor(element: Element | null): Anchor {
  if (element !== null) {
    const box = element.getBoundingClientRect();
    return { left: box.left, top: box.top, bottom: box.bottom };
  }
  const middle = window.innerHeight / 3;
  return { left: window.innerWidth / 2 - 105, top: middle, bottom: middle };
}

/**
 * The issue list (and status board), the start screen: grouped by status, filtered by label,
 * priority, cycle, project and title, virtualized. `J`/`K` or the arrows move, `Enter` opens,
 * `/` goes to the text filter and `Esc` clears it, then leaves it.
 */
export function IssueList({
  filters, setFilters,
  store,
  projectOrder,
  onOpen,
  onEditField,
  board,
  onBoardChange,
  onMoveStatus,
  onEditLabels,
  onEditAssignees,
  open,
  onClose,
  onEditIssue,
  onCreate,
  onToggleState,
  onAppearance, themeName,
  palette, onClosePalette, onOpenSources, onSignOut,
  onReopen,
  onDiscard,
  keysOff,
  reveal,
  empty,
  priorityIcons,
  onPriorityIcons,
}: Props) {
  const isBoard = board;
  const setBoardMode = useCallback(
    (next: boolean) => {
      if (next !== isBoard) onBoardChange(next);
    },
    [isBoard, onBoardChange],
  );

  const [focused, setFocused] = useState<string | null>(open);
  const [selection, setSelection] = useState<SelectionState>(NO_SELECTION);
  const [boardNote, setBoardNote] = useState<{ text: string; anchor: Anchor } | null>(null);
  // The focus follows the open issue, also one opened from a link, so going back lands on it.
  const [followed, setFollowed] = useState(open);
  if (open !== followed) {
    setFollowed(open);
    if (open !== null) setFocused(open);
  }
  const [revealKey, setRevealKey] = useState(reveal);
  if (reveal !== revealKey) {
    setRevealKey(reveal);
    if (reveal !== null) setFocused(reveal);
  }
  const covered = open !== null;
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  const boardRef = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);

  const focusView = useCallback(() => {
    (isBoard ? boardRef.current : scroller.current)?.focus();
  }, [isBoard]);

  // The list does not show comments or Actions: a change to them leaves it as it is.
  const { issues: issueMap, items, projects: projectMap } = store;
  const listed = useMemo(
    (): Store => ({ ...EMPTY_STORE, issues: issueMap, items, projects: projectMap, comments: NO_COMMENTS }),
    [issueMap, items, projectMap],
  );

  const projects = useMemo(
    () =>
      projectOrder.flatMap((id): Project[] => {
        const project = projectById(listed, id);
        return project === undefined ? [] : [project];
      }),
    [listed, projectOrder],
  );
  const effectiveProjectOrder = useMemo(
    () => scopedProjectOrder(projectOrder, filters.project),
    [projectOrder, filters.project],
  );
  const scopedProjects = useMemo(
    () =>
      filters.project !== null && filters.project !== NO_PROJECT
        ? projects.filter((p) => p.id === filters.project)
        : projects,
    [projects, filters.project],
  );
  const issues = useMemo(() => listIssues(listed, effectiveProjectOrder), [listed, effectiveProjectOrder]);
  const menus = useMemo(() => facets(issues, scopedProjects), [issues, scopedProjects]);
  const shown = useMemo(() => filterIssues(issues, filters), [issues, filters]);
  const ambiguous = useMemo(() => ambiguousRepos(issues), [issues]);
  const showProjectOrigin = projects.length > 1 && filters.project === null;
  const numberChars = useMemo(() => numberWidth(issues), [issues]);
  const rows = useMemo(() => buildRows(shown, scopedProjects), [shown, scopedProjects]);
  const columns = useMemo(() => (isBoard ? buildColumns(shown, scopedProjects) : []), [isBoard, shown, scopedProjects]);
  const offsets = useMemo(() => rowOffsets(rows.map(rowHeight)), [rows]);
  const active = focusIndex(rows, focused);
  const activeRow = rows[active];
  const activeKey = activeRow?.kind === "issue" ? activeRow.item.key : null;
  // Tracks the latest focused key synchronously across rapid Shift+J/K keystrokes before re-render.
  const latestFocus = useRef<string | null>(activeKey);
  useLayoutEffect(() => {
    latestFocus.current = activeKey;
  }, [activeKey]);
  const selectedKeys = useMemo(() => visibleSelection(selection.keys, rows), [selection.keys, rows]);
  const selectedSet = useMemo(() => new Set(selectedKeys), [selectedKeys]);
  const anySelectedOpen = useMemo(
    () => selectedKeys.some((k) => issueByKey(store, k)?.state === "Open"),
    [selectedKeys, store],
  );
  const now = useMemo(() => new Date(), []);
  const refusedNew = useCallback(
    (key: string) => {
      const issue = issueByKey(store, key);
      return issue !== undefined && isRefusedNew(issue);
    },
    [store],
  );

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const measure = () => setViewport(el.clientHeight);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [isBoard]);

  useEffect(() => {
    if (!keysOff && !covered) focusView();
  }, [focusView, keysOff, covered]);

  // Back from the new-issue form over the list: the keys return to the list or board.
  const wasOff = useRef(keysOff);
  useEffect(() => {
    if (wasOff.current && !keysOff && !covered) focusView();
    wasOff.current = keysOff;
  }, [keysOff, covered, focusView]);

  // Back from the detail: the keys return to the list or board, at the scroll it had.
  const wasCovered = useRef(covered);
  useEffect(() => {
    if (wasCovered.current && !covered) focusView();
    wasCovered.current = covered;
  }, [covered, focusView]);

  // Move cards directly to a board column via Main's optimistic write queue, guarding invalid drops.
  const moveCardsToColumn = useCallback(
    (keys: string[], column: BoardColumn, primaryKey: string | null, anchorEl: Element | null) => {
      if (primaryKey !== null) setFocused(primaryKey);
      const plan = planBoardMove(listed, keys, column, effectiveProjectOrder);
      if (plan.kind === "noop") {
        focusView();
        return;
      }
      if (plan.kind === "invalid") {
        setBoardNote({ text: plan.reason, anchor: noteAnchor(anchorEl) });
        focusView();
        return;
      }
      onMoveStatus(plan.updates, anchorEl, plan.skipped);
      focusView();
    },
    [listed, effectiveProjectOrder, onMoveStatus, focusView],
  );

  // The focused issue stays in view, with its group header when it is the group's first. Only a
  // focus change scrolls, or the user's own change moving the focused issue to another group:
  // new data alone must not pull the view back. Worked out while rendering, so the rows render
  // once, at the new scroll; the layout effect below moves the scroller there.
  const [revealed, setRevealed] = useState<{ key: string | null; group: string | null }>({ key: null, group: null });
  const activeGroup = activeRow?.kind === "issue" ? activeRow.group : null;
  if (viewport > 0 && (activeKey !== revealed.key || activeGroup !== revealed.group)) {
    const moved = activeGroup !== revealed.group && activeRow?.kind === "issue" && activeRow.item.write?.state === "Pending";
    setRevealed({ key: activeKey, group: activeGroup });
    if ((activeKey !== revealed.key || moved) && active >= 0) {
      const from = rows[active - 1]?.kind === "group" ? active - 1 : active;
      const top = revealScroll(offsets, from, active, scrollTop, viewport);
      if (top !== scrollTop) setScrollTop(top);
    }
  }
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && el.scrollTop !== scrollTop) el.scrollTop = scrollTop;
  }, [scrollTop]);

  // A new filter starts again from the top, on the first issue that passes it.
  const filter = useCallback((change: Partial<Filters>) => {
    setFilters((f) => ({ ...f, ...change }));
    setFocused(null);
    setSelection(clearSelection());
    if (scroller.current) scroller.current.scrollTop = 0;
    setScrollTop(0);
  }, [setFilters]);

  // Under an open issue, the detail has the keys.
  useHints("page", open === null ? [hint("search", "list.search")] : []);

  // Window listeners go in layout effects across the UI: a passive effect runs after paint, so a
  // key pressed as soon as the rows show would reach the listener of the render before.
  useLayoutEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (keysOff || palette) return;
      const target = e.target instanceof HTMLElement ? e.target : null;
      if (open !== null) {
        const action = detailAction(e, isTyping(target));
        if (action === null) return;
        // Enter and Delete are only taken on a new issue GitHub refused: elsewhere a focused
        // button, link or <summary> keeps its own Enter.
        const reopenOrDiscard = action === "reopen" || action === "discard";
        if (reopenOrDiscard && (focusesControl(target) || !refusedNew(open))) return;
        e.preventDefault();
        if (action === "back") {
          onClose();
          return;
        }
        if (action === "edit") {
          onEditIssue(open);
          return;
        }
        if (action === "create") {
          onCreate();
          return;
        }
        if (action === "toggle-state") {
          onToggleState([open], null);
          return;
        }
        if (reopenOrDiscard) {
          (action === "reopen" ? onReopen : onDiscard)(open, neighbour(rows, open));
          return;
        }
        if (action === "comment") {
          document.querySelector<HTMLTextAreaElement>(".issue-detail .comment-box .comment-input")?.focus();
          return;
        }
        if (action === "status" || action === "priority") {
          const role = action === "status" ? "Status" : "Priority";
          onEditField([open], role, document.querySelector(`.issue-detail [data-edit="${role}"]`));
          return;
        }
        if (action === "labels" || action === "assignees") {
          const selector =
            action === "labels" ? '.issue-detail [data-edit="Labels"]' : '.issue-detail [data-edit="Assignees"]';
          const handler = action === "labels" ? onEditLabels : onEditAssignees;
          handler([open], document.querySelector(selector));
          return;
        }
        const next = stepOpen(rows, open, action === "next" ? 1 : -1);
        if (next !== null) onOpen(next);
        return;
      }
      // A focused button or link keeps its own Enter and Space.
      if ((target instanceof HTMLButtonElement || target instanceof HTMLAnchorElement) && pressed(e, "list.open")) return;
      const field =
        target === search.current
          ? "search"
          : target instanceof HTMLInputElement ||
              target instanceof HTMLSelectElement ||
              target instanceof HTMLTextAreaElement ||
              target?.isContentEditable
            ? "control"
            : null;
      const action = listAction(e, field, filters.text, selectedKeys.length > 0, isBoard);
      if (action === null) return;
      e.preventDefault();
      const targetKeys = selectedKeys.length > 0 ? selectedKeys : activeKey !== null ? [activeKey] : [];
      const activeAnchor = isBoard
        ? activeKey !== null
          ? document.getElementById(boardCardId(activeKey))
          : null
        : document.getElementById(rowId(active));
      switch (action) {
        case "down":
        case "up": {
          const step: 1 | -1 = action === "down" ? 1 : -1;
          if (isBoard) {
            setFocused((prev) => moveBoardFocusVertical(columns, prev ?? activeKey, step));
          } else {
            // Functional update: two rapid presses before a re-render each step from the previous one.
            setFocused((prev) => {
              const current = rows[focusIndex(rows, prev)];
              const key = current?.kind === "issue" ? current.item.key : null;
              return moveFocus(rows, key, step);
            });
          }
          focusView();
          break;
        }
        case "left":
        case "right": {
          const step: 1 | -1 = action === "right" ? 1 : -1;
          setFocused((prev) => moveBoardFocusHorizontal(columns, prev ?? activeKey, step));
          focusView();
          break;
        }
        case "move-left":
        case "move-right": {
          const step: 1 | -1 = action === "move-right" ? 1 : -1;
          const targetCol = adjacentMoveTarget(columns, activeKey, step);
          if (targetCol !== null && targetKeys.length > 0) {
            moveCardsToColumn(targetKeys, targetCol, activeKey, activeAnchor);
          }
          break;
        }
        case "select-down":
        case "select-up": {
          const step: 1 | -1 = action === "select-down" ? 1 : -1;
          const currentKey = latestFocus.current ?? activeKey;
          const next = isBoard
            ? moveBoardFocusVertical(columns, currentKey, step)
            : moveFocus(rows, currentKey, step);
          if (next !== null) {
            latestFocus.current = next;
            setFocused(next);
            setSelection((prev) => extendSelection(prev, rows, currentKey, next));
          }
          focusView();
          break;
        }
        case "toggle-select": {
          const currentKey = latestFocus.current ?? activeKey;
          if (currentKey !== null) {
            latestFocus.current = currentKey;
            setFocused(currentKey);
            setSelection((prev) => toggleSelection(prev, currentKey));
          }
          focusView();
          break;
        }
        case "clear-selection":
          setSelection(clearSelection());
          focusView();
          break;
        case "open":
          if (activeRow?.kind !== "issue") break;
          if (isRefusedNew(activeRow.item.issue)) onReopen(activeRow.item.key, neighbour(rows, activeRow.item.key));
          else onOpen(activeRow.item.key);
          break;
        case "discard":
          if (activeKey !== null) onDiscard(activeKey, neighbour(rows, activeKey));
          break;
        case "edit":
          if (activeKey !== null) onEditIssue(activeKey);
          break;
        case "create":
          onCreate();
          break;
        case "toggle-state":
          if (targetKeys.length > 0) {
            if (activeKey !== null) setFocused(activeKey);
            onToggleState(targetKeys, activeAnchor);
          }
          break;
        case "status":
        case "priority":
          if (targetKeys.length > 0) {
            // The focus stays on this issue when the change moves it to another group.
            if (activeKey !== null) setFocused(activeKey);
            onEditField(
              targetKeys,
              action === "status" ? "Status" : "Priority",
              activeAnchor,
              effectiveProjectOrder,
            );
          }
          break;
        case "labels":
        case "assignees":
          if (targetKeys.length > 0) {
            if (activeKey !== null) setFocused(activeKey);
            const handler = action === "labels" ? onEditLabels : onEditAssignees;
            handler(targetKeys, activeAnchor);
          }
          break;
        case "search":
          search.current?.focus();
          search.current?.select();
          break;
        case "clear-search":
          filter({ text: "" });
          break;
        case "leave":
          focusView();
          break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    rows,
    columns,
    isBoard,
    activeKey,
    active,
    selectedKeys,
    filters.text,
    effectiveProjectOrder,
    onOpen,
    onEditField,
    onEditLabels,
    onEditAssignees,
    filter,
    open,
    onClose,
    onEditIssue,
    onCreate,
    onToggleState,
    onReopen,
    onDiscard,
    activeRow,
    refusedNew,
    keysOff,
    palette,
    focusView,
    moveCardsToColumn,
  ]);

  const { start, end } = visibleRange(offsets, scrollTop, viewport, OVERSCAN);
  const rendered: { row: Row; index: number }[] = [];
  for (let index = start; index < end; index++) {
    const row = rows[index];
    if (row) rendered.push({ row, index });
  }

  const key = open ?? activeKey;
  const issue = key ? issueByKey(store, key) : undefined;
  const targets = (target: ActionTarget) => target.kind === "bulk" ? selectedKeys : [target.key];
  const step = (by: 1 | -1) => {
    if (open === null) setFocused(isBoard ? moveBoardFocusVertical(columns, activeKey, by) : moveFocus(rows, activeKey, by));
    else {
      const next = stepOpen(rows, open, by);
      if (next) onOpen(next);
    }
  };
  const openKeys = !palette ? [] : selectedKeys.filter((id) => issueByKey(store, id)?.state === "Open");
  const closedKeys = !palette ? [] : selectedKeys.filter((id) => issueByKey(store, id)?.state === "Closed");

  return (
    <>
    {palette && <CommandPalette
      open
      onClose={onClosePalette}
      context={{
        screen: covered ? "detail" : board ? "board" : "list",
        activeIssueKey: key,
        activeIssueState: issue?.state === "Closed" ? "CLOSED" : "OPEN",
        activeIssueRefused: issue && isRefusedNew(issue),
        selectedCount: covered ? 0 : selectedKeys.length,
        visibleIssueCount: shown.length,
        hasProjects: projects.length > 0,
        hasActiveFilters: filters.project !== null || filters.text !== "" || filters.priority !== null || filters.cycle !== null || filters.label !== null,
        priorityIcons, themeName,
      }}
      actions={{
        onCreateIssue: onCreate,
        onOpenIssue: onOpen,
        onEditIssue,
        onToggleIssueState: (id) => onToggleState([id], null),
        onCommentIssue: (id) => {
          if (!covered) onOpen(id);
          requestAnimationFrame(() => document.querySelector<HTMLTextAreaElement>(".issue-detail .comment-input")?.focus());
        },
        onReopenRefusedIssue: (id) => onReopen(id, neighbour(rows, id)),
        onDiscardRefusedIssue: (id) => onDiscard(id, neighbour(rows, id)),
        onChangeStatus: (target) => onEditField(targets(target), "Status", null, effectiveProjectOrder),
        onChangePriority: (target) => onEditField(targets(target), "Priority", null, effectiveProjectOrder),
        onChangeLabels: (target) => onEditLabels(targets(target), null),
        onChangeAssignees: (target) => onEditAssignees(targets(target), null),
        onToggleSelectIssue: (id) => setSelection((prev) => toggleSelection(prev, id)),
        onSelectAllIssues: () => {
          const keys = new Set(shown.map((item) => item.key));
          setSelection({ keys, anchor: activeKey, rangeBase: keys });
        },
        onClearSelection: () => setSelection(clearSelection()),
        onBulkCloseIssues: openKeys.length ? () => onToggleState(openKeys, null) : undefined,
        onBulkReopenIssues: closedKeys.length ? () => onToggleState(closedKeys, null) : undefined,
        onFocusSearch: () => search.current?.focus(),
        onFocusFilter: (field) => {
          search.current?.closest(".filters")?.querySelector<HTMLSelectElement>(`[aria-label="Filter by ${field}"]`)?.focus();
        },
        onMoveCard: (by) => {
          const column = adjacentMoveTarget(columns, activeKey, by);
          if (column && activeKey) moveCardsToColumn(selectedKeys.length ? selectedKeys : [activeKey], column, activeKey, null);
        },
        onClearFilters: () => filter(NO_FILTERS),
        onGoToIssues: () => { onClose(); onBoardChange(false); },
        onGoToBoard: () => { onClose(); onBoardChange(true); },
        onGoToSources: onOpenSources,
        onSyncNow: () => void syncNow.run(),
        onBackToList: onClose,
        onNextIssue: () => step(1),
        onPreviousIssue: () => step(-1),
        onSetPriorityIcons: onPriorityIcons,
        onChangeTheme: onAppearance,
        onOpenAppearance: onAppearance,
        onSignOut,
      }}
    />}
    {/* Covered, not unmounted: `visibility: hidden` keeps the scroll and the row heights, and takes
    // the list out of the focus order and the accessibility tree. */}
    <section
      className={`issue-list${covered ? " covered" : ""}${selectedKeys.length > 0 ? " selecting" : ""}`}
      aria-label="Issue list"
    >
      <div className="filters">
        <span className="search filter-text">
          <input
            ref={search}
            className="field"
            type="search"
            placeholder="Filter by title"
            aria-label="Filter by title"
            aria-keyshortcuts={ariaKeys("list.search")}
            value={filters.text}
            onChange={(e) => filter({ text: e.target.value })}
          />
        </span>
        <select
          className="field filter-menu"
          aria-label="Filter by label"
          value={filters.label ?? ANY}
          onChange={(e) => filter({ label: e.target.value === ANY ? null : e.target.value })}
        >
          <option value={ANY}>Any label</option>
          {menus.labels.map((l) => (
            <option key={l} value={l}>
              {l}
            </option>
          ))}
        </select>
        <select
          className="field filter-menu"
          aria-label="Filter by priority"
          value={filters.priority ?? ANY}
          onChange={(e) => filter({ priority: e.target.value === ANY ? null : e.target.value })}
        >
          <option value={ANY}>Any priority</option>
          <option value={NO_PRIORITY}>No priority</option>
          {menus.priorities.map((p) => (
            <option key={p} value={p}>
              {p}
            </option>
          ))}
        </select>
        <select
          className="field filter-menu"
          aria-label="Filter by cycle"
          value={filters.cycle ?? ANY}
          onChange={(e) => filter({ cycle: e.target.value === ANY ? null : e.target.value })}
        >
          <option value={ANY}>Any cycle</option>
          <option value={NO_CYCLE}>No cycle</option>
          {menus.cycles.map((c) => (
            <option key={c} value={c}>
              {c}
            </option>
          ))}
        </select>
        {projects.length > 0 && (
          <select
            className="field filter-menu"
            aria-label="Filter by project"
            value={filters.project ?? ANY}
            onChange={(e) => filter({ project: e.target.value === ANY ? null : e.target.value })}
          >
            <option value={ANY}>All projects</option>
            <option value={NO_PROJECT}>No project</option>
            {projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.title || p.id}
              </option>
            ))}
          </select>
        )}
        <DisplayMenu priorityIcons={priorityIcons} onPriorityIcons={onPriorityIcons} />
        <div className="view-switch" role="group" aria-label="View">
          <button
            type="button"
            className={`view-switch-btn${!isBoard ? " active" : ""}`}
            aria-pressed={!isBoard}
            onClick={() => setBoardMode(false)}
          >
            <svg
              className="view-switch-icon"
              width="14"
              height="14"
              viewBox="0 0 16 16"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinecap="round"
              aria-hidden="true"
            >
              <path d="M2.5 4h11M2.5 8h11M2.5 12h11" />
            </svg>
            List
          </button>
          <button
            type="button"
            className={`view-switch-btn${isBoard ? " active" : ""}`}
            aria-pressed={isBoard}
            onClick={() => setBoardMode(true)}
          >
            <svg
              className="view-switch-icon"
              width="14"
              height="14"
              viewBox="0 0 16 16"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <rect x="2" y="2.5" width="3.5" height="11" rx="1" />
              <rect x="6.5" y="2.5" width="3.5" height="7.5" rx="1" />
              <rect x="11" y="2.5" width="3" height="9.5" rx="1" />
            </svg>
            Board
          </button>
        </div>
        <span className="secondary filter-count">
          {shown.length === issues.length ? `${issues.length}` : `${shown.length} of ${issues.length}`}
        </span>
      </div>

      {selectedKeys.length > 0 && (
        <div className="selection-bar" role="toolbar" aria-label="Bulk actions">
          <span className="selection-count mono">{selectedKeys.length} selected</span>
          <div className="selection-actions">
            <Tooltip label="Status" keys={chips("list.status")}>
              {(trigger) => (
                <button
                  type="button"
                  className="button tertiary selection-action"
                  aria-keyshortcuts={ariaKeys("list.status")}
                  onClick={(e) => onEditField(selectedKeys, "Status", e.currentTarget, effectiveProjectOrder)}
                  {...trigger}
                >
                  Status
                </button>
              )}
            </Tooltip>
            <Tooltip label="Priority" keys={chips("list.priority")}>
              {(trigger) => (
                <button
                  type="button"
                  className="button tertiary selection-action"
                  aria-keyshortcuts={ariaKeys("list.priority")}
                  onClick={(e) => onEditField(selectedKeys, "Priority", e.currentTarget, effectiveProjectOrder)}
                  {...trigger}
                >
                  Priority
                </button>
              )}
            </Tooltip>
            <Tooltip label="Labels" keys={chips("list.labels")}>
              {(trigger) => (
                <button
                  type="button"
                  className="button tertiary selection-action"
                  aria-keyshortcuts={ariaKeys("list.labels")}
                  onClick={(e) => onEditLabels(selectedKeys, e.currentTarget)}
                  {...trigger}
                >
                  Labels
                </button>
              )}
            </Tooltip>
            <Tooltip label="Assignees" keys={chips("list.assignees")}>
              {(trigger) => (
                <button
                  type="button"
                  className="button tertiary selection-action"
                  aria-keyshortcuts={ariaKeys("list.assignees")}
                  onClick={(e) => onEditAssignees(selectedKeys, e.currentTarget)}
                  {...trigger}
                >
                  Assignees
                </button>
              )}
            </Tooltip>
            <Tooltip label={anySelectedOpen ? "Close" : "Reopen"} keys={chips("list.toggleState")}>
              {(trigger) => (
                <button
                  type="button"
                  className="button tertiary selection-action"
                  aria-keyshortcuts={ariaKeys("list.toggleState")}
                  onClick={(e) => onToggleState(selectedKeys, e.currentTarget)}
                  {...trigger}
                >
                  {anySelectedOpen ? "Close" : "Reopen"}
                </button>
              )}
            </Tooltip>
          </div>
          <span className="spacer" />
          <Tooltip label="Clear" keys={chips("list.clearSelection")}>
            {(trigger) => (
              <button
                type="button"
                className="button tertiary selection-action"
                aria-keyshortcuts={ariaKeys("list.clearSelection")}
                onClick={() => {
                  setSelection(clearSelection());
                  focusView();
                }}
                {...trigger}
              >
                Clear
              </button>
            )}
          </Tooltip>
        </div>
      )}

      {isBoard ? (
        <IssueBoard
          boardRef={boardRef}
          store={listed}
          columns={columns}
          effectiveProjectOrder={effectiveProjectOrder}
          activeKey={activeKey}
          selectedKeys={selectedKeys}
          selectedSet={selectedSet}
          ambiguous={ambiguous}
          showProjectOrigin={showProjectOrigin}
          hasAnyIssues={issues.length > 0}
          hasShownIssues={shown.length > 0}
          empty={empty}
          now={now}
          priorityIcons={priorityIcons}
          onFocus={(key) => {
            setFocused(key);
            boardRef.current?.focus();
          }}
          onToggle={(key, shift) => {
            setFocused(key);
            setSelection((prev) =>
              shift ? extendSelection(prev, rows, activeKey, key) : toggleSelection(prev, key),
            );
            boardRef.current?.focus();
          }}
          onRangeSelect={(key) => {
            setFocused(key);
            setSelection((prev) => extendSelection(prev, rows, activeKey, key));
            boardRef.current?.focus();
          }}
          onOpen={onOpen}
          onDropColumn={moveCardsToColumn}
        />
      ) : (
        <div
          ref={scroller}
          className="issue-scroller"
          role="listbox"
          aria-label="Issues"
          aria-multiselectable={selectedKeys.length > 0}
          tabIndex={0}
          aria-activedescendant={active >= 0 ? rowId(active) : undefined}
          onScroll={(e: UIEvent<HTMLDivElement>) => setScrollTop(e.currentTarget.scrollTop)}
        >
          {rows.length === 0 &&
            (issues.length === 0 ? (
              empty
            ) : (
              <EmptyState title="No matches" text="No issues match the filters." />
            ))}
          <div
            className="issue-rows"
            style={{ height: offsets[rows.length] ?? 0, ["--number-width" as string]: `${numberChars}ch` }}
          >
            {rendered.map(({ row, index }) =>
              row.kind === "group" ? (
                // Hidden from screen readers: each option says its group (see `Row`).
                <div key={`g:${row.name}`} className="group-row" aria-hidden="true" style={{ top: offsets[index] }}>
                  <StatusIcon tone={row.tone} />
                  <span className="group-name">{row.name}</span>
                  <span className="group-count">{row.count}</span>
                </div>
              ) : (
                <IssueRow
                  key={row.item.key}
                  id={rowId(index)}
                  item={row.item}
                  group={row.group}
                  position={row.position}
                  total={shown.length}
                  top={offsets[index] ?? 0}
                  active={index === active}
                  checked={selectedSet.has(row.item.key)}
                  selecting={selectedKeys.length > 0}
                  disambiguateRepo={ambiguous.has(row.item.issue.repo)}
                  showProjectOrigin={showProjectOrigin}
                  date={shortDate(row.item.issue.updated_at, now)}
                  priorityIcons={priorityIcons}
                  onFocus={() => {
                    setFocused(row.item.key);
                    scroller.current?.focus();
                  }}
                  onToggle={(shift) => {
                    setFocused(row.item.key);
                    setSelection((prev) =>
                      shift
                        ? extendSelection(prev, rows, activeKey, row.item.key)
                        : toggleSelection(prev, row.item.key),
                    );
                    scroller.current?.focus();
                  }}
                  onRangeSelect={() => {
                    setFocused(row.item.key);
                    setSelection((prev) => extendSelection(prev, rows, activeKey, row.item.key));
                    scroller.current?.focus();
                  }}
                  onOpen={() => onOpen(row.item.key)}
                />
              ),
            )}
          </div>
        </div>
      )}
      {boardNote !== null && (
        <FieldNote text={boardNote.text} anchor={boardNote.anchor} onClose={() => setBoardNote(null)} />
      )}
    </section>
    </>
  );
}

function rowId(index: number): string {
  return `issue-row-${index}`;
}

interface RowProps {
  id: string;
  item: ListIssue;
  group: string;
  position: number;
  total: number;
  top: number;
  active: boolean;
  checked: boolean;
  selecting: boolean;
  disambiguateRepo: boolean;
  showProjectOrigin: boolean;
  date: string;
  priorityIcons: PriorityIconsView;
  onFocus: () => void;
  onToggle: (shift: boolean) => void;
  onRangeSelect: () => void;
  onOpen: () => void;
}

function IssueRow({
  id,
  item,
  group,
  position,
  total,
  top,
  active,
  checked,
  selecting,
  disambiguateRepo,
  showProjectOrigin,
  date,
  priorityIcons,
  onFocus,
  onToggle,
  onRangeSelect,
  onOpen,
}: RowProps) {
  const { issue, priority } = item;
  const assignees = issue.assignees.map((a) => a.login).join(", ");
  const note = writeNote(item.write);
  return (
    <div
      id={id}
      className={`issue-row${active ? " active" : ""}${checked ? " checked" : ""}`}
      role="option"
      aria-selected={selecting ? checked : active}
      aria-label={`${item.key} ${issue.title}`}
      aria-description={note === null ? group : `${group}. ${note.text}`}
      aria-posinset={position}
      aria-setsize={total}
      data-key={item.key}
      data-checked={checked ? "true" : undefined}
      style={{ top }}
      onMouseDown={(e) => {
        if (e.shiftKey) e.preventDefault();
      }}
      onClick={(e) => {
        if (e.target instanceof Element && e.target.closest(".row-check")) {
          onToggle(e.shiftKey);
        } else if (e.shiftKey) {
          e.preventDefault();
          onRangeSelect();
        } else {
          onFocus();
        }
      }}
      onDoubleClick={(e) => {
        if (!(e.target instanceof Element && e.target.closest(".row-check"))) onOpen();
      }}
    >
      <span
        className={`row-check checkbox${checked ? " checked" : ""}`}
        aria-hidden="true"
      />
      <Tooltip label={priority ?? "No priority"}>
        {(trigger) => (
          <span
            className="priority-marker"
            aria-label={priority ?? "No priority"}
            {...trigger}
          >
            <PriorityIcon level={item.level} style={priorityIcons} />
          </span>
        )}
      </Tooltip>
      <Tooltip label={item.key}>
        {(trigger) => (
          <span className="issue-number" {...trigger}>
            {numberLabel(issue, disambiguateRepo)}
          </span>
        )}
      </Tooltip>
      <Tooltip label={issue.title} truncated>
        {(trigger) => (
          <span className="issue-title" {...trigger}>{issue.title}</span>
        )}
      </Tooltip>
      {showProjectOrigin && item.projectTitle !== null && (
        <Tooltip label={`Project: ${item.projectTitle}`}>
          {(trigger) => (
            <span className="origin-project" {...trigger}>
              {item.projectTitle}
            </span>
          )}
        </Tooltip>
      )}
      {note !== null && <Tooltip label={note.text}>
        {(trigger) => (
          <span className={`write-mark ${note.kind}`} aria-hidden="true" {...trigger} />
        )}
      </Tooltip>}
      <span className="issue-date">{date}</span>
      {issue.assignees.length > 0 && (
        <Tooltip label={assignees}>
          {(trigger) => (
            <span className="row-assignees" aria-label={`Assigned to ${assignees}`} {...trigger}>
              {issue.assignees.slice(0, ROW_AVATARS).map((a) => (
                <Avatar key={a.login} assignee={a} size={14} />
              ))}
            </span>
          )}
        </Tooltip>
      )}
    </div>
  );
}
