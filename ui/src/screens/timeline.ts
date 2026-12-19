// The Timeline view's math and rows (docs/design.md › Timeline): which day an issue sits on, the
// axis that holds them, and the rows grouped as the list groups them. Pure, so it is tested
// without a browser. An issue has no dates of its own on GitHub (ADR-0012: a cycle is a
// milestone), so the one date an issue has is its milestone's due date.

import type { Store } from "../store/store.ts";
import { buildRows, type ListIssue, type Row } from "./issue-list.ts";
import type { StatusEntry } from "./planning.ts";

export type TimelineScale = "week" | "month";

/** Pixels a day takes at each zoom. */
export const DAY_PX: Record<TimelineScale, number> = { week: 24, month: 6 };
/** The width of the title column, which stays in view while the axis scrolls sideways. */
export const LABEL_WIDTH = 280;
/** The axis header: months, weeks and milestone flags, 24 + 20 + 20 px. */
export const AXIS_HEIGHT = 64;
/** The group of the issues that sit on no date, always the last. */
export const NO_DATES = "No dates";

const MS_DAY = 86_400_000;
const NO_COLLAPSED: ReadonlySet<string> = new Set();

/** Days since 1970-01-01 of an ISO date (`2026-12-20`) or timestamp, read as UTC; `null` when it is neither. */
export function dayOf(iso: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(iso);
  if (m === null) return null;
  return Math.floor(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])) / MS_DAY);
}

/** The calendar day `date` falls on where the person is, as `dayOf` counts. */
export function dayOfDate(date: Date): number {
  return Math.floor(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / MS_DAY);
}

/** `2026-12-20` of a day number. */
export function isoOfDay(day: number): string {
  return new Date(day * MS_DAY).toISOString().slice(0, 10);
}

/** A milestone with a due date. */
export interface Due {
  title: string;
  day: number;
}

const dueKey = (repo: string, title: string): string => `${repo.toLowerCase()}\u0000${title.trim().toLowerCase()}`;

/** The due date of every milestone that has one, open or closed, by repository and title ignoring case. */
export function milestoneDues(store: Pick<Store, "milestones">): ReadonlyMap<string, Due> {
  const dues = new Map<string, Due>();
  for (const m of store.milestones.values()) {
    const day = m.due_on == null || m.due_on === "" ? null : dayOf(m.due_on);
    if (day !== null) dues.set(dueKey(m.repo, m.title), { title: m.title, day });
  }
  return dues;
}

/** The date an issue sits on: its milestone's due date, or `null`. */
export function issueDue(item: Pick<ListIssue, "issue" | "milestone">, dues: ReadonlyMap<string, Due>): Due | null {
  if (item.milestone === null) return null;
  return dues.get(dueKey(item.issue.repo, item.milestone)) ?? null;
}

/**
 * The rows: the list's groups holding the issues that have a date, then one `No dates` group with
 * the rest. Same `Row` as the list, so focus, selection and `J`/`K` work unchanged.
 */
export function timelineRows(
  issues: readonly ListIssue[],
  entries: readonly StatusEntry[],
  dues: ReadonlyMap<string, Due>,
  collapsed: ReadonlySet<string> = NO_COLLAPSED,
): Row[] {
  const dated: ListIssue[] = [];
  const undated: ListIssue[] = [];
  for (const item of issues) (issueDue(item, dues) === null ? undated : dated).push(item);
  const rows = buildRows(dated, entries, collapsed);
  if (undated.length === 0) return rows;
  undated.sort((a, b) => (a.issue.updated_at < b.issue.updated_at ? 1 : a.issue.updated_at > b.issue.updated_at ? -1 : 0));
  rows.push({ kind: "group", name: NO_DATES, count: undated.length, tone: "backlog" });
  if (collapsed.has(NO_DATES)) return rows;
  let position = dated.length;
  for (const item of undated) rows.push({ kind: "issue", item, group: NO_DATES, position: ++position, tone: "backlog" });
  return rows;
}

/** The days the axis covers and how wide each is. */
export interface Axis {
  startDay: number;
  endDay: number;
  dayPx: number;
  /** `(endDay - startDay + 1) * dayPx`. */
  width: number;
  scale: TimelineScale;
}

/** The Monday on or before `day` (1970-01-01 was a Thursday). */
function mondayOnOrBefore(day: number): number {
  return day - ((((day + 3) % 7) + 7) % 7);
}

function monthStartOnOrBefore(day: number): number {
  const d = new Date(day * MS_DAY);
  return Math.floor(Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), 1) / MS_DAY);
}

/**
 * How far the axis reaches from today, in days: a year back and two ahead (owner, 2026-12-18). A
 * date further out sits pinned at the axis's edge (`onAxis`), still worded with its own date.
 */
export const AXIS_REACH = { past: 365, future: 730 } as const;

/** The axis that holds every day in `days` and `today`, with room on both sides, within `AXIS_REACH`. */
export function axisFor(days: readonly number[], today: number, scale: TimelineScale): Axis {
  let min = today;
  let max = today;
  for (const day of days) {
    if (day < min) min = day;
    if (day > max) max = day;
  }
  min = Math.max(min, today - AXIS_REACH.past);
  max = Math.min(max, today + AXIS_REACH.future);
  const pad = scale === "week" ? 14 : 45;
  const startDay = scale === "week" ? mondayOnOrBefore(min - pad) : monthStartOnOrBefore(min - pad);
  const endDay = max + pad;
  const dayPx = DAY_PX[scale];
  return { startDay, endDay, dayPx, width: (endDay - startDay + 1) * dayPx, scale };
}

/** Where `day` is drawn: itself when the axis holds it, else the axis's nearest edge. */
export function onAxis(axis: Axis, day: number): { day: number; beyond: "before" | "after" | null } {
  if (day < axis.startDay) return { day: axis.startDay, beyond: "before" };
  if (day > axis.endDay) return { day: axis.endDay, beyond: "after" };
  return { day, beyond: null };
}

/** Where a day starts, in px from the axis's left edge. */
export function xOf(axis: Axis, day: number): number {
  return (day - axis.startDay) * axis.dayPx;
}

/** The middle of a day: where a point sits. */
export function centerOf(axis: Axis, day: number): number {
  return xOf(axis, day) + axis.dayPx / 2;
}

export interface Tick {
  x: number;
  label: string;
}

const MONTH = new Intl.DateTimeFormat("en", { month: "short", year: "numeric", timeZone: "UTC" });
const DAY = new Intl.DateTimeFormat("en", { day: "numeric", timeZone: "UTC" });

/** The month labels, at each first of the month the axis holds. */
export function monthTicks(axis: Axis): Tick[] {
  const ticks: Tick[] = [];
  for (let day = monthStartOnOrBefore(axis.startDay); day <= axis.endDay; day = monthStartOnOrBefore(day + 32)) {
    if (day >= axis.startDay) ticks.push({ x: xOf(axis, day), label: MONTH.format(new Date(day * MS_DAY)) });
  }
  return ticks;
}

/** The day number of each Monday, at the week zoom; none at the month zoom. */
export function weekTicks(axis: Axis): Tick[] {
  if (axis.scale !== "week") return [];
  const ticks: Tick[] = [];
  for (let day = mondayOnOrBefore(axis.startDay); day <= axis.endDay; day += 7) {
    if (day >= axis.startDay) ticks.push({ x: xOf(axis, day), label: DAY.format(new Date(day * MS_DAY)) });
  }
  return ticks;
}

/** The milestones the issues shown sit on, by date then title, each once. */
export function milestoneMarks(issues: readonly ListIssue[], dues: ReadonlyMap<string, Due>): Due[] {
  const seen = new Map<string, Due>();
  for (const item of issues) {
    const due = issueDue(item, dues);
    if (due !== null) seen.set(`${due.day}\u0000${due.title.toLowerCase()}`, due);
  }
  return [...seen.values()].sort((a, b) => a.day - b.day || a.title.localeCompare(b.title));
}

/** The `scrollLeft` that puts `day` in the middle of the part of the axis the title column leaves visible. */
export function scrollToDay(axis: Axis, day: number, viewportWidth: number): number {
  return Math.max(centerOf(axis, day) - (viewportWidth - LABEL_WIDTH) / 2, 0);
}
