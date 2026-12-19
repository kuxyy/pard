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
  type RefObject,
  type UIEvent,
} from "react";
import { stackLayout } from "./stack-layout.ts";
import { EMPTY_STORE, issueByKey, type Store } from "../store/store.ts";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import {
  ambiguousRepos,
  buildRows,
  clickOpens,
  facets,
  filterIssues,
  focusIndex,
  holdWritten,
  linkedPrsByIssue,
  listAction,
  listGroup,
  listIssues,
  moveFocus,
  neighbour,
  NO_FILTERS,
  NO_HELD,
  NO_MILESTONE,
  NO_PRIORITY,
  numberLabel,
  numberWidth,
  rowHeight,
  rowLabels,
  shortDate,
  type Filters,
  type Held,
  type LinkedPr,
  type ListIssue,
  type Row,
  type StatusTone,
} from "./issue-list.ts";
import { scopeIssues, scopeRepos, type Scope } from "./scope.ts";
import { inSource, type PardProject } from "./project-sources.ts";
import { ProjectIcon } from "../icons/ProjectIcons.tsx";
import type { ProjectCommands } from "./Main.tsx";
import { revealScroll, rowOffsets, visibleRange } from "./virtual-window.ts";
import { detailAction, stepOpen } from "./issue-detail.ts";
import { isTyping } from "../shortcuts/go.ts";
import { Select } from "./Select.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { DisplayMenu } from "./DisplayMenu.tsx";
import { Avatar } from "./Avatar.tsx";
import { FieldMenu, FieldNote, anchorOf, fieldMarker, type Anchor } from "./FieldMenu.tsx";
import { fieldOptions, milestoneOptions, planningPlan, priorityHints, statusEntries, type PlanningChoice, type PlanningField, type PlanningMenu, type PriorityHint } from "./planning.ts";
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
import { CloseIcon } from "../icons/NavIcons.tsx";
import { hasActiveFilters, viewDiffers, type SavedView } from "./saved-views.ts";
import { labelColor } from "./issue-detail.ts";
import { writeNote } from "./field-edit.ts";
import { isRefusedNew } from "./new-issue.ts";
import { useSelection } from "./use-selection.ts";
import { BulkAction, BulkPill } from "./BulkPill.tsx";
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
import { ViewSwitcher, type ViewId } from "./ViewSwitcher.tsx";
import { TimelineGuides, TimelineHeader, TimelineRow } from "./IssueTimeline.tsx";
import {
  AXIS_HEIGHT,
  axisFor,
  dayOfDate,
  issueDue,
  LABEL_WIDTH,
  milestoneDues,
  milestoneMarks,
  scrollToDay,
  timelineRows,
  type TimelineScale,
} from "./timeline.ts";
import "./IssueBoard.css";
import "./IssueTimeline.css";
import "./IssueList.css";
import { useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { ariaKeys, chips, pressed } from "../shortcuts/registry.ts";

interface Props {
  filters: Filters;
  setFilters: React.Dispatch<React.SetStateAction<Filters>>;
  store: Store;
  /** What the list and the board show (ADR-0013): every issue, one pard project's, or the unfiled. */
  scope: Scope;
  /** The pard projects, which the palette opens, edits and deletes, and the chosen repositories. */
  pardProjects: readonly PardProject[];
  repos: readonly string[];
  /** Some open issue is in no project. */
  unfiled: boolean;
  projectCommands: ProjectCommands;
  onOpenScope: (scope: Scope) => void;
  /** `Enter` (or a double click) on an issue, with its key `owner/name#12`; also `J`/`K` in the detail. */
  onOpen: (key: string) => void;
  /** Opens a pull request from its state chip, on its checks when `checks`. */
  onOpenPr?: (key: string, checks: boolean) => void;
  /**
   * `S`, `P`, `M` or `Shift+E` on the selected issues (or the focused/open issue): opens that
   * menu under `anchor`. `viewRepos` are the repositories in view, for the Priority hint.
   */
  onEditField: (keys: string[], field: PlanningField, anchor: Element | null, viewRepos?: readonly string[]) => void;
  /** An option picked in a row's context menu: the same write as from the menus. */
  onSetField: (target: PlanningMenu, choice: PlanningChoice, anchor: Element | null) => void;
  /** The Priority hint's link: opens GitHub's settings page. */
  onOpenHint: (hint: PriorityHint) => void;
  /** The signed-in account's login: which owner's settings page turns Priority on. */
  viewer: string | null;
  /** Controlled view: the list, the board, the timeline or the split (`ViewSwitcher`). */
  view: ViewId;
  /** Called when the user picks another view. */
  onViewChange: (view: ViewId) => void;
  /**
   * Split with room for both panes: the list stays in view beside the detail, which follows
   * the focused row, so an open issue does not cover the list.
   */
  split: boolean;
  /** The issue the keys are on (or `null`), for the pane beside the list to show. */
  onFocusIssue: (key: string | null) => void;
  /**
   * Direct status move (board drag/drop or move shortcut): the issues `planBoardMove` named, the
   * status, how many selected issues were skipped and the anchor element. One change for all.
   */
  onMoveStatus: (issueIds: string[], name: string, skipped: number, anchor: Element | null) => void;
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
  onGoToReleases: () => void;
  onSignOut: () => void;
  /**
   * `Enter` on a new issue GitHub refused, focused in the list or open in the detail: the
   * new-issue form again. `next` is where the focus goes if it leaves the list.
   */
  onReopen: (key: string, next: string | null) => void;
  /**
   * `Delete` on the focused or open issue: discards it if it is a new one GitHub refused, else
   * asks to delete it on GitHub.
   */
  onDiscard: (key: string, next: string | null) => void;
  /** `Delete` on the selection, or Delete in an issue's menu: asks to delete them on GitHub. */
  onDelete: (keys: readonly string[], next: string | null) => void;
  /** While an editor or the new-issue form has the keys, the list and the detail have none. */
  keysOff: boolean;
  /** An issue to focus, such as one just created; a new value moves the focus to it. */
  reveal: string | null;
  /** Shown in the middle of the list while the sources hold no issue. */
  empty: ReactNode;
  /** The priority icon style (a preference), and its change from the Display menu. */
  priorityIcons: PriorityIconsView;
  onPriorityIcons: (icons: PriorityIconsView) => void;
  /** Currently open saved view, if any, plus saved-view actions for the filter bar and palette. */
  activeView?: SavedView | null;
  savedViews?: readonly SavedView[];
  onGoToViews?: () => void;
  onOpenView?: (id: string) => void;
  onNewView?: () => void;
  onSaveView?: () => void;
  onUpdateView?: () => void;
  onResetView?: () => void;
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
const NO_PROJECTS: readonly PardProject[] = [];
/** What each planning key opens. */
const PLANNING_OF = { status: "Status", priority: "Priority", milestone: "Milestone", estimate: "Estimate" } as const;
/** The filter menus' "no filter" value: a label, priority or milestone can be any text, but not this. */
const ANY = "\u0000any";
/** The height kept under the last row or card while the selection pill floats over them. */
const PILL_ROOM = 56;

/**
 * The issue list (and status board), the start screen: grouped by status, filtered by label,
 * priority, milestone, repository and title, virtualized. `J`/`K` or the arrows move, `Enter` opens,
 * `/` goes to the text filter and `Esc` clears it, then leaves it.
 */
export function IssueList({
  filters, setFilters,
  store,
  scope,
  pardProjects,
  repos,
  unfiled,
  projectCommands,
  onOpenScope,
  onOpen,
  onOpenPr,
  onEditField,
  onSetField,
  onOpenHint,
  viewer,
  view,
  onViewChange,
  split,
  onFocusIssue,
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
  palette, onOpenPalette, onClosePalette, onOpenSources, onGoToReleases, onSignOut,
  onReopen,
  onDiscard,
  onDelete,
  keysOff,
  reveal,
  empty,
  priorityIcons,
  onPriorityIcons,
  activeView = null,
  savedViews,
  onGoToViews,
  onOpenView,
  onNewView,
  onSaveView,
  onUpdateView,
  onResetView,
}: Props) {
  const isBoard = view === "board";
  const isTimeline = view === "timeline";
  const [scale, setScale] = useState<TimelineScale>("week");

  const [focused, setFocused] = useState<string | null>(open);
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
  // An open issue covers the list, but beside it in Split; its keys are the detail's either way.
  const detailKeys = open !== null;
  const covered = detailKeys && !split;
  const [scrollTop, setScrollTop] = useState(0);
  // The Timeline's axis header sits above the rows, in the scroller.
  const listTop = isTimeline ? AXIS_HEIGHT : 0;
  const [viewport, setViewport] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  const boardRef = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);

  const focusView = useCallback(() => {
    (isBoard ? boardRef.current : scroller.current)?.focus();
  }, [isBoard]);
  const settleFocus = focusView;

  // The list does not show comments or Actions: a change to them leaves it as it is. Pull
  // requests only feed the rows' PR badges, below, never the rows themselves.
  const { issues: issueMap, planning: planningMap, milestones: milestoneMap } = store;
  const listed = useMemo(
    (): Store => ({
      ...EMPTY_STORE,
      issues: issueMap,
      planning: planningMap,
      milestones: milestoneMap,
      comments: NO_COMMENTS,
    }),
    [issueMap, planningMap, milestoneMap],
  );

  const inScope = useMemo(() => {
    const held = new Set(scopeIssues([...issueMap.values()], scope, pardProjects, repos).map((i) => i.node_id));
    return listIssues(listed).filter((i) => held.has(i.issue.node_id));
  }, [issueMap, listed, scope, pardProjects, repos]);
  const issues = inScope;
  // A row changed in pard stays where it was, with its new status and priority, so a wrong pick
  // can be undone in place (owner, 2026-12-19). Opening an issue, another view or a new filter
  // lets the rows settle; another page or scope mounts a new list.
  const [held, setHeld] = useState<Held>(NO_HELD);
  const [heldFrom, setHeldFrom] = useState({ issues, view, filters, open });
  if (heldFrom.issues !== issues || heldFrom.view !== view || heldFrom.filters !== filters || heldFrom.open !== open) {
    const settle = open !== null || heldFrom.view !== view || heldFrom.filters !== filters;
    setHeldFrom({ issues, view, filters, open });
    const next = settle ? NO_HELD : holdWritten(held, heldFrom.issues, issues);
    if (next !== held) setHeld(next);
  }
  // A scope drawing from several repositories offers a filter per repository.
  const scopeRepoList = useMemo(() => scopeRepos(scope, pardProjects, repos), [scope, pardProjects, repos]);
  const repoOptions = scopeRepoList.length > 1 ? scopeRepoList : null;
  const menus = useMemo(
    () =>
      facets(issues, {
        priorities: fieldOptions(listed, scopeRepoList, "priority"),
        milestones: milestoneOptions(listed, scopeRepoList).map((m) => m.title),
      }),
    [issues, listed, scopeRepoList],
  );
  // Only the list holds rows: the board's columns and the Timeline's dates are where a change goes.
  const holding = isBoard || isTimeline ? NO_HELD : held;
  const shown = useMemo(() => filterIssues(issues, filters, holding), [issues, filters, holding]);
  // The statuses the repositories in view offer, then any an issue shows that none does.
  const entries = useMemo(
    () => statusEntries(listed, scopeRepoList, shown.map((i) => i.issue)),
    [listed, scopeRepoList, shown],
  );
  const listHints = useMemo(() => priorityHints(listed, scopeRepoList, viewer), [listed, scopeRepoList, viewer]);
  const ambiguous = useMemo(() => ambiguousRepos(issues), [issues]);
  const numberChars = useMemo(() => numberWidth(issues), [issues]);
  const today = useMemo(() => dayOfDate(new Date()), []);
  const dues = useMemo(() => milestoneDues(listed), [listed]);
  const rows = useMemo(
    () => (isTimeline ? timelineRows(shown, entries, dues, collapsed) : buildRows(shown, entries, collapsed, holding)),
    [isTimeline, shown, entries, dues, collapsed, holding],
  );
  const dated = useMemo(() => (isTimeline ? milestoneMarks(shown, dues) : []), [isTimeline, shown, dues]);
  const axis = useMemo(
    () => axisFor(dated.map((m) => m.day), today, scale),
    [dated, today, scale],
  );
  // A milestone beyond the axis's reach has no flag; its issues sit pinned at the edge.
  const marks = useMemo(() => dated.filter((m) => m.day >= axis.startDay && m.day <= axis.endDay), [dated, axis]);
  const linkedPrs = useMemo(() => linkedPrsByIssue(store.pullRequests), [store.pullRequests]);
  const toggleGroup = useCallback((name: string) => {
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (!next.delete(name)) next.add(name);
      return next;
    });
  }, []);
  const columns = useMemo(() => (isBoard ? buildColumns(shown, entries) : []), [isBoard, shown, entries]);
  const offsets = useMemo(() => rowOffsets(rows.map(rowHeight)), [rows]);
  const active = focusIndex(rows, focused);
  const activeRow = rows[active];
  const activeKey = activeRow?.kind === "issue" ? activeRow.item.key : null;
  // The first click on a row picks it; a click on the row it picked opens it, so a double
  // click opens it too, once.
  const lastClicked = useRef<string | null>(null);
  const clickRow = (key: string, focusView: () => void) => {
    if (clickOpens(lastClicked.current, key, activeKey)) {
      onOpen(key);
      swallowRestOfDoubleClick();
      return;
    }
    lastClicked.current = key;
    setFocused(key);
    focusView();
  };
  // Tracks the latest focused key synchronously across rapid Shift+J/K keystrokes before re-render.
  const latestFocus = useRef<string | null>(activeKey);
  useLayoutEffect(() => {
    latestFocus.current = activeKey;
  }, [activeKey]);
  // Only the issues the list shows can be checked: a filter or a fold unchecks the ones it hides.
  const shownKeys = useMemo(() => rows.flatMap((row) => (row.kind === "issue" ? [row.item.key] : [])), [rows]);
  const selection = useSelection(shownKeys);
  const selectedKeys = selection.selected;
  const clearSelection = selection.clear;
  const selectedSet = useMemo(() => new Set(selectedKeys), [selectedKeys]);
  const pillRoom = selectedKeys.length > 0 ? PILL_ROOM : 0;
  const anySelectedOpen = useMemo(
    () => selectedKeys.some((k) => issueByKey(store, k)?.state === "Open"),
    [selectedKeys, store],
  );
  // What acts on the selection, in the hint of a checked row or card: the same menus and writes
  // as the keys.
  const fieldLine = (field: PlanningField, shortcut: "list.status" | "list.priority" | "list.milestone" | "list.estimate"): SelectionLine => ({
    label: field,
    shortcut,
    run: (row) => onEditField(selectedKeys, field, row, scopeRepoList),
    menu: (row) => {
      const plan = planningPlan(store, selectedKeys, field);
      if (plan.kind === "note") return null;
      return ({ anchor, onClose, onDone }) => (
        <FieldMenu
          target={plan.target}
          anchor={anchor}
          priorityIcons={priorityIcons}
          hints={listHints}
          onHint={onOpenHint}
          onClose={onClose}
          onPick={(choice) => {
            if (choice.disabled) return;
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
    fieldLine("Estimate", "list.estimate"),
    fieldLine("Milestone", "list.milestone"),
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
    if (!keysOff && !detailKeys) settleFocus();
    // A new view takes the keys from the switch that was clicked.
  }, [settleFocus, keysOff, detailKeys, view]);

  // Back from the new-issue form over the list: the keys return to the list or board.
  const wasOff = useRef(keysOff);
  useEffect(() => {
    if (wasOff.current && !keysOff && !detailKeys) focusView();
    wasOff.current = keysOff;
  }, [keysOff, detailKeys, focusView]);

  // Back from the detail: the keys return to the list or board, at the scroll it had.
  const wasCovered = useRef(detailKeys);
  useEffect(() => {
    if (wasCovered.current && !detailKeys) settleFocus();
    wasCovered.current = detailKeys;
  }, [detailKeys, settleFocus]);

  // Move cards directly to a board column via Main's optimistic write queue, guarding invalid drops.
  const moveCardsToColumn = useCallback(
    (keys: string[], column: BoardColumn, primaryKey: string | null, anchorEl: Element | null) => {
      if (primaryKey !== null) setFocused(primaryKey);
      const plan = planBoardMove(listed, keys, column);
      if (plan.kind === "noop") {
        focusView();
        return;
      }
      if (plan.kind === "invalid") {
        setNote({ text: plan.reason, anchor: anchorOf(anchorEl) });
        focusView();
        return;
      }
      onMoveStatus(plan.issueIds, plan.name, plan.skipped, anchorEl);
      focusView();
    },
    [listed, onMoveStatus, focusView],
  );

  // The focused issue stays in view, with its group header when it is the group's first. Only a
  // focus change scrolls, or the user's own change moving the focused issue to another group:
  // new data alone must not pull the view back. Worked out while rendering, so the rows render
  // once, at the new scroll; the layout effect below moves the scroller there.
  const [revealed, setRevealed] = useState<{ key: string | null; group: string | null; room: number; top: number | null }>({
    key: null,
    group: null,
    room: 0,
    top: null,
  });
  const activeGroup = activeRow?.kind === "issue" ? activeRow.group : null;
  if (viewport > 0 && (activeKey !== revealed.key || activeGroup !== revealed.group || pillRoom !== revealed.room)) {
    const moved = activeGroup !== revealed.group && activeRow?.kind === "issue" && activeRow.item.write?.state === "Pending";
    let top = null;
    if ((activeKey !== revealed.key || moved || pillRoom > revealed.room) && active >= 0) {
      const from = rows[active - 1]?.kind === "group" ? active - 1 : active;
      top = revealScroll(offsets, from, active, scrollTop, viewport - listTop - pillRoom);
      if (top !== scrollTop) setScrollTop(top);
    }
    setRevealed({ key: activeKey, group: activeGroup, room: pillRoom, top });
  }
  useLayoutEffect(() => {
    const el = scroller.current;
    // Only a reveal can write back. A scroll event may already be a frame behind.
    if (el && revealed.top !== null) el.scrollTop = revealed.top;
  }, [revealed]);

  // A new filter starts again from the top, on the first issue that passes it.
  const filter = useCallback((change: Partial<Filters>) => {
    setFilters((f) => ({ ...f, ...change }));
    setFocused(null);
    clearSelection();
    if (scroller.current) scroller.current.scrollTop = 0;
    setScrollTop(0);
  }, [setFilters, clearSelection]);

  // The context menu of the row `key`, at the pointer, or under the row when a key opened it.
  // It acts on the selection, as S and P do; a right click outside the selection, on that row.
  const openMenu = useCallback(
    (key: string, pointer: { x: number; y: number } | null) => {
      const keys = selectedKeys.length > 0 && (pointer === null || selectedSet.has(key)) ? selectedKeys : [key];
      const index = rows.findIndex((row) => row.kind === "issue" && row.item.key === key);
      const element = document.getElementById(isBoard ? boardCardId(key) : rowId(index));
      const view = { width: window.innerWidth, height: window.innerHeight };
      const failed = (e: unknown) => setNote({ text: problemText(e), anchor: anchorOf(element) });
      setFocused(key);
      setMenu({
        label: keys.length === 1 ? keys[0] ?? key : `${keys.length} issues`,
        ...menuAt(pointer, element?.getBoundingClientRect(), view),
        entries: issueMenu(store, keys, {
          marker: (choice) => fieldMarker(choice, priorityIcons),
          setField: (target, choice) => onSetField(target, choice, element),
          explain: (field) => onEditField(keys, field, element, scopeRepoList),
          openOnGithub: (urls) => urls.forEach((url) => void commands.openOnGithub(url).catch(failed)),
          copy: (text) => void commands.copyText(text).catch(failed),
          remove: () => onDelete(keys, neighbour(rows, key)),
        }),
      });
    },
    [selectedKeys, selectedSet, rows, isBoard, store, scopeRepoList, priorityIcons, onSetField, onEditField, onDelete],
  );
  const closeMenu = useCallback(() => {
    setMenu(null);
    focusView();
  }, [focusView]);

  // Under an open issue, the detail has the keys.
  useHints("page", detailKeys ? [] : [hint("search", "list.search")]);

  // Window listeners go in layout effects across the UI: a passive effect runs after paint, so a
  // key pressed as soon as the rows show would reach the listener of the render before.
  useLayoutEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (keysOff || palette) return;
      const target = e.target instanceof HTMLElement ? e.target : null;
      if (open !== null) {
        const action = detailAction(e, isTyping(target));
        if (action === null) return;
        // Enter is only taken on a new issue GitHub refused, and neither key on a focused
        // button, link or <summary>, which keeps its own. Delete elsewhere asks to delete.
        const reopenOrDiscard = action === "reopen" || action === "discard";
        if (reopenOrDiscard && (focusesControl(target) || (action === "reopen" && !refusedNew(open)))) return;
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
          document.querySelector<HTMLElement>(".issue-detail .comment-box .cm-content")?.focus();
          return;
        }
        if (action === "status" || action === "priority" || action === "milestone" || action === "estimate") {
          const field = PLANNING_OF[action];
          const repo = issueByKey(store, open)?.repo;
          onEditField([open], field, document.querySelector(`.issue-detail [data-edit="${field}"]`), repo === undefined ? undefined : [repo]);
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
            selection.extend(next, currentKey);
          }
          focusView();
          break;
        }
        case "toggle-select": {
          const currentKey = latestFocus.current ?? activeKey;
          if (currentKey !== null) {
            latestFocus.current = currentKey;
            setFocused(currentKey);
            selection.toggle(currentKey);
          }
          focusView();
          break;
        }
        case "clear-selection":
          selection.clear();
          focusView();
          break;
        case "select-all":
          selection.selectAll(activeKey);
          focusView();
          break;
        case "open":
          if (activeRow?.kind !== "issue") break;
          if (isRefusedNew(activeRow.item.issue)) onReopen(activeRow.item.key, neighbour(rows, activeRow.item.key));
          else onOpen(activeRow.item.key);
          break;
        case "discard":
          if (selectedKeys.length > 0) onDelete(selectedKeys, activeKey === null ? null : neighbour(rows, activeKey));
          else if (activeKey !== null) onDiscard(activeKey, neighbour(rows, activeKey));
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
        case "milestone":
        case "estimate":
          if (targetKeys.length > 0) {
            // The focus stays on this issue when the change moves it to another group.
            if (activeKey !== null) setFocused(activeKey);
            onEditField(targetKeys, PLANNING_OF[action], activeAnchor, scopeRepoList);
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
    selection,
    rows,
    columns,
    isBoard,
    activeKey,
    active,
    selectedKeys,
    filters.text,
    scopeRepoList,
    store,
    onOpen,
    onDelete,
    onEditField,
    onEditLabels,
    onEditAssignees,
    filter,
    openMenu,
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

  // Beside the list (Split), the pane shows the issue the keys are on.
  useEffect(() => {
    onFocusIssue(activeKey);
  }, [activeKey, onFocusIssue]);

  // The Timeline opens on today, and again when the zoom changes.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (isTimeline && el) el.scrollLeft = scrollToDay(axis, today, el.clientWidth);
    // Only a new zoom or view moves it: new data must not pull the axis back.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isTimeline, scale]);
  const jumpToToday = () => {
    const el = scroller.current;
    if (el) el.scrollLeft = scrollToDay(axis, today, el.clientWidth);
    scroller.current?.focus();
  };

  const { start, end } = visibleRange(offsets, scrollTop, viewport - listTop, OVERSCAN);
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
    <CommandPalette
      open={palette}
      onClose={onClosePalette}
      context={{
        screen: open !== null ? "detail" : isBoard ? "board" : "list",
        activeIssueKey: key,
        activeIssueState: issue?.state === "Closed" ? "CLOSED" : "OPEN",
        activeIssueRefused: issue && isRefusedNew(issue),
        selectedCount: detailKeys ? 0 : selectedKeys.length,
        visibleIssueCount: shown.length,
        hasRepositories: repoOptions !== null,
        projects: pardProjects.map((p) => ({ id: p.id, title: p.name })),
        views: savedViews?.map((v) => ({ id: v.id, title: v.name })),
        unfiled,
        hasActiveFilters: hasActiveFilters(filters),
        priorityIcons, themeName,
      }}
      navigation={{
        onOpenScope,
        onGoToIssues: () => { onClose(); onViewChange("list"); },
        onGoToBoard: () => { onClose(); onViewChange("board"); },
        onGoToReleases,
        onGoToSources: onOpenSources,
      }}
      actions={{
        onCreateIssue: onCreate,
        onOpenIssue: onOpen,
        onEditIssue,
        onToggleIssueState: (id) => onToggleState([id], null),
        onCommentIssue: (id) => {
          if (!detailKeys) onOpen(id);
          requestAnimationFrame(() => document.querySelector<HTMLElement>(".issue-detail .comment-box .cm-content")?.focus());
        },
        onReopenRefusedIssue: (id) => onReopen(id, neighbour(rows, id)),
        onDiscardRefusedIssue: (id) => onDiscard(id, neighbour(rows, id)),
        onChangeStatus: (target) => onEditField(targets(target), "Status", null, scopeRepoList),
        onChangePriority: (target) => onEditField(targets(target), "Priority", null, scopeRepoList),
        onChangeEstimate: (target) => onEditField(targets(target), "Estimate", null, scopeRepoList),
        onChangeMilestone: (target) => onEditField(targets(target), "Milestone", null, scopeRepoList),
        onChangeLabels: (target) => onEditLabels(targets(target), null),
        onChangeAssignees: (target) => onEditAssignees(targets(target), null),
        onToggleSelectIssue: (id) => selection.toggle(id),
        onSelectAllIssues: () => selection.selectAll(activeKey),
        onClearSelection: () => selection.clear(),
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
        ...projectCommands,
        onGoToViews,
        onOpenView,
        onNewView,
        onSaveView,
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
          aria-label="Filter by milestone"
          value={filters.milestone ?? ANY}
          onChange={(value) => filter({ milestone: value === ANY ? null : value })}
          options={[
            { value: ANY, label: "Any milestone" },
            { value: NO_MILESTONE, label: "No milestone" },
            ...menus.milestones.map((m) => ({ value: m, label: m })),
          ]}
        />
        {repoOptions !== null && (
          <Select
            className="field filter-menu filter-repo"
            aria-label="Filter by repository"
            value={filters.repo ?? ANY}
            onChange={(value) => filter({ repo: value === ANY ? null : value })}
            options={[{ value: ANY, label: "All repositories" }, ...repoOptions.map((r) => ({ value: r, label: r }))]}
          />
        )}
        {filters.status != null && (
          <Tooltip label="Clear status filter" side="top">
            {(trigger) => (
              <button
                type="button"
                className="button secondary"
                onClick={() => filter({ status: null })}
                {...trigger}
              >
                <span>Status: {filters.status}</span>
                <CloseIcon />
              </button>
            )}
          </Tooltip>
        )}
        {activeView !== null && viewDiffers(activeView, filters, isBoard) ? (
          <>
            {onUpdateView && (
              <button type="button" className="button secondary" onClick={onUpdateView}>
                Update view
              </button>
            )}
            {onResetView && (
              <button type="button" className="button tertiary" onClick={onResetView}>
                Reset
              </button>
            )}
          </>
        ) : (
          activeView === null &&
          hasActiveFilters(filters) &&
          onSaveView && (
            <button type="button" className="button secondary" onClick={onSaveView}>
              Save view
            </button>
          )
        )}
        <DisplayMenu priorityIcons={priorityIcons} onPriorityIcons={onPriorityIcons} />
        <ViewSwitcher view={view} onChange={onViewChange} />
        <span className="secondary filter-count">
          {shown.length === issues.length ? `${issues.length}` : `${shown.length} of ${issues.length}`}
        </span>
      </div>

      <div className="issue-view">
        {isBoard ? (
          <IssueBoard
            boardRef={boardRef}
            selectionLines={selectionLines}
            store={listed}
            columns={columns}
            activeKey={activeKey}
            selectedKeys={selectedKeys}
            selectedSet={selectedSet}
            ambiguous={ambiguous}
            hasAnyIssues={inScope.length > 0}
            hasShownIssues={shown.length > 0}
            empty={empty}
            now={now}
            priorityIcons={priorityIcons}
            onFocus={(key) => clickRow(key, () => boardRef.current?.focus())}
            onToggle={(key, shift) => {
              setFocused(key);
              if (shift) selection.extend(key, activeKey);
              else selection.toggle(key);
              boardRef.current?.focus();
            }}
            onRangeSelect={(key) => {
              setFocused(key);
              selection.extend(key, activeKey);
              boardRef.current?.focus();
            }}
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
            className={`issue-scroller${isTimeline ? " timeline" : ""}`}
            role="listbox"
            aria-label="Issues"
            aria-multiselectable={selectedKeys.length > 0}
            tabIndex={0}
            aria-activedescendant={active >= 0 ? rowId(active) : undefined}
            onScroll={(e: UIEvent<HTMLDivElement>) => setScrollTop(e.currentTarget.scrollTop)}
          >
            {isTimeline && rows.length > 0 && (
              <TimelineHeader
                axis={axis}
                today={today}
                marks={marks}
                scale={scale}
                onScale={(next) => {
                  setScale(next);
                  scroller.current?.focus();
                }}
                onToday={jumpToToday}
              />
            )}
            {rows.length === 0 &&
              (inScope.length === 0 ? (
                empty
              ) : (
                <EmptyState title="No matches" text="No issues match the filters." />
              ))}
            <div
              className="issue-rows"
              style={{
                height: offsets[rows.length] ?? 0,
                ["--number-width" as string]: `${numberChars}ch`,
                ...(isTimeline ? { width: LABEL_WIDTH + axis.width } : {}),
              }}
            >
              {isTimeline && <TimelineGuides axis={axis} today={today} marks={marks} />}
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
                ) : isTimeline ? (
                  <TimelineRow
                    key={row.item.key}
                    id={rowId(index)}
                    item={row.item}
                    group={row.group}
                    tone={row.tone}
                    position={row.position}
                    total={shown.length}
                    top={offsets[index] ?? 0}
                    active={index === active}
                    checked={selectedSet.has(row.item.key)}
                    selecting={selectedKeys.length > 0}
                    disambiguateRepo={ambiguous.has(row.item.issue.repo)}
                    axis={axis}
                    due={issueDue(row.item, dues)}
                    today={today}
                    now={now}
                    priorityIcons={priorityIcons}
                    onFocus={() => clickRow(row.item.key, () => scroller.current?.focus())}
                    onToggle={(shift) => {
                      setFocused(row.item.key);
                      if (shift) selection.extend(row.item.key, activeKey);
                      else selection.toggle(row.item.key);
                      scroller.current?.focus();
                    }}
                    onRangeSelect={() => {
                      setFocused(row.item.key);
                      selection.extend(row.item.key, activeKey);
                      scroller.current?.focus();
                    }}
                    onMenu={(pointer) => {
                      scroller.current?.focus();
                      openMenu(row.item.key, pointer);
                    }}
                  />
                ) : (
                  <IssueRow
                    key={row.item.key}
                    id={rowId(index)}
                    item={row.item}
                    tone={row.tone}
                    prs={linkedPrs.get(row.item.issue.node_id) ?? NO_PRS}
                    projects={scope.kind === "project" ? NO_PROJECTS : projectsOf(pardProjects, row.item.issue)}
                    onOpenPr={onOpenPr}
                    position={row.position}
                    total={shown.length}
                    top={offsets[index] ?? 0}
                    active={index === active}
                    checked={selectedSet.has(row.item.key)}
                    selectionLines={selectionLines}
                    selecting={selectedKeys.length > 0}
                    disambiguateRepo={ambiguous.has(row.item.issue.repo)}
                    date={shortDate(row.item.issue.updated_at, now)}
                    priorityIcons={priorityIcons}
                    onFocus={() => clickRow(row.item.key, () => scroller.current?.focus())}
                    onToggle={(shift) => {
                      setFocused(row.item.key);
                      if (shift) selection.extend(row.item.key, activeKey);
                      else selection.toggle(row.item.key);
                      scroller.current?.focus();
                    }}
                    onRangeSelect={() => {
                      setFocused(row.item.key);
                      selection.extend(row.item.key, activeKey);
                      scroller.current?.focus();
                    }}
                    onMenu={(pointer) => {
                      scroller.current?.focus();
                      openMenu(row.item.key, pointer);
                    }}
                    onEdit={(field, anchor) => {
                      // On a checked row it acts on the selection, as the keys do.
                      const keys = selectedSet.has(row.item.key) ? selectedKeys : [row.item.key];
                      setFocused(row.item.key);
                      onEditField(keys, field, anchor, scopeRepoList);
                    }}
                  />
                ),
              )}
            </div>
          </div>
        )}
        <BulkPill count={selectedKeys.length} onClear={() => {
          selection.clear();
          focusView();
        }}>
          <BulkAction
            label="Commands"
            shortcut="app.commands"
            onClick={() => {
              // Focus first: the palette gives it back to whatever had it when it opened.
              focusView();
              onOpenPalette();
            }}
          />
        </BulkPill>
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
        <ChevronIcon direction={collapsed ? "right" : "down"} className="group-chevron" />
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
  tone: StatusTone;
  prs: readonly LinkedPr[];
  /** The pard projects that hold the issue; none while one Project is open, since every row is in it. */
  projects: readonly PardProject[];
  onOpenPr: ((key: string, checks: boolean) => void) | undefined;
  position: number;
  total: number;
  top: number;
  active: boolean;
  checked: boolean;
  selecting: boolean;
  disambiguateRepo: boolean;
  date: string;
  priorityIcons: PriorityIconsView;
  onFocus: () => void;
  onToggle: (shift: boolean) => void;
  onRangeSelect: () => void;
  onMenu: (pointer: { x: number; y: number }) => void;
  /** A click on the priority or status marker: that field's menu, under the marker. */
  onEdit: (field: "Priority" | "Status", anchor: Element) => void;
}

/**
 * After a click opened an issue, the rest of the same double click (its second press, which
 * the browser counts with `detail` 2) would land in the detail just drawn and move the focus
 * there: it is dropped. A new click, or a second later, ends the watch.
 */
function swallowRestOfDoubleClick() {
  const swallow = (e: MouseEvent) => {
    if (e.detail < 2) {
      stop();
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    if (e.type === "dblclick") stop();
  };
  const types = ["mousedown", "mouseup", "click", "dblclick"] as const;
  const timer = setTimeout(() => stop(), 1000);
  function stop() {
    for (const type of types) window.removeEventListener(type, swallow, true);
    clearTimeout(timer);
  }
  for (const type of types) window.addEventListener(type, swallow, true);
}

function IssueRow({
  id,
  item,
  tone,
  prs,
  projects,
  onOpenPr,
  position,
  total,
  top,
  active,
  checked,
  selectionLines,
  selecting,
  disambiguateRepo,
  date,
  priorityIcons,
  onFocus,
  onToggle,
  onRangeSelect,
  onMenu,
  onEdit,
}: RowProps) {
  const { issue, priority } = item;
  const assignees = issue.assignees.map((a) => a.login).join(", ");
  const note = writeNote(item.write);
  const prState = summarizePrState(prs);
  // The issue's own status: a held row may still sit in the group it left.
  const description = [listGroup(item), prState?.description, note?.text].filter(Boolean).join(". ");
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
              // Not a tab stop: `P` reaches the same menu from the keyboard.
              <button
                type="button"
                tabIndex={-1}
                className="priority-marker row-marker"
                data-own-hint
                aria-label={priority ?? "No priority"}
                {...trigger}
                onClick={(e) => {
                  e.stopPropagation();
                  onEdit("Priority", e.currentTarget);
                }}
              >
                <PriorityIcon level={item.level} style={priorityIcons} />
              </button>
            )}
          </Tooltip>
          <Tooltip label={item.key}>
            {(trigger) => (
              <span className="issue-number id" data-own-hint {...trigger}>
                {numberLabel(issue, disambiguateRepo)}
              </span>
            )}
          </Tooltip>
          <Tooltip label={listGroup(item)}>
            {(trigger) => (
              // Not a tab stop: `S` reaches the same menu from the keyboard.
              <button
                type="button"
                tabIndex={-1}
                className="row-status row-marker"
                data-own-hint
                aria-label={listGroup(item)}
                {...trigger}
                onClick={(e) => {
                  e.stopPropagation();
                  onEdit("Status", e.currentTarget);
                }}
              >
                <StatusIcon tone={tone} />
              </button>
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
              projects={projects}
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
 * over the one before, and spread leftwards over the title, one after the other, while the group
 * is hovered. Every pill keeps its natural width: the stack only translates them
 * (`useStackedPills`), so the spread never lays anything out, and `row-labels-sizer` keeps the
 * stacked width in the row's layout so nothing moves under them.
 */
function RowPills({
  labels,
  prs,
  projects,
}: {
  labels: ListIssue["issue"]["labels"];
  prs: readonly LinkedPr[];
  projects: readonly PardProject[];
}) {
  const { shown, more } = rowLabels(labels, ROW_LABELS);
  const firstPr = prs[0];
  const project = projects[0];
  const count =
    shown.length + (more > 0 ? 1 : 0) + (firstPr !== undefined ? 1 : 0) + (project !== undefined ? 1 : 0);
  const group = useRef<HTMLSpanElement>(null);
  const stack = useRef<HTMLSpanElement>(null);
  const sig = `${shown.map((l) => l.name).join("\u0000")}|${more}|${prs.length}|${firstPr?.number ?? ""}|${projects.length}|${project?.name ?? ""}`;
  useStackedPills(count >= 2, group, stack, sig);
  if (count === 0) return null;
  const pills = (
    <>
      {shown.map((l) => (
        <Tooltip key={l.name} label={l.name}>
          {(trigger) => (
            <span className="pill row-pill row-label" data-own-hint {...trigger}>
              <span
                className="label-dot"
                aria-hidden="true"
                style={{ backgroundColor: labelColor(l.color) ?? "var(--text-muted)" }}
              />
              <span className="pill-text">{l.name}</span>
            </span>
          )}
        </Tooltip>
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
      {project !== undefined && <ProjectPill projects={projects} />}
    </>
  );
  if (count === 1) return <span className="row-labels">{pills}</span>;
  return (
    <span className="row-labels stacked" ref={group}>
      <span className="row-labels-sizer" aria-hidden="true" />
      <span className="row-label-stack" ref={stack}>
        {pills}
      </span>
    </span>
  );
}

/**
 * Measures the stack's pills and writes where each one sits stacked (`--shift`), how much of its
 * right side the stack cuts off (`--clip`), its place in the
 * cascade (`--i` from the left, `--ri` from the right) and the width the row reserves
 * (`--reserved`). They are CSS variables so a hover only changes `transform`.
 */
function useStackedPills(
  stacked: boolean,
  group: RefObject<HTMLElement | null>,
  stack: RefObject<HTMLElement | null>,
  sig: string,
) {
  useLayoutEffect(() => {
    const root = group.current;
    const host = stack.current;
    if (!stacked || root === null || host === null) return;
    const measure = () => {
      const kids = Array.from(host.children).filter((k): k is HTMLElement => k instanceof HTMLElement);
      const gap = parseFloat(getComputedStyle(host).columnGap) || 0;
      const { shifts, reserved, clips } = stackLayout(
        kids.map((k) => ({ width: k.getBoundingClientRect().width, sliced: k.classList.contains("row-label") })),
        gap,
      );
      kids.forEach((k, i) => {
        k.style.setProperty("--shift", `${shifts[i] ?? 0}px`);
        k.style.setProperty("--clip", `${clips[i] ?? 0}px`);
        k.style.setProperty("--i", String(i));
        k.style.setProperty("--ri", String(kids.length - 1 - i));
      });
      root.style.setProperty("--reserved", `${reserved}px`);
      root.style.setProperty("--last", String(kids.length - 1));
    };
    measure();
    // Motion starts a frame later: the first placement is not an animation.
    const frame = requestAnimationFrame(() => root.setAttribute("data-live", ""));
    const observer = new ResizeObserver(measure);
    for (const kid of Array.from(host.children)) observer.observe(kid);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [stacked, group, stack, sig]);
}

/** The pard projects that hold `issue`, in the sidebar's order. */
function projectsOf(projects: readonly PardProject[], issue: ListIssue["issue"]): readonly PardProject[] {
  const held = projects.filter((p) => p.sources.some((source) => inSource(issue, source)));
  return held.length === 0 ? NO_PROJECTS : held;
}

/** One linked PR is its number; several are counted, as Linear does. */
function prText(prs: readonly LinkedPr[]): string {
  const [first] = prs;
  return prs.length > 1 || first === undefined ? `${prs.length} PRs` : `#${first.number}`;
}

/** The project's name, or how many hold the issue. */
function projectText(projects: readonly PardProject[]): string {
  const [first] = projects;
  return projects.length > 1 || first === undefined ? `${projects.length} Projects` : first.name;
}

/** The pard Project (ADR-0013) the issue is in; the tooltip names every one when there are several. */
function ProjectPill({ projects }: { projects: readonly PardProject[] }) {
  const [first] = projects;
  if (first === undefined) return null;
  return (
    <Tooltip lines={projects.map((p) => ({ label: p.name }))}>
      {(trigger) => (
        <span className="pill row-pill row-project" data-own-hint {...trigger}>
          {projects.length === 1 ? <ProjectIcon icon={first.icon} /> : <ProjectCubeIcon />}
          <span className="pill-text">{projectText(projects)}</span>
        </span>
      )}
    </Tooltip>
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
          <PrStateIcon state={first.state} />
          <span className="pill-text num">{prText(prs)}</span>
        </span>
      )}
    </Tooltip>
  );
}
