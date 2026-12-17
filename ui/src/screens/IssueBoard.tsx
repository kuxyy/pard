import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type ReactNode,
  type RefObject,
  type UIEvent,
} from "react";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import type { Store } from "../store/store.ts";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { StatusIcon } from "../icons/StatusIcon.tsx";
import { labelColor } from "./issue-detail.ts";
import { Avatar } from "./Avatar.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { writeNote } from "./field-edit.ts";
import { numberLabel, shortDate, type LinkedPr, type ListIssue } from "./issue-list.ts";
import { PrStateChip } from "./PrStateChip.tsx";
import { summarizePrState } from "./pr-state.ts";
import { revealScroll, rowOffsets, visibleRange } from "./virtual-window.ts";
import {
  BOARD_CARD_STRIDE,
  BOARD_CARD_HEIGHT,
  dropDisposition,
  type BoardColumn,
} from "./board.ts";
import { Tooltip } from "./Tooltip.tsx";
import { SelectionHint, type SelectionLine } from "./SelectionHint.tsx";

/** Cards rendered above and below each column's viewport, so scrolling shows no gap. */
const CARD_OVERSCAN = 4;
const CARD_AVATARS = 3;
const CARD_LABELS = 2;
const NO_PRS: readonly LinkedPr[] = [];

interface BoardProps {
  boardRef: RefObject<HTMLDivElement | null>;
  store: Store;
  columns: readonly BoardColumn[];
  effectiveProjectOrder: readonly string[];
  activeKey: string | null;
  selectedKeys: readonly string[];
  selectedSet: ReadonlySet<string>;
  selectionLines: readonly SelectionLine[];
  ambiguous: ReadonlySet<string>;
  showProjectOrigin: boolean;
  hasAnyIssues: boolean;
  hasShownIssues: boolean;
  empty: ReactNode;
  now: Date;
  priorityIcons: PriorityIconsView;
  /** Height covered at the bottom of each column by the selection pill, or 0. */
  bottomRoom: number;
  onFocus: (key: string) => void;
  onToggle: (key: string, shift: boolean) => void;
  onRangeSelect: (key: string) => void;
  onOpen: (key: string) => void;
  /** The pull requests that close each issue, by its node id, and opening one from its chip. */
  linkedPrs: ReadonlyMap<string, readonly LinkedPr[]>;
  onOpenPr: ((key: string, checks: boolean) => void) | undefined;
  onMenu: (key: string, pointer: { x: number; y: number }) => void;
  onDropColumn: (keys: string[], column: BoardColumn, primaryKey: string, anchor: Element | null) => void;
}

/** Deterministic DOM id for a card, used by `aria-activedescendant` and field menu anchoring. */
export function boardCardId(key: string): string {
  return `board-card-${key.replace(/[^a-zA-Z0-9_-]/g, "_")}`;
}

/**
 * Status board rendered inside `IssueList`: columns by Project status, per-column virtualization,
 * shared focus and selection, keyboard navigation and guarded drag-and-drop.
 */
export function IssueBoard({
  boardRef,
  store,
  columns,
  effectiveProjectOrder,
  activeKey,
  selectedKeys,
  selectedSet,
  selectionLines,
  ambiguous,
  showProjectOrigin,
  hasAnyIssues,
  hasShownIssues,
  empty,
  now,
  priorityIcons,
  onFocus,
  onToggle,
  onRangeSelect,
  onOpen,
  linkedPrs,
  onOpenPr,
  onMenu,
  onDropColumn,
  bottomRoom,
}: BoardProps) {
  const [dragging, setDragging] = useState<{ keys: string[]; primaryKey: string } | null>(null);
  const [over, setOver] = useState<{ column: string; state: "valid" | "invalid" } | null>(null);

  if (!hasAnyIssues) {
    return (
      <div ref={boardRef} className="board" role="listbox" aria-label="Issues board" tabIndex={0}>
        {empty}
      </div>
    );
  }

  if (!hasShownIssues) {
    return (
      <div ref={boardRef} className="board" role="listbox" aria-label="Issues board" tabIndex={0}>
        <EmptyState title="No matches" text="No issues match the filters." />
      </div>
    );
  }

  const startDrag = (key: string, e: DragEvent<HTMLDivElement>) => {
    const keys = selectedSet.has(key) ? [...selectedKeys] : [key];
    setDragging({ keys, primaryKey: key });
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", key);
  };

  const endDrag = () => {
    setDragging(null);
    setOver(null);
  };

  const resolveDragKeys = (e: DragEvent<HTMLElement>): { keys: string[]; primaryKey: string } | null => {
    if (dragging !== null) return dragging;
    const key = e.dataTransfer.getData("text/plain").trim();
    if (key === "") return null;
    return { keys: selectedSet.has(key) ? [...selectedKeys] : [key], primaryKey: key };
  };

  return (
    <div
      ref={boardRef}
      className="board"
      role="listbox"
      aria-label="Issues board"
      aria-multiselectable={selectedKeys.length > 0}
      tabIndex={0}
      aria-activedescendant={activeKey !== null ? boardCardId(activeKey) : undefined}
    >
      {columns.map((col) => {
        const dropState = over?.column === col.name ? over.state : null;
        return (
          <BoardColumnView
            key={col.name}
            column={col}
            activeKey={activeKey}
            selectedSet={selectedSet}
            selectionLines={selectionLines}
            draggingKeys={dragging ? new Set(dragging.keys) : null}
            dropState={dropState}
            ambiguous={ambiguous}
            showProjectOrigin={showProjectOrigin}
            now={now}
            bottomRoom={bottomRoom}
            priorityIcons={priorityIcons}
            onFocus={onFocus}
            onToggle={onToggle}
            onRangeSelect={onRangeSelect}
            onOpen={onOpen}
            linkedPrs={linkedPrs}
            onOpenPr={onOpenPr}
            onMenu={onMenu}
            onDragStartCard={startDrag}
            onDragEndCard={endDrag}
            onDragOverCol={(e) => {
              const payload = resolveDragKeys(e);
              if (payload === null) return;
              const disposition = dropDisposition(store, payload.keys, col, effectiveProjectOrder);
              if (disposition === "noop") {
                if (over?.column === col.name) setOver(null);
                return;
              }
              e.preventDefault();
              e.dataTransfer.dropEffect = "move";
              if (over?.column !== col.name || over.state !== disposition) {
                setOver({ column: col.name, state: disposition });
              }
            }}
            onDragLeaveCol={(e) => {
              if (!e.currentTarget.contains(e.relatedTarget as Node | null) && over?.column === col.name) {
                setOver(null);
              }
            }}
            onDropCol={(e) => {
              e.preventDefault();
              const payload = resolveDragKeys(e);
              setDragging(null);
              setOver(null);
              if (payload === null) return;
              onDropColumn(payload.keys, col, payload.primaryKey, e.currentTarget);
            }}
          />
        );
      })}
    </div>
  );
}

interface ColumnViewProps {
  selectionLines: readonly SelectionLine[];
  column: BoardColumn;
  activeKey: string | null;
  selectedSet: ReadonlySet<string>;
  draggingKeys: ReadonlySet<string> | null;
  dropState: "valid" | "invalid" | null;
  ambiguous: ReadonlySet<string>;
  showProjectOrigin: boolean;
  now: Date;
  priorityIcons: PriorityIconsView;
  bottomRoom: number;
  onFocus: (key: string) => void;
  onToggle: (key: string, shift: boolean) => void;
  onRangeSelect: (key: string) => void;
  onOpen: (key: string) => void;
  linkedPrs: ReadonlyMap<string, readonly LinkedPr[]>;
  onOpenPr: ((key: string, checks: boolean) => void) | undefined;
  onMenu: (key: string, pointer: { x: number; y: number }) => void;
  onDragStartCard: (key: string, e: DragEvent<HTMLDivElement>) => void;
  onDragEndCard: () => void;
  onDragOverCol: (e: DragEvent<HTMLElement>) => void;
  onDragLeaveCol: (e: DragEvent<HTMLElement>) => void;
  onDropCol: (e: DragEvent<HTMLElement>) => void;
}

function BoardColumnView({
  selectionLines,
  column,
  activeKey,
  selectedSet,
  draggingKeys,
  dropState,
  ambiguous,
  showProjectOrigin,
  now,
  priorityIcons,
  onFocus,
  onToggle,
  onRangeSelect,
  onOpen,
  linkedPrs,
  onOpenPr,
  onMenu,
  onDragStartCard,
  onDragEndCard,
  onDragOverCol,
  onDragLeaveCol,
  onDropCol,
  bottomRoom,
}: ColumnViewProps) {
  const colRef = useRef<HTMLElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState(0);

  useLayoutEffect(() => {
    const el = bodyRef.current;
    if (!el) return;
    const measure = () => setViewport(el.clientHeight);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const offsets = useMemo(
    () => rowOffsets(column.items.map(() => BOARD_CARD_STRIDE)),
    [column.items],
  );

  const activeIndex = activeKey === null ? -1 : column.items.findIndex((i) => i.key === activeKey);

  // Keep the focused card visible vertically in its column and horizontally in the board.
  // The pill appearing over it counts as well as a focus change.
  const [revealed, setRevealed] = useState<{ key: string | null; room: number }>({ key: null, room: 0 });
  if (viewport > 0 && activeIndex >= 0 && (activeKey !== revealed.key || bottomRoom !== revealed.room)) {
    setRevealed({ key: activeKey, room: bottomRoom });
    const top = revealScroll(offsets, activeIndex, activeIndex, scrollTop, viewport - bottomRoom);
    if (top !== scrollTop) setScrollTop(top);
  } else if (activeIndex === -1 && revealed.key !== null) {
    setRevealed({ key: null, room: bottomRoom });
  }

  useLayoutEffect(() => {
    const el = bodyRef.current;
    if (el && el.scrollTop !== scrollTop) el.scrollTop = scrollTop;
  }, [scrollTop]);

  useEffect(() => {
    if (activeIndex >= 0) {
      colRef.current?.scrollIntoView({ inline: "nearest", block: "nearest" });
    }
  }, [activeIndex, activeKey]);

  const { start, end } = visibleRange(offsets, scrollTop, viewport, CARD_OVERSCAN);
  const rendered: { item: ListIssue; index: number }[] = [];
  for (let index = start; index < end; index++) {
    const item = column.items[index];
    if (item) rendered.push({ item, index });
  }

  const dropClass = dropState === "valid" ? " drop-valid" : dropState === "invalid" ? " drop-invalid" : "";

  return (
    <section
      ref={colRef}
      className={`board-col${dropClass}`}
      aria-label={column.name}
      data-column={column.name}
      data-droppable={column.droppable ? "true" : "false"}
      data-drop={dropState ?? undefined}
      onDragOver={onDragOverCol}
      onDragLeave={onDragLeaveCol}
      onDrop={onDropCol}
    >
      <header className="board-col-head">
        <StatusIcon tone={column.tone} />
        <span className="board-col-name">{column.name}</span>
        <span className="board-col-count">{column.items.length}</span>
      </header>
      <div
        ref={bodyRef}
        className="board-col-body"
        onScroll={(e: UIEvent<HTMLDivElement>) => setScrollTop(e.currentTarget.scrollTop)}
      >
        {column.items.length === 0 ? (
          column.droppable && (
            <div className="board-col-empty" aria-hidden="true">
              <span>Drop an issue here</span>
            </div>
          )
        ) : (
          <div className="board-col-cards" style={{ height: offsets[column.items.length] ?? 0 }}>
            {rendered.map(({ item, index }) => (
              <BoardCard
                key={item.key}
                item={item}
                columnName={column.name}
                top={offsets[index] ?? 0}
                active={item.key === activeKey}
                checked={selectedSet.has(item.key)}
                selectionLines={selectionLines}
                selecting={selectedSet.size > 0}
                dragging={draggingKeys?.has(item.key) ?? false}
                disambiguateRepo={ambiguous.has(item.issue.repo)}
                showProjectOrigin={showProjectOrigin}
                date={shortDate(item.issue.updated_at, now)}
                priorityIcons={priorityIcons}
                onFocus={() => onFocus(item.key)}
                onToggle={(shift) => onToggle(item.key, shift)}
                onRangeSelect={() => onRangeSelect(item.key)}
                onOpen={() => onOpen(item.key)}
                prs={linkedPrs.get(item.issue.node_id) ?? NO_PRS}
                onOpenPr={onOpenPr}
                onMenu={(pointer) => onMenu(item.key, pointer)}
                onDragStart={(e) => onDragStartCard(item.key, e)}
                onDragEnd={onDragEndCard}
              />
            ))}
          </div>
        )}
      </div>
    </section>
  );
}

interface CardProps {
  selectionLines: readonly SelectionLine[];
  item: ListIssue;
  columnName: string;
  top: number;
  active: boolean;
  checked: boolean;
  selecting: boolean;
  dragging: boolean;
  disambiguateRepo: boolean;
  showProjectOrigin: boolean;
  date: string;
  priorityIcons: PriorityIconsView;
  onFocus: () => void;
  onToggle: (shift: boolean) => void;
  onRangeSelect: () => void;
  onOpen: () => void;
  prs: readonly LinkedPr[];
  onOpenPr: ((key: string, checks: boolean) => void) | undefined;
  onMenu: (pointer: { x: number; y: number }) => void;
  onDragStart: (e: DragEvent<HTMLDivElement>) => void;
  onDragEnd: () => void;
}

function BoardCard({
  selectionLines,
  item,
  columnName,
  top,
  active,
  checked,
  selecting,
  dragging,
  disambiguateRepo,
  showProjectOrigin,
  date,
  priorityIcons,
  onFocus,
  onToggle,
  onRangeSelect,
  onOpen,
  prs,
  onOpenPr,
  onMenu,
  onDragStart,
  onDragEnd,
}: CardProps) {
  const { issue, priority } = item;
  const assignees = issue.assignees.map((a) => a.login).join(", ");
  const note = writeNote(item.write);
  const labelNames = issue.labels.slice(0, CARD_LABELS);
  const prState = summarizePrState(prs);
  const labels = issue.labels.length > 0 ? `Labels: ${issue.labels.map((l) => l.name).join(", ")}` : null;
  const description = [columnName, prState?.description, labels, note?.text].filter(Boolean).join(". ");

  return (
    <SelectionHint lines={selectionLines} checked={checked}>
      {(hint) => (
        <div
          id={boardCardId(item.key)}
          className={`board-card${active ? " active" : ""}${checked ? " checked" : ""}${dragging ? " dragging" : ""}`}
          role="option"
          aria-selected={selecting ? checked : active}
          aria-label={`${item.key} ${issue.title}`}
          aria-description={description}
          data-key={item.key}
          data-checked={checked ? "true" : undefined}
          style={{ top, height: BOARD_CARD_HEIGHT }}
          draggable
          {...hint}
          onDragStart={onDragStart}
          onDragEnd={onDragEnd}
          onMouseDown={(e) => {
            if (e.shiftKey) e.preventDefault();
          }}
          onClick={(e) => {
            if (e.target instanceof Element && e.target.closest(".board-card-check")) {
              onToggle(e.shiftKey);
            } else if (e.shiftKey) {
              e.preventDefault();
              onRangeSelect();
            } else {
              onFocus();
            }
          }}
          onDoubleClick={(e) => {
            if (!(e.target instanceof Element && e.target.closest(".board-card-check"))) onOpen();
          }}
          onContextMenu={(e) => {
            e.preventDefault();
            onMenu({ x: e.clientX, y: e.clientY });
          }}
        >
          <div className="board-card-top">
            <span aria-hidden="true" className={`board-card-check checkbox${checked ? " checked" : ""}`} />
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
                <span className="board-card-number id" data-own-hint {...trigger}>
                  {numberLabel(issue, disambiguateRepo)}
                </span>
              )}
            </Tooltip>
            {note !== null && <Tooltip label={note.text}>
              {(trigger) => (
                <span className={`write-mark ${note.kind}`} aria-hidden="true" data-own-hint {...trigger} />
              )}
            </Tooltip>}
            <span className="spacer" />
            {issue.assignees.length > 0 && (
              <Tooltip label={assignees}>
                {(trigger) => (
                  <span className="row-assignees" aria-label={`Assigned to ${assignees}`} data-own-hint {...trigger}>
                    {issue.assignees.slice(0, CARD_AVATARS).map((a) => (
                      <Avatar key={a.login} assignee={a} />
                    ))}
                  </span>
                )}
              </Tooltip>
            )}
          </div>

          <Tooltip label={issue.title} truncated>
            {(trigger) => (
              <div className="board-card-title" data-own-hint="truncated" {...trigger}>{issue.title}</div>
            )}
          </Tooltip>

          <div className="board-card-foot">
            {prState !== null && <PrStateChip summary={prState} onOpen={onOpenPr} />}
            {showProjectOrigin && item.projectTitle !== null && (
              <Tooltip label={`Project: ${item.projectTitle}`}>
                {(trigger) => (
                  <span className="pill origin-project" data-own-hint {...trigger}>
                    <span className="pill-text">{item.projectTitle}</span>
                  </span>
                )}
              </Tooltip>
            )}
            {labelNames.length > 0 && (
              <Tooltip lines={issue.labels.map((l) => ({ label: l.name }))}>
                {(trigger) => (
                  <span className="board-card-labels" data-own-hint {...trigger}>
                    <span className="board-card-label-line">
                      {labelNames.map((l) => (
                        <span key={l.name} className="pill board-card-label">
                          <span className="label-dot" aria-hidden="true"
                            style={{ backgroundColor: labelColor(l.color) ?? "var(--text-muted)" }} />
                          <span className="pill-text">{l.name}</span>
                        </span>
                      ))}
                    </span>
                  </span>
                )}
              </Tooltip>
            )}
            <span className="board-card-date">{date}</span>
          </div>
        </div>
      )}
    </SelectionHint>
  );
}
