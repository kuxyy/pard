import type { PriorityIconsView } from "../ipc/bindings.ts";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { StatusIcon } from "../icons/StatusIcon.tsx";
import { numberLabel, type ListIssue } from "./issue-list.ts";
import { dueText, type StatusTone } from "./planning.ts";
import { Tooltip } from "./Tooltip.tsx";
import {
  centerOf,
  onAxis,
  isoOfDay,
  LABEL_WIDTH,
  monthTicks,
  weekTicks,
  xOf,
  type Axis,
  type Due,
  type TimelineScale,
} from "./timeline.ts";
import "./IssueTimeline.css";

interface HeaderProps {
  axis: Axis;
  /** Today, as a day number. */
  today: number;
  marks: readonly Due[];
  scale: TimelineScale;
  onScale: (scale: TimelineScale) => void;
  onToday: () => void;
}

/**
 * The axis, sticky at the top of the scroller: the title column's corner with the zoom and
 * `Today`, then months, weeks (at the week zoom) and the milestones' flags along the dates.
 */
export function TimelineHeader({ axis, today, marks, scale, onScale, onToday }: HeaderProps) {
  const months = monthTicks(axis);
  const weeks = weekTicks(axis);
  return (
    <div className="tl-header" style={{ width: LABEL_WIDTH + axis.width }}>
      <div className="tl-corner" style={{ width: LABEL_WIDTH }}>
        <div className="view-switch" role="group" aria-label="Zoom">
          {(["week", "month"] as const).map((id) => (
            <button
              key={id}
              type="button"
              className={`view-switch-btn${scale === id ? " active" : ""}`}
              aria-pressed={scale === id}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => onScale(id)}
            >
              {id === "week" ? "Weeks" : "Months"}
            </button>
          ))}
        </div>
        <button type="button" className="tl-today-button" onMouseDown={(e) => e.preventDefault()} onClick={onToday}>
          Today
        </button>
      </div>
      <div className="tl-axis" style={{ left: LABEL_WIDTH, width: axis.width }}>
        {months.map((t) => (
          <span key={`m${t.x}`} className="tl-month" style={{ left: t.x }}>
            {t.label}
          </span>
        ))}
        {weeks.map((t) => (
          <span key={`w${t.x}`} className="tl-week num" style={{ left: t.x }}>
            {t.label}
          </span>
        ))}
        <span className="tl-today-chip" style={{ left: centerOf(axis, today) }}>
          Today
        </span>
        {marks.map((m, i) => {
          const next = marks[i + 1];
          const x = centerOf(axis, m.day);
          return (
            <Tooltip key={`${m.day}${m.title}`} label={`${m.title} · ${isoOfDay(m.day)}`}>
              {(trigger) => (
                <span
                  className="tl-flag"
                  style={{ left: x, maxWidth: next === undefined ? undefined : Math.max(centerOf(axis, next.day) - x - 8, 16) }}
                  {...trigger}
                >
                  <span className="tl-flag-mark" aria-hidden="true" />
                  <span className="tl-flag-text">{m.title}</span>
                </span>
              )}
            </Tooltip>
          );
        })}
      </div>
    </div>
  );
}

/** The vertical lines through the rows: the milestones' dates, and today. */
export function TimelineGuides({ axis, today, marks }: { axis: Axis; today: number; marks: readonly Due[] }) {
  return (
    <div className="tl-guides" aria-hidden="true">
      {marks.map((m) => (
        <span key={`${m.day}${m.title}`} className="tl-guide" style={{ left: LABEL_WIDTH + centerOf(axis, m.day) }} />
      ))}
      <span className="tl-today-line" data-testid="timeline-today" style={{ left: LABEL_WIDTH + centerOf(axis, today) }} />
    </div>
  );
}

interface RowProps {
  id: string;
  item: ListIssue;
  group: string;
  tone: StatusTone;
  position: number;
  total: number;
  top: number;
  active: boolean;
  checked: boolean;
  selecting: boolean;
  disambiguateRepo: boolean;
  axis: Axis;
  /** The date the issue sits on, or `null` in the `No dates` group. */
  due: Due | null;
  today: number;
  now: Date;
  priorityIcons: PriorityIconsView;
  onFocus: () => void;
  onToggle: (shift: boolean) => void;
  onRangeSelect: () => void;
  onOpen: () => void;
  onMenu: (pointer: { x: number; y: number }) => void;
}

/** An issue's row: its title in the column that stays, and a point on its date along the axis. */
export function TimelineRow({
  id,
  item,
  group,
  tone,
  position,
  total,
  top,
  active,
  checked,
  selecting,
  disambiguateRepo,
  axis,
  due,
  today,
  now,
  priorityIcons,
  onFocus,
  onToggle,
  onRangeSelect,
  onOpen,
  onMenu,
}: RowProps) {
  const { issue } = item;
  const dueIso = due === null ? null : isoOfDay(due.day);
  const dueWords = dueIso === null ? null : dueText(dueIso, now);
  const state = issue.state === "Closed" ? "closed" : due !== null && due.day < today ? "overdue" : "open";
  const placed = due === null ? null : onAxis(axis, due.day);
  return (
    <div
      id={id}
      className={`issue-row timeline-row${active ? " active" : ""}${checked ? " checked" : ""}`}
      role="option"
      aria-selected={selecting ? checked : active}
      aria-label={`${item.key} ${issue.title}`}
      aria-description={[group, due === null ? null : `${due.title}, ${dueWords ?? ""}`].filter(Boolean).join(". ")}
      aria-posinset={position}
      aria-setsize={total}
      data-key={item.key}
      data-checked={checked ? "true" : undefined}
      style={{ top }}
      onMouseDown={(e) => {
        if (e.shiftKey) e.preventDefault();
      }}
      onClick={(e) => {
        if (e.target instanceof Element && e.target.closest(".row-check")) onToggle(e.shiftKey);
        else if (e.shiftKey) {
          e.preventDefault();
          onRangeSelect();
        } else onFocus();
      }}
      onDoubleClick={(e) => {
        if (!(e.target instanceof Element && e.target.closest(".row-check"))) onOpen();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu({ x: e.clientX, y: e.clientY });
      }}
    >
      <div className="tl-label" style={{ width: LABEL_WIDTH }}>
        <span className={`row-check checkbox${checked ? " checked" : ""}`} aria-hidden="true" />
        <span className="priority-marker" aria-hidden="true">
          <PriorityIcon level={item.level} style={priorityIcons} />
        </span>
        <span className="issue-number id">{numberLabel(issue, disambiguateRepo)}</span>
        <span className="row-status" aria-hidden="true">
          <StatusIcon tone={tone} />
        </span>
        <Tooltip label={issue.title} truncated>
          {(trigger) => (
            <span className="issue-title" data-own-hint="truncated" {...trigger}>
              {issue.title}
            </span>
          )}
        </Tooltip>
      </div>
      <div className="tl-track" style={{ width: axis.width }}>
        {due !== null && dueWords !== null && (
          <Tooltip label={`${due.title} · ${dueWords}`}>
            {(trigger) => (
              <span
                className={`tl-point ${state}${placed?.beyond ? ` beyond-${placed.beyond}` : ""}`}
                data-testid="timeline-point"
                data-day={dueIso}
                style={{ left: xOf(axis, placed?.day ?? due.day), width: axis.dayPx }}
                {...trigger}
              >
                <span className="tl-dot" />
                <span className="tl-point-text">{dueWords}</span>
              </span>
            )}
          </Tooltip>
        )}
      </div>
    </div>
  );
}
