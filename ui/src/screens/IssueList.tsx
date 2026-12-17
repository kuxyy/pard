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
  linkedPrsByIssue,
  listAction,
  moveFocus,
  neighbour,
  NO_CYCLE,
  NO_FILTERS,
  NO_PRIORITY,
  NO_PROJECT,
  numberLabel,
  numberWidth,
  rowHeight,
  rowLabels,
  scopedProjectOrder,
  shortDate,
  type Filters,
  type LinkedPr,
  type ListIssue,
  type Row,
  type StatusTone,
} from "./issue-list.ts";
import { scopedIssues, type Scope } from "./scope.ts";
import { revealScroll, rowOffsets, visibleRange } from "./virtual-window.ts";
import { detailAction, stepOpen } from "./issue-detail.ts";
import { isTyping } from "../shortcuts/go.ts";
import { Select } from "./Select.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { DisplayMenu } from "./DisplayMenu.tsx";
import { Avatar } from "./Avatar.tsx";
import { FieldMenu, FieldNote, fieldMarker, noteAnchor, type Anchor } from "./FieldMenu.tsx";
import type { MembershipTarget } from "./MembershipMenu.tsx";
import { cannotWrite } from "./issue-edit.ts";
import { ContextMenu, type ContextMenuRequest } from "./ContextMenu.tsx";
import { issueMenu } from "./issue-menu.ts";
import { menuAt } from "./context-menu.ts";
import { commands } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { StatusIcon } from "../icons/StatusIcon.tsx";
import { ChevronIcon, PlusIcon, PrStateIcon, ProjectCubeIcon } from "../icons/GitHubIcons.tsx";
import { labelColor } from "./issue-detail.ts";
import {
  bulkEditPlan,
  writeNote,
  type BulkEditTarget,
  type FieldChoice,
  type FieldRole,
  type ResolvedBulkChange,
} from "./field-edit.ts";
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
import { PrStateChip } from "./PrStateChip.tsx";
import { summarizePrState } from "./pr-state.ts";
import { Tooltip } from "./Tooltip.tsx";
import { SelectionHint, type SelectionLine } from "./SelectionHint.tsx";
import { usePresence } from "./use-presence.ts";
import "./IssueBoard.css";
import "./IssueList.css";
import { useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { ariaKeys, chips, pressed } from "../shortcuts/registry.ts";

interface Props {
  filters: Filters;
  setFilters: React.Dispatch<React.SetStateAction<Filters>>;
  store: Store;
  /** The chosen Projects in source order: an issue in several takes the first one's status. */
  projectOrder: readonly string[];
  /** The chosen Projects as the palette names them, and opening one (or All issues) from it. */
  scopes: readonly { id: string; title: string }[];
  onOpenScope: (scope: Scope) => void;
  /** `Enter` (or a double click) on an issue, with its key `owner/name#12`; also `J`/`K` in the detail. */
  onOpen: (key: string) => void;
  /** Opens a pull request from its state chip, on its checks when `checks`. */
  onOpenPr?: (key: string, checks: boolean) => void;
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
  /** An option picked in a row's context menu: the same write as from the `S` or `P` menu. */
  onSetField: (target: BulkEditTarget, choice: FieldChoice, anchor: Element | null) => void;
  /**
   * The Project's GitHub view on screen, or `null` for its issues: it narrows the list, decides
   * between list and board, and names what pard does not apply of it.
   */
  view?: { matches: (issue: ListIssue) => boolean; note: string | null } | null;
  /** The Project's Overview covers the list: it keeps the palette and `C`, no other key. */
  overview?: boolean;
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
  /** The labels or assignees menu, for a checked row's hint to draw beside itself. */
  renderMembership: (props: { target: MembershipTarget; onClose: () => void; onPicked: () => void }) => ReactNode;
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
  onOpenPalette: () => void;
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
/** Label pills shown in a row at most; a `+N` pill names the rest in its tooltip. */
const ROW_LABELS = 3;
const NO_COLLAPSED: ReadonlySet<string> = new Set();
const NO_PRS: readonly LinkedPr[] = [];
/** The filter menus' "no filter" value: a label, priority or cycle can be any text, but not this. */
const ANY = "\u0000any";
/** The height kept under the last row or card while the selection pill floats over them. */
const PILL_ROOM = 56;

/**
 * The issue list (and status board), the start screen: grouped by status, filtered by label,
 * priority, cycle, project and title, virtualized. `J`/`K` or the arrows move, `Enter` opens,
 * `/` goes to the text filter and `Esc` clears it, then leaves it.
 */
export function IssueList({
  filters, setFilters,
  store,
  projectOrder,
  scopes,
  onOpenScope,
  onOpen,
  onOpenPr,
  onEditField,
  onSetField,
  view = null,
  overview = false,
  board,
  onBoardChange,
  onMoveStatus,
  onEditLabels,
  onEditAssignees,
  renderMembership,
  open,
  onClose,
  onEditIssue,
  onCreate,
  onToggleState,
  onAppearance, themeName,
  palette, onOpenPalette, onClosePalette, onOpenSources, onSignOut,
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
  const [note, setNote] = useState<{ text: string; anchor: Anchor } | null>(null);
  const [menu, setMenu] = useState<ContextMenuRequest | null>(null);
  // Status groups folded in the list; all open at first.
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(NO_COLLAPSED);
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
  const covered = open !== null || overview;
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  const boardRef = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);

  const focusView = useCallback(() => {
    (isBoard ? boardRef.current : scroller.current)?.focus();
  }, [isBoard]);
  // The list takes the keys back on its own, but not from a Project's tab row: the arrows there
  // go on moving between tabs.
  const settleFocus = useCallback(() => {
    if (!document.activeElement?.closest(".project-tabs")) focusView();
  }, [focusView]);

  // The list does not show comments or Actions: a change to them leaves it as it is. Pull
  // requests only feed the rows' PR badges, below, never the rows themselves.
  const { issues: issueMap, items, projects: projectMap, workflowProject } = store;
  const listed = useMemo(
    (): Store => ({
      ...EMPTY_STORE,
      issues: issueMap,
      items,
      projects: projectMap,
      comments: NO_COMMENTS,
      workflowProject,
    }),
    [issueMap, items, projectMap, workflowProject],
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
  const inProject = useMemo(() => scopedIssues(listed, effectiveProjectOrder), [listed, effectiveProjectOrder]);
  const issues = useMemo(() => (view === null ? inProject : inProject.filter(view.matches)), [inProject, view]);
  // Inside a Project of several repositories, one filter per repository (ADR-0011 decision 9).
  const linkedRepos = workflowProject === undefined ? undefined : projectById(listed, workflowProject)?.repositories;
  const repoOptions = linkedRepos !== undefined && linkedRepos.length > 1 ? linkedRepos : null;
  const menus = useMemo(() => facets(issues, scopedProjects), [issues, scopedProjects]);
  const shown = useMemo(() => filterIssues(issues, filters), [issues, filters]);
  const ambiguous = useMemo(() => ambiguousRepos(issues), [issues]);
  const showProjectOrigin = workflowProject === undefined && projects.length > 1 && filters.project === null;
  const numberChars = useMemo(() => numberWidth(issues), [issues]);
  const rows = useMemo(() => buildRows(shown, scopedProjects, collapsed), [shown, scopedProjects, collapsed]);
  const linkedPrs = useMemo(() => linkedPrsByIssue(store.pullRequests), [store.pullRequests]);
  const toggleGroup = useCallback((name: string) => {
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (!next.delete(name)) next.add(name);
      return next;
    });
  }, []);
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
  const pillRoom = selectedKeys.length > 0 ? PILL_ROOM : 0;
  const anySelectedOpen = useMemo(
    () => selectedKeys.some((k) => issueByKey(store, k)?.state === "Open"),
    [selectedKeys, store],
  );
  // What acts on the selection, in the hint of a checked row or card: the same menus and writes
  // as the keys.
  const fieldLine = (role: FieldRole, shortcut: "list.status" | "list.priority"): SelectionLine => ({
    label: role,
    shortcut,
    run: (row) => onEditField(selectedKeys, role, row, effectiveProjectOrder),
    menu: (row) => {
      const plan = bulkEditPlan(store, selectedKeys, role, effectiveProjectOrder);
      if (plan.kind === "note") return null;
      return ({ anchor, onClose, onDone }) => (
        <FieldMenu
          target={plan.target}
          anchor={anchor}
          priorityIcons={priorityIcons}
          onClose={onClose}
          onPick={(choice) => {
            onDone();
            onSetField(plan.target, choice, row);
          }}
        />
      );
    },
  });
  const membershipLine = (
    field: MembershipTarget["field"],
    label: string,
    shortcut: "list.labels" | "list.assignees",
    edit: Props["onEditLabels"],
  ): SelectionLine => ({
    label,
    shortcut,
    run: (row) => edit(selectedKeys, row),
    menu: () => {
      const issues = selectedKeys.flatMap((k) => issueByKey(store, k) ?? []);
      if (issues.length === 0 || issues.some((issue) => cannotWrite(issue) !== null)) return null;
      return ({ anchor, onClose, onDone }) =>
        renderMembership({ target: { field, issues, anchor }, onClose, onPicked: onDone });
    },
  });
  const selectionLines: readonly SelectionLine[] = [
    fieldLine("Status", "list.status"),
    fieldLine("Priority", "list.priority"),
    membershipLine("labels", "Labels", "list.labels", onEditLabels),
    membershipLine("assignees", "Assignees", "list.assignees", onEditAssignees),
    {
      label: anySelectedOpen ? "Close" : "Reopen",
      shortcut: "list.toggleState",
      run: (row) => onToggleState(selectedKeys, row),
    },
  ];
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
    if (!keysOff && !covered) settleFocus();
  }, [settleFocus, keysOff, covered]);

  // Back from the new-issue form over the list: the keys return to the list or board.
  const wasOff = useRef(keysOff);
  useEffect(() => {
    if (wasOff.current && !keysOff && !covered) focusView();
    wasOff.current = keysOff;
  }, [keysOff, covered, focusView]);

  // Back from the detail: the keys return to the list or board, at the scroll it had.
  const wasCovered = useRef(covered);
  useEffect(() => {
    if (wasCovered.current && !covered) settleFocus();
    wasCovered.current = covered;
  }, [covered, settleFocus]);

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
        setNote({ text: plan.reason, anchor: noteAnchor(anchorEl) });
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
  const [revealed, setRevealed] = useState<{ key: string | null; group: string | null; room: number }>({
    key: null,
    group: null,
    room: 0,
  });
  const activeGroup = activeRow?.kind === "issue" ? activeRow.group : null;
  if (viewport > 0 && (activeKey !== revealed.key || activeGroup !== revealed.group || pillRoom !== revealed.room)) {
    const moved = activeGroup !== revealed.group && activeRow?.kind === "issue" && activeRow.item.write?.state === "Pending";
    setRevealed({ key: activeKey, group: activeGroup, room: pillRoom });
    if ((activeKey !== revealed.key || moved || pillRoom > revealed.room) && active >= 0) {
      const from = rows[active - 1]?.kind === "group" ? active - 1 : active;
      const top = revealScroll(offsets, from, active, scrollTop, viewport - pillRoom);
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

  // The context menu of the row `key`, at the pointer, or under the row when a key opened it.
  // It acts on the selection, as S and P do; a right click outside the selection, on that row.
  const openMenu = useCallback(
    (key: string, pointer: { x: number; y: number } | null) => {
      const keys = selectedKeys.length > 0 && (pointer === null || selectedSet.has(key)) ? selectedKeys : [key];
      const index = rows.findIndex((row) => row.kind === "issue" && row.item.key === key);
      const element = document.getElementById(isBoard ? boardCardId(key) : rowId(index));
      const view = { width: window.innerWidth, height: window.innerHeight };
      const failed = (e: unknown) => setNote({ text: problemText(e), anchor: noteAnchor(element) });
      setFocused(key);
      setMenu({
        label: keys.length === 1 ? keys[0] ?? key : `${keys.length} issues`,
        ...menuAt(pointer, element?.getBoundingClientRect(), view),
        entries: issueMenu(store, keys, effectiveProjectOrder, {
          marker: (choice) => fieldMarker(choice, priorityIcons),
          setField: (target, choice) => onSetField(target, choice, element),
          explain: (role) => onEditField(keys, role, element, effectiveProjectOrder),
          openOnGithub: (urls) => urls.forEach((url) => void commands.openOnGithub(url).catch(failed)),
          copy: (text) => void commands.copyText(text).catch(failed),
        }),
      });
    },
    [selectedKeys, selectedSet, rows, isBoard, store, effectiveProjectOrder, priorityIcons, onSetField, onEditField],
  );
  const closeMenu = useCallback(() => {
    setMenu(null);
    focusView();
  }, [focusView]);

  // Under an open issue, the detail has the keys.
  useHints("page", covered ? [] : [hint("search", "list.search")]);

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
      if (overview) {
        if (!isTyping(target) && pressed(e, "list.create")) {
          e.preventDefault();
          onCreate();
        }
        return;
      }
      // A focused button or link keeps its own Enter and Space.
      if ((target instanceof HTMLButtonElement || target instanceof HTMLAnchorElement) && pressed(e, "list.open")) return;
      const field = target === search.current ? "search" : isTyping(target) ? "control" : null;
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
        case "menu":
          if (activeKey !== null) openMenu(activeKey, null);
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
    openMenu,
    open,
    onClose,
    overview,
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

  const key = open ?? (overview ? null : activeKey);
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
    <CommandPalette
      open={palette}
      onClose={onClosePalette}
      context={{
        screen: open !== null ? "detail" : overview ? "overview" : board ? "board" : "list",
        activeIssueKey: key,
        activeIssueState: issue?.state === "Closed" ? "CLOSED" : "OPEN",
        activeIssueRefused: issue && isRefusedNew(issue),
        selectedCount: covered ? 0 : selectedKeys.length,
        visibleIssueCount: overview ? 0 : shown.length,
        hasProjects: workflowProject === undefined && projects.length > 0,
        hasRepositories: repoOptions !== null,
        projects: scopes,
        hasActiveFilters: filters.project !== null || filters.text !== "" || filters.priority !== null || filters.cycle !== null || filters.label !== null || filters.repo !== null,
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
          search.current?.closest(".filters")?.querySelector<HTMLElement>(`[aria-label="Filter by ${field}"]`)?.focus();
        },
        onMoveCard: (by) => {
          const column = adjacentMoveTarget(columns, activeKey, by);
          if (column && activeKey) moveCardsToColumn(selectedKeys.length ? selectedKeys : [activeKey], column, activeKey, null);
        },
        onClearFilters: () => filter(NO_FILTERS),
        onOpenScope,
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
    />
    {/* Covered, not unmounted: `visibility: hidden` keeps the scroll and the row heights, and takes
    // the list out of the focus order and the accessibility tree. */}
    <section
      className={`issue-list${covered ? " covered" : ""}${selectedKeys.length > 0 ? " selecting" : ""}`}
      aria-label="Issue list"
      style={{ ["--pill-room" as string]: `${PILL_ROOM}px` }}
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
        <Select
          className="field filter-menu"
          aria-label="Filter by label"
          value={filters.label ?? ANY}
          onChange={(value) => filter({ label: value === ANY ? null : value })}
          options={[{ value: ANY, label: "Any label" }, ...menus.labels.map((l) => ({ value: l, label: l }))]}
        />
        <Select
          className="field filter-menu"
          aria-label="Filter by priority"
          value={filters.priority ?? ANY}
          onChange={(value) => filter({ priority: value === ANY ? null : value })}
          options={[
            { value: ANY, label: "Any priority" },
            { value: NO_PRIORITY, label: "No priority" },
            ...menus.priorities.map((p) => ({ value: p, label: p })),
          ]}
        />
        <Select
          className="field filter-menu"
          aria-label="Filter by cycle"
          value={filters.cycle ?? ANY}
          onChange={(value) => filter({ cycle: value === ANY ? null : value })}
          options={[
            { value: ANY, label: "Any cycle" },
            { value: NO_CYCLE, label: "No cycle" },
            ...menus.cycles.map((c) => ({ value: c, label: c })),
          ]}
        />
        {repoOptions !== null && (
          <Select
            className="field filter-menu"
            aria-label="Filter by repository"
            value={filters.repo ?? ANY}
            onChange={(value) => filter({ repo: value === ANY ? null : value })}
            options={[{ value: ANY, label: "All repositories" }, ...repoOptions.map((r) => ({ value: r, label: r }))]}
          />
        )}
        {workflowProject === undefined && projects.length > 0 && (
          <Select
            className="field filter-menu"
            aria-label="Filter by project"
            value={filters.project ?? ANY}
            onChange={(value) => filter({ project: value === ANY ? null : value })}
            options={[
              { value: ANY, label: "All projects" },
              { value: NO_PROJECT, label: "No project" },
              ...projects.map((p) => ({ value: p.id, label: p.title || p.id })),
            ]}
          />
        )}
        <DisplayMenu priorityIcons={priorityIcons} onPriorityIcons={onPriorityIcons} />
        {view === null && (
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
        )}
        <span className="secondary filter-count">
          {shown.length === issues.length ? `${issues.length}` : `${shown.length} of ${issues.length}`}
        </span>
      </div>

      {view !== null && view.note !== null && (
        <p className="view-note" role="note">
          {view.note}
        </p>
      )}

      <div className="issue-view">
        {isBoard ? (
          <IssueBoard
            boardRef={boardRef}
            selectionLines={selectionLines}
            store={listed}
            columns={columns}
            effectiveProjectOrder={effectiveProjectOrder}
            activeKey={activeKey}
            selectedKeys={selectedKeys}
            selectedSet={selectedSet}
            ambiguous={ambiguous}
            showProjectOrigin={showProjectOrigin}
            hasAnyIssues={inProject.length > 0}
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
            linkedPrs={linkedPrs}
            onOpenPr={onOpenPr}
            onMenu={(key, pointer) => {
              boardRef.current?.focus();
              openMenu(key, pointer);
            }}
            onDropColumn={moveCardsToColumn}
            bottomRoom={pillRoom}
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
              (inProject.length === 0 ? (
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
                  <GroupRow
                    key={`g:${row.name}`}
                    name={row.name}
                    count={row.count}
                    tone={row.tone}
                    top={offsets[index] ?? 0}
                    collapsed={collapsed.has(row.name)}
                    onToggle={() => {
                      toggleGroup(row.name);
                      scroller.current?.focus();
                    }}
                    onCreate={onCreate}
                  />
                ) : (
                  <IssueRow
                    key={row.item.key}
                    id={rowId(index)}
                    item={row.item}
                    group={row.group}
                    tone={row.tone}
                    prs={linkedPrs.get(row.item.issue.node_id) ?? NO_PRS}
                    onOpenPr={onOpenPr}
                    position={row.position}
                    total={shown.length}
                    top={offsets[index] ?? 0}
                    active={index === active}
                    checked={selectedSet.has(row.item.key)}
                    selectionLines={selectionLines}
                    selecting={selectedKeys.length > 0}
                    disambiguateRepo={ambiguous.has(row.item.issue.repo)}
                    showProjectOrigin={showProjectOrigin}
                    inProject={workflowProject !== undefined}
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
                    onMenu={(pointer) => {
                      scroller.current?.focus();
                      openMenu(row.item.key, pointer);
                    }}
                  />
                ),
              )}
            </div>
          </div>
        )}
        <SelectionPill
          count={selectedKeys.length}
          onCommands={() => {
            // Focus first: the palette gives it back to whatever had it when it opened.
            focusView();
            onOpenPalette();
          }}
          onClear={() => {
            setSelection(clearSelection());
            focusView();
          }}
        />
      </div>
      {note !== null && (
        <FieldNote text={note.text} anchor={note.anchor} onClose={() => setNote(null)} />
      )}
      <ContextMenu request={menu} onClose={closeMenu} />
    </section>
    </>
  );
}

function rowId(index: number): string {
  return `issue-row-${index}`;
}

/**
 * The bulk selection's pill, floating over the bottom of the list or board: the count, then
 * Commands and Clear.
 */
function SelectionPill({
  count,
  onCommands,
  onClear,
}: {
  count: number;
  onCommands: () => void;
  onClear: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const open = count > 0;
  const present = usePresence(open, ref);
  // What it says while it leaves: the last selection, not "0 selected".
  const [last, setLast] = useState(count);
  if (open && last !== count) setLast(count);
  if (!present) return null;
  return (
    <div className="selection-dock">
      <div
        ref={ref}
        className="selection-pill surface"
        data-state={open ? "open" : "closed"}
        inert={!open}
        role="toolbar"
        aria-label="Bulk actions"
      >
        <span className="selection-count num">{open ? count : last} selected</span>
        <Tooltip label="Commands" keys={chips("app.commands")}>
          {(trigger) => (
            <button
              type="button"
              className="button tertiary selection-action"
              aria-keyshortcuts={ariaKeys("app.commands")}
              onClick={onCommands}
              {...trigger}
            >
              Commands
            </button>
          )}
        </Tooltip>
        <Tooltip label="Clear" keys={chips("list.clearSelection")}>
          {(trigger) => (
            <button
              type="button"
              className="button tertiary selection-action"
              aria-keyshortcuts={ariaKeys("list.clearSelection")}
              onClick={onClear}
              {...trigger}
            >
              Clear
            </button>
          )}
        </Tooltip>
      </div>
    </div>
  );
}

/**
 * A status group's header: a toggle that folds its issues away, and a quiet `+` for a new issue.
 * Hidden from screen readers, as each option says its group (see `Row`); its buttons stay out of
 * the tab order and never take the focus from the list, which keeps the keys.
 */
function GroupRow({
  name,
  count,
  tone,
  top,
  collapsed,
  onToggle,
  onCreate,
}: {
  name: string;
  count: number;
  tone: StatusTone;
  top: number;
  collapsed: boolean;
  onToggle: () => void;
  onCreate: () => void;
}) {
  return (
    <div className={`group-row${collapsed ? " collapsed" : ""}`} aria-hidden="true" style={{ top }}>
      <button
        type="button"
        className="group-toggle"
        tabIndex={-1}
        aria-expanded={!collapsed}
        aria-label={`${collapsed ? "Expand" : "Collapse"} ${name}`}
        onMouseDown={(e) => e.preventDefault()}
        onClick={onToggle}
      >
        <ChevronIcon direction={collapsed ? "right" : "down"} size={12} className="group-chevron" />
        <StatusIcon tone={tone} />
        <span className="group-name">{name}</span>
        <span className="group-count">{count}</span>
      </button>
      <Tooltip label="New issue" keys={chips("list.create")}>
        {(trigger) => (
          <button
            type="button"
            className="group-add"
            tabIndex={-1}
            aria-label="New issue"
            onMouseDown={(e) => e.preventDefault()}
            onClick={onCreate}
            {...trigger}
          >
            <PlusIcon size={14} />
          </button>
        )}
      </Tooltip>
    </div>
  );
}

interface RowProps {
  selectionLines: readonly SelectionLine[];
  id: string;
  item: ListIssue;
  group: string;
  tone: StatusTone;
  prs: readonly LinkedPr[];
  onOpenPr: ((key: string, checks: boolean) => void) | undefined;
  position: number;
  total: number;
  top: number;
  active: boolean;
  checked: boolean;
  selecting: boolean;
  disambiguateRepo: boolean;
  showProjectOrigin: boolean;
  /** A Project is open: every row is in it, so no row names it. */
  inProject: boolean;
  date: string;
  priorityIcons: PriorityIconsView;
  onFocus: () => void;
  onToggle: (shift: boolean) => void;
  onRangeSelect: () => void;
  onOpen: () => void;
  onMenu: (pointer: { x: number; y: number }) => void;
}

function IssueRow({
  id,
  item,
  group,
  tone,
  prs,
  onOpenPr,
  position,
  total,
  top,
  active,
  checked,
  selectionLines,
  selecting,
  disambiguateRepo,
  showProjectOrigin,
  inProject,
  date,
  priorityIcons,
  onFocus,
  onToggle,
  onRangeSelect,
  onOpen,
  onMenu,
}: RowProps) {
  const { issue, priority } = item;
  const assignees = issue.assignees.map((a) => a.login).join(", ");
  const note = writeNote(item.write);
  const prState = summarizePrState(prs);
  const description = [group, prState?.description, note?.text].filter(Boolean).join(". ");
  return (
    <SelectionHint lines={selectionLines} checked={checked}>
      {(hint) => (
        <div
          id={id}
          className={`issue-row${active ? " active" : ""}${checked ? " checked" : ""}`}
          role="option"
          aria-selected={selecting ? checked : active}
          aria-label={`${item.key} ${issue.title}`}
          aria-description={description}
          aria-posinset={position}
          aria-setsize={total}
          data-key={item.key}
          data-checked={checked ? "true" : undefined}
          style={{ top }}
          {...hint}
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
          onContextMenu={(e) => {
            e.preventDefault();
            onMenu({ x: e.clientX, y: e.clientY });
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
                data-own-hint
                aria-label={priority ?? "No priority"}
                {...trigger}
              >
                <PriorityIcon level={item.level} style={priorityIcons} />
              </span>
            )}
          </Tooltip>
          <Tooltip label={item.key}>
            {(trigger) => (
              <span className="issue-number id" data-own-hint {...trigger}>
                {numberLabel(issue, disambiguateRepo)}
              </span>
            )}
          </Tooltip>
          <Tooltip label={item.status ?? group}>
            {(trigger) => (
              <span className="row-status" data-own-hint {...trigger}>
                <StatusIcon tone={tone} />
              </span>
            )}
          </Tooltip>
          <Tooltip label={issue.title} truncated>
            {(trigger) => (
              <span className="issue-title" data-own-hint="truncated" {...trigger}>{issue.title}</span>
            )}
          </Tooltip>
          <span className="row-meta">
            {prState !== null && <PrStateChip summary={prState} onOpen={onOpenPr} />}
            <RowPills
              labels={issue.labels}
              // The chip stands for the open ones; merged and closed keep the badge.
              prs={prState === null ? prs : NO_PRS}
              // Inside a Project every row is in it: the pill would repeat the title row.
              projectTitle={inProject ? null : item.projectTitle}
              showProjectOrigin={showProjectOrigin}
            />
            {note !== null && <Tooltip label={note.text}>
              {(trigger) => (
                <span className={`write-mark ${note.kind}`} aria-hidden="true" data-own-hint {...trigger} />
              )}
            </Tooltip>}
            {issue.assignees.length > 0 && (
              <Tooltip label={assignees}>
                {(trigger) => (
                  <span className="row-assignees" aria-label={`Assigned to ${assignees}`} data-own-hint {...trigger}>
                    {issue.assignees.slice(0, ROW_AVATARS).map((a) => (
                      <Avatar key={a.login} assignee={a} />
                    ))}
                  </span>
                )}
              </Tooltip>
            )}
            <span className="issue-date">{date}</span>
          </span>
        </div>
      )}
    </SelectionHint>
  );
}

/**
 * The row's metadata pills: labels, linked PR and Project. Two or more are stacked tightly, each
 * over the one before, and spread leftwards over the title while the group is hovered:
 * `row-labels-sizer` keeps the stacked width in the row's layout, so nothing moves under them.
 */
function RowPills({
  labels,
  prs,
  projectTitle,
  showProjectOrigin,
}: {
  labels: ListIssue["issue"]["labels"];
  prs: readonly LinkedPr[];
  projectTitle: string | null;
  showProjectOrigin: boolean;
}) {
  const { shown, more } = rowLabels(labels, ROW_LABELS);
  const firstPr = prs[0];
  const count = shown.length + (more > 0 ? 1 : 0) + (firstPr !== undefined ? 1 : 0) + (projectTitle !== null ? 1 : 0);
  if (count === 0) return null;
  const pills = (
    <>
      {shown.map((l) => (
        <span key={l.name} className="pill row-pill row-label">
          <span
            className="label-dot"
            aria-hidden="true"
            style={{ backgroundColor: labelColor(l.color) ?? "var(--text-muted)" }}
          />
          <Tooltip label={l.name} truncated>
            {(trigger) => (
              <span className="pill-text" data-own-hint="truncated" {...trigger}>{l.name}</span>
            )}
          </Tooltip>
        </span>
      ))}
      {more > 0 && (
        <Tooltip label={labels.map((l) => l.name).join(", ")}>
          {(trigger) => (
            <span className="pill row-pill row-label-more" data-own-hint {...trigger}>
              <span className="pill-text">+{more}</span>
            </span>
          )}
        </Tooltip>
      )}
      {firstPr !== undefined && <PrBadge prs={prs} />}
      {projectTitle !== null && (
        <Tooltip label={`Project: ${projectTitle}`}>
          {(trigger) => (
            // `origin-project` marks the pill where it tells Projects apart (cross-Project view).
            <span className={`pill row-pill row-project${showProjectOrigin ? " origin-project" : ""}`} data-own-hint {...trigger}>
              <ProjectCubeIcon size={12} className="row-project-icon" />
              <span className="pill-text">{projectTitle}</span>
            </span>
          )}
        </Tooltip>
      )}
    </>
  );
  if (count === 1) return <span className="row-labels">{pills}</span>;
  return (
    <span className="row-labels stacked">
      <span className="row-labels-sizer" aria-hidden="true">
        {shown.map((l) => (
          <span key={l.name} className="pill row-pill row-label-size" data-text={l.name} />
        ))}
        {more > 0 && <span className="pill row-pill row-label-size-more" data-text={`+${more}`} />}
        {firstPr !== undefined && (
          <span
            className="pill row-pill row-pill-size-icon"
            data-text={prs.length > 1 ? `#${firstPr.number} +${prs.length - 1}` : `#${firstPr.number}`}
          />
        )}
        {projectTitle !== null && <span className="pill row-pill row-pill-size-icon" data-text={projectTitle} />}
      </span>
      <span className="row-label-stack">{pills}</span>
    </span>
  );
}

const PR_STATE_NAME = { open: "Open", draft: "Draft", merged: "Merged", closed: "Closed" } as const;

/** The pull requests that close the issue: the first one's state and number, `+N` for the rest. */
function PrBadge({ prs }: { prs: readonly LinkedPr[] }) {
  const [first] = prs;
  if (first === undefined) return null;
  return (
    <Tooltip lines={prs.map((pr) => ({ label: `#${pr.number} ${pr.title} (${PR_STATE_NAME[pr.state]})` }))}>
      {(trigger) => (
        <span className="pill row-pill row-pr" data-own-hint {...trigger}>
          <PrStateIcon state={first.state} size={12} />
          <span className="pill-text num">#{first.number}</span>
          {prs.length > 1 && <span className="pill-text row-pr-more">+{prs.length - 1}</span>}
        </span>
      )}
    </Tooltip>
  );
}
