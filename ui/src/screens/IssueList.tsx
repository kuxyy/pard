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
import { issueByKey, projectById, type Project, type Store } from "../store/store.ts";
import {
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
  numberLabel,
  numberWidth,
  rowHeight,
  shortDate,
  type Filters,
  type ListIssue,
  type Row,
} from "./issue-list.ts";
import { revealScroll, rowOffsets, visibleRange } from "./virtual-window.ts";
import { detailAction, stepOpen } from "./issue-detail.ts";
import { isTyping } from "../keys.ts";
import { EmptyState } from "./EmptyState.tsx";
import { DisplayMenu } from "./DisplayMenu.tsx";
import { Avatar } from "./Avatar.tsx";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { StatusIcon } from "../icons/StatusIcon.tsx";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import { writeNote, type FieldRole } from "./field-edit.ts";
import { isRefusedNew } from "./new-issue.ts";

interface Props {
  store: Store;
  /** The chosen Projects in source order: an issue in several takes the first one's status. */
  projectOrder: readonly string[];
  /** `Enter` (or a double click) on an issue, with its key `owner/name#12`; also `J`/`K` in the detail. */
  onOpen: (key: string) => void;
  /**
   * `S` or `P` on the focused issue, or on the open one in the detail: opens its status or
   * priority menu under `anchor` (the row, or the detail's field).
   */
  onEditField: (key: string, role: FieldRole, anchor: Element | null) => void;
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
  /** `Shift+C` in the detail: closes or reopens the open issue. */
  onToggleState: (key: string) => void;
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

/**
 * The issue list, the start screen: grouped by status, filtered by label, priority and title,
 * virtualized (only the rows in view are in the DOM). `J`/`K` or the arrows move, `Enter` opens,
 * `/` goes to the text filter and `Esc` clears it, then leaves it.
 */
export function IssueList({
  store,
  projectOrder,
  onOpen,
  onEditField,
  open,
  onClose,
  onEditIssue,
  onCreate,
  onToggleState,
  onReopen,
  onDiscard,
  keysOff,
  reveal,
  empty,
  priorityIcons,
  onPriorityIcons,
}: Props) {
  const [filters, setFilters] = useState<Filters>(NO_FILTERS);
  const [focused, setFocused] = useState<string | null>(open);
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
  const search = useRef<HTMLInputElement>(null);

  // The list does not show comments: a comment written or read leaves it as it is.
  const { issues: issueMap, items, projects: projectMap } = store;
  const listed = useMemo(
    (): Store => ({ issues: issueMap, items, projects: projectMap, comments: NO_COMMENTS }),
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
  const issues = useMemo(() => listIssues(listed, projectOrder), [listed, projectOrder]);
  const menus = useMemo(() => facets(issues, projects), [issues, projects]);
  const shown = useMemo(() => filterIssues(issues, filters), [issues, filters]);
  const numberChars = useMemo(() => numberWidth(issues), [issues]);
  const rows = useMemo(() => buildRows(shown, projects), [shown, projects]);
  const offsets = useMemo(() => rowOffsets(rows.map(rowHeight)), [rows]);
  const active = focusIndex(rows, focused);
  const activeRow = rows[active];
  const activeKey = activeRow?.kind === "issue" ? activeRow.item.key : null;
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
  }, []);

  useEffect(() => scroller.current?.focus(), []);

  // Back from the new-issue form over the list: the keys return to the list.
  const wasOff = useRef(keysOff);
  useEffect(() => {
    if (wasOff.current && !keysOff && !covered) scroller.current?.focus();
    wasOff.current = keysOff;
  }, [keysOff, covered]);

  // Back from the detail: the keys return to the list, at the scroll it had.
  const wasCovered = useRef(covered);
  useEffect(() => {
    if (wasCovered.current && !covered) scroller.current?.focus();
    wasCovered.current = covered;
  }, [covered]);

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
    if (scroller.current) scroller.current.scrollTop = 0;
    setScrollTop(0);
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (keysOff) return;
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
          onToggleState(open);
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
          onEditField(open, role, document.querySelector(`.issue-detail [data-edit="${role}"]`));
          return;
        }
        const next = stepOpen(rows, open, action === "next" ? 1 : -1);
        if (next !== null) onOpen(next);
        return;
      }
      // A focused button or link keeps its own Enter and Space.
      if ((target instanceof HTMLButtonElement || target instanceof HTMLAnchorElement) && e.key === "Enter") return;
      const field =
        target === search.current
          ? "search"
          : target instanceof HTMLInputElement ||
              target instanceof HTMLSelectElement ||
              target instanceof HTMLTextAreaElement ||
              target?.isContentEditable
            ? "control"
            : null;
      const action = listAction(e, field, filters.text);
      if (action === null) return;
      e.preventDefault();
      switch (action) {
        case "down":
        case "up": {
          const step = action === "down" ? 1 : -1;
          // Functional update: two rapid presses before a re-render each step from the previous one.
          setFocused((prev) => {
            const current = rows[focusIndex(rows, prev)];
            const key = current?.kind === "issue" ? current.item.key : null;
            return moveFocus(rows, key, step);
          });
          scroller.current?.focus();
          break;
        }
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
        case "status":
        case "priority":
          if (activeKey !== null) {
            // The focus stays on this issue when the change moves it to another group.
            setFocused(activeKey);
            onEditField(activeKey, action === "status" ? "Status" : "Priority", document.getElementById(rowId(active)));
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
          scroller.current?.focus();
          break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    rows,
    activeKey,
    active,
    filters.text,
    onOpen,
    onEditField,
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
  ]);

  const { start, end } = visibleRange(offsets, scrollTop, viewport, OVERSCAN);
  const rendered: { row: Row; index: number }[] = [];
  for (let index = start; index < end; index++) {
    const row = rows[index];
    if (row) rendered.push({ row, index });
  }

  return (
    // Covered, not unmounted: `visibility: hidden` keeps the scroll and the row heights, and takes
    // the list out of the focus order and the accessibility tree.
    <section className={covered ? "issue-list covered" : "issue-list"} aria-label="Issue list">
      <div className="filters">
        <span className="search filter-text">
          <input
            ref={search}
            className="field"
            type="search"
            placeholder="Filter by title"
            aria-label="Filter by title"
            aria-keyshortcuts="/"
            value={filters.text}
            onChange={(e) => filter({ text: e.target.value })}
          />
          <kbd className="key search-key" aria-hidden="true">
            /
          </kbd>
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
        <DisplayMenu priorityIcons={priorityIcons} onPriorityIcons={onPriorityIcons} />
        <span className="secondary filter-count">
          {shown.length === issues.length ? `${issues.length}` : `${shown.length} of ${issues.length}`}
        </span>
      </div>

      <div
        ref={scroller}
        className="issue-scroller"
        role="listbox"
        aria-label="Issues"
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
                date={shortDate(row.item.issue.updated_at, now)}
                priorityIcons={priorityIcons}
                onFocus={() => setFocused(row.item.key)}
                onOpen={() => onOpen(row.item.key)}
              />
            ),
          )}
        </div>
      </div>
    </section>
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
  date: string;
  priorityIcons: PriorityIconsView;
  onFocus: () => void;
  onOpen: () => void;
}

function IssueRow({ id, item, group, position, total, top, active, date, priorityIcons, onFocus, onOpen }: RowProps) {
  const { issue, priority } = item;
  const assignees = issue.assignees.map((a) => a.login).join(", ");
  const note = writeNote(item.write);
  return (
    <div
      id={id}
      className={active ? "issue-row active" : "issue-row"}
      role="option"
      aria-selected={active}
      aria-label={`${item.key} ${issue.title}`}
      aria-description={note === null ? group : `${group}. ${note.text}`}
      aria-posinset={position}
      aria-setsize={total}
      data-key={item.key}
      style={{ top }}
      onClick={onFocus}
      onDoubleClick={onOpen}
    >
      <span
        className="priority-marker"
        title={priority ?? "No priority"}
        aria-label={priority ?? "No priority"}
      >
        <PriorityIcon level={item.level} style={priorityIcons} />
      </span>
      <span className="issue-number">
        {numberLabel(issue)}
      </span>
      <span className="issue-title">{issue.title}</span>
      {note !== null && <span className={`write-mark ${note.kind}`} title={note.text} aria-hidden="true" />}
      <span className="issue-date">{date}</span>
      {issue.assignees.length > 0 && (
        <span className="row-assignees" title={assignees} aria-label={`Assigned to ${assignees}`}>
          {issue.assignees.slice(0, ROW_AVATARS).map((a) => (
            <Avatar key={a.login} assignee={a} size={14} />
          ))}
        </span>
      )}
    </div>
  );
}
