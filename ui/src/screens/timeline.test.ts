import { test } from "node:test";
import assert from "node:assert/strict";

import { issue, milestone, planned, planningStore, repoPlanning } from "../test/fixtures.ts";
import { listIssues } from "./issue-list.ts";
import { statusEntries } from "./planning.ts";
import {
  AXIS_REACH,
  axisFor,
  centerOf,
  dayOf,
  DAY_PX,
  isoOfDay,
  issueDue,
  LABEL_WIDTH,
  milestoneDues,
  milestoneMarks,
  monthTicks,
  NO_DATES,
  onAxis,
  scrollToDay,
  timelineRows,
  weekTicks,
  xOf,
} from "./timeline.ts";

const D = (iso: string): number => {
  const day = dayOf(iso);
  assert.ok(day !== null, `${iso} is a date`);
  return day;
};

test("a date or a timestamp is a day number counted in UTC, and anything else is none", () => {
  assert.equal(dayOf("1970-01-01"), 0);
  assert.equal(dayOf("1970-01-02T23:59:59Z"), 1);
  assert.equal(D("2026-12-20") - D("2026-12-13"), 7);
  assert.equal(dayOf("soon"), null);
  assert.equal(isoOfDay(D("2026-12-20")), "2026-12-20");
});

test("a day sits at its distance from the axis start times the zoom, a point in the middle of its day", () => {
  const axis = axisFor([D("2026-12-20")], D("2026-12-18"), "week");
  assert.equal(axis.dayPx, DAY_PX.week);
  assert.equal(xOf(axis, axis.startDay), 0);
  assert.equal(xOf(axis, axis.startDay + 10), 10 * DAY_PX.week);
  assert.equal(centerOf(axis, axis.startDay + 10), 10 * DAY_PX.week + DAY_PX.week / 2);
  assert.equal(axis.width, (axis.endDay - axis.startDay + 1) * DAY_PX.week);
});

test("the axis holds today and every date, starting on a Monday (weeks) or on the first (months)", () => {
  const week = axisFor([D("2026-11-03"), D("2027-01-20")], D("2026-12-18"), "week");
  assert.ok(week.startDay <= D("2026-11-03") - 14 && week.endDay >= D("2027-01-20") + 14);
  assert.equal(new Date(week.startDay * 86_400_000).getUTCDay(), 1);
  const month = axisFor([D("2026-11-03")], D("2026-12-18"), "month");
  assert.equal(isoOfDay(month.startDay).slice(8), "01");
  assert.ok(month.endDay >= D("2026-12-18") + 45);
  // Today alone, with no issue dated: still an axis around today.
  const bare = axisFor([], D("2026-12-18"), "week");
  assert.ok(bare.startDay < D("2026-12-18") && bare.endDay > D("2026-12-18"));
});

test("zooming changes only how wide a day is: the same date keeps its order, the month zoom is narrower", () => {
  const days = [D("2026-12-01"), D("2026-12-31")];
  const week = axisFor(days, D("2026-12-18"), "week");
  const month = axisFor(days, D("2026-12-18"), "month");
  assert.ok(month.dayPx < week.dayPx);
  assert.ok(xOf(month, days[1] as number) > xOf(month, days[0] as number));
});

test("ticks: a month label at every first, a day number at every Monday and none at the month zoom", () => {
  const week = axisFor([D("2026-12-20")], D("2026-12-18"), "week");
  const months = monthTicks(week);
  assert.ok(months.some((t) => t.label === "Dec 2026"));
  const dec = months.find((t) => t.label === "Dec 2026");
  assert.equal(dec?.x, xOf(week, D("2026-12-01")));
  const weeks = weekTicks(week);
  assert.ok(weeks.length >= 4);
  assert.ok(weeks.every((t, i) => i === 0 || t.x - (weeks[i - 1]?.x ?? 0) === 7 * DAY_PX.week));
  assert.deepEqual(weekTicks(axisFor([D("2026-12-20")], D("2026-12-18"), "month")), []);
});

test("scrolling to a day puts it in the middle of what the title column leaves visible", () => {
  const axis = axisFor([D("2027-03-01")], D("2026-12-18"), "week");
  const left = scrollToDay(axis, D("2026-12-18"), 1000);
  assert.equal(left, centerOf(axis, D("2026-12-18")) - (1000 - LABEL_WIDTH) / 2);
  assert.equal(scrollToDay(axis, axis.startDay, 1000), 0);
});

const repo = "kuxyy/pard";
const dated = () => {
  const issues = [
    planned(1, { status: ["Todo", "Planned"], milestone: [1, "Dec cycle"] }),
    planned(2, { status: ["Todo", "Planned"], milestone: [2, "No due"] }),
    planned(3, { status: ["In progress", "Started"], milestone: [1, "Dec cycle"] }),
    issue(4),
    planned(5, { status: ["Todo", "Planned"], milestone: [3, "Jan cycle"] }),
  ];
  const store = planningStore(
    issues,
    [repoPlanning(repo)],
    [milestone(repo, 1, "Dec cycle", "2026-12-20"), milestone(repo, 2, "No due"), milestone(repo, 3, "Jan cycle", "2027-01-15")],
  );
  return { store, items: listIssues(store), dues: milestoneDues(store) };
};

test("an issue sits on its milestone's due date; a milestone with no date, or none, gives it none", () => {
  const { items, dues } = dated();
  const by = (n: number) => items.find((i) => i.issue.number === n);
  assert.equal(issueDue(by(1) as never, dues)?.day, D("2026-12-20"));
  assert.equal(issueDue(by(5) as never, dues)?.day, D("2027-01-15"));
  assert.equal(issueDue(by(2) as never, dues), null);
  assert.equal(issueDue(by(4) as never, dues), null);
});

test("rows: the list's groups for the dated issues, then No dates last with every undated one", () => {
  const { store, items, dues } = dated();
  const entries = statusEntries(store, [repo], items.map((i) => i.issue));
  const rows = timelineRows(items, entries, dues);
  const shape = rows.map((r) => (r.kind === "group" ? `# ${r.name} ${r.count}` : `${r.group}:${r.item.issue.number}`));
  assert.deepEqual(shape.filter((s) => s.startsWith("#")), ["# Todo 2", "# In progress 1", `# ${NO_DATES} 2`]);
  assert.equal(shape.at(-3), `# ${NO_DATES} 2`);
  const undated = rows.flatMap((r) => (r.kind === "issue" && r.group === NO_DATES ? [r.item.issue.number] : []));
  assert.deepEqual(undated.sort(), [2, 4]);
  // Places run on through the whole list, so a screen reader's count is right.
  const positions = rows.flatMap((r) => (r.kind === "issue" ? [r.position] : []));
  assert.deepEqual(positions, [1, 2, 3, 4, 5]);
});

test("rows: no No dates group when every issue has a date, and a folded one keeps its count", () => {
  const { store, items, dues } = dated();
  const datedOnly = items.filter((i) => issueDue(i, dues) !== null);
  const entries = statusEntries(store, [repo], datedOnly.map((i) => i.issue));
  assert.ok(!timelineRows(datedOnly, entries, dues).some((r) => r.kind === "group" && r.name === NO_DATES));
  const folded = timelineRows(items, entries, dues, new Set([NO_DATES]));
  assert.deepEqual(folded.at(-1), { kind: "group", name: NO_DATES, count: 2, tone: "backlog" });
});

test("milestone marks: each dated milestone of the issues shown once, by date", () => {
  const { items, dues } = dated();
  assert.deepEqual(
    milestoneMarks(items, dues).map((m) => [m.title, isoOfDay(m.day)]),
    [["Dec cycle", "2026-12-20"], ["Jan cycle", "2027-01-15"]],
  );
  assert.deepEqual(milestoneMarks(items.filter((i) => i.issue.number === 4), dues), []);
});

test("the axis reaches a year back and two ahead; a date beyond sits pinned at the nearest edge", () => {
  const today = D("2026-12-18");
  const far = axisFor([D("1990-01-01"), D("2099-06-01")], today, "week");
  assert.ok(far.startDay >= today - AXIS_REACH.past - 30, "the start stays within a year and its padding");
  assert.ok(far.endDay <= today + AXIS_REACH.future + 30, "the end stays within two years and its padding");
  assert.deepEqual(onAxis(far, D("2099-06-01")), { day: far.endDay, beyond: "after" });
  assert.deepEqual(onAxis(far, D("1990-01-01")), { day: far.startDay, beyond: "before" });
  assert.deepEqual(onAxis(far, today), { day: today, beyond: null });
  // Dates within reach still set the axis as before.
  const near = axisFor([D("2027-03-01")], today, "week");
  assert.ok(near.endDay >= D("2027-03-01"));
});
