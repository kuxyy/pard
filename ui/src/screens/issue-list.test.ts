import { test } from "node:test";
import assert from "node:assert/strict";

import type { IssueView } from "../ipc/bindings.ts";
import { loadStore, type ProjectItem } from "../store/store.ts";
import {
  buildRows,
  facets,
  filterIssues,
  focusIndex,
  listAction,
  listIssues,
  moveFocus,
  NO_FILTERS,
  NO_PRIORITY,
  priorityLevel,
  shortDate,
  statusTone,
  type ListIssue,
  type Row,
} from "./issue-list.ts";

function issue(number: number, extra: Partial<IssueView> = {}): IssueView {
  return {
    node_id: `I_${number}`,
    repo: "kuxyy/pard",
    number,
    title: `Issue ${number}`,
    body: "",
    state: "Open",
    labels: [],
    updated_at: "2026-12-09T00:00:00Z",
    sub_issues: [],
    blocked_by: [],
    ...extra,
  };
}

function item(number: number, project: string, fields: Record<string, string>): ProjectItem {
  return {
    node_id: `PVTI_${project}_${number}`,
    project_id: project,
    content_id: `I_${number}`,
    fields,
    updated_at: "2026-12-09T00:00:00Z",
  };
}

function listed(issue: IssueView, status: string | null = null, priority: string | null = null): ListIssue {
  return { issue, key: `${issue.repo}#${issue.number}`, status, priority };
}

const shape = (rows: Row[]) => rows.map((r) => (r.kind === "group" ? `[${r.name} ${r.count}]` : r.item.key));

test("an issue takes Status and Priority from the first chosen Project that holds it", () => {
  const store = loadStore({
    issues: [issue(1), issue(2), issue(3)],
    project_items: [
      item(1, "PVT_b", { Status: "Done", Priority: "P2" }),
      item(1, "PVT_a", { Status: "In progress", Priority: "P0" }),
      item(2, "PVT_b", { status: "Todo" }),
    ],
  });
  const issues = listIssues(store, ["PVT_a", "PVT_b"]);
  assert.deepEqual(
    issues.map((i) => [i.key, i.status, i.priority]),
    [
      ["kuxyy/pard#1", "In progress", "P0"],
      ["kuxyy/pard#2", "Todo", null],
      ["kuxyy/pard#3", null, null],
    ],
  );
  assert.equal(listIssues(store, ["PVT_b", "PVT_a"])[0]?.status, "Done");
});

test("groups follow the status order, hide empty ones and end with No status and Closed", () => {
  const rows = buildRows([
    listed(issue(1, { state: "Closed" })),
    listed(issue(2), "Done"),
    listed(issue(3)),
    listed(issue(4), "Todo"),
    listed(issue(5), "Waiting on design"),
    listed(issue(6), "In Progress"),
    listed(issue(7), "Backlog"),
    listed(issue(8, { state: "Closed" }), "Todo"),
  ]);
  assert.deepEqual(shape(rows), [
    "[Backlog 1]",
    "kuxyy/pard#7",
    "[Todo 2]",
    "kuxyy/pard#4",
    "kuxyy/pard#8",
    "[In Progress 1]",
    "kuxyy/pard#6",
    "[Done 1]",
    "kuxyy/pard#2",
    "[Waiting on design 1]",
    "kuxyy/pard#5",
    "[No status 1]",
    "kuxyy/pard#3",
    "[Closed 1]",
    "kuxyy/pard#1",
  ]);
});

test("inside a group the most recently updated issue comes first", () => {
  const rows = buildRows([
    listed(issue(1, { updated_at: "2026-12-01T00:00:00Z" }), "Todo"),
    listed(issue(2, { updated_at: "2026-12-05T00:00:00Z" }), "Todo"),
    listed(issue(10, { updated_at: "2026-12-01T00:00:00Z" }), "Todo"),
  ]);
  assert.deepEqual(shape(rows), ["[Todo 3]", "kuxyy/pard#2", "kuxyy/pard#1", "kuxyy/pard#10"]);
});

test("filters keep issues by title text ignoring case, label and priority", () => {
  const issues = [
    listed(issue(1, { title: "Fix the Sync loop", labels: ["bug"] }), "Todo", "P1"),
    listed(issue(2, { title: "Write docs", labels: ["docs", "bug"] }), "Todo", null),
    listed(issue(3, { title: "sync status bar" }), "Todo", "P1"),
  ];
  const keys = (f: Partial<typeof NO_FILTERS>) => filterIssues(issues, { ...NO_FILTERS, ...f }).map((i) => i.issue.number);
  assert.deepEqual(keys({}), [1, 2, 3]);
  assert.deepEqual(keys({ text: "  SYNC " }), [1, 3]);
  assert.deepEqual(keys({ label: "bug" }), [1, 2]);
  assert.deepEqual(keys({ priority: "P1" }), [1, 3]);
  assert.deepEqual(keys({ priority: NO_PRIORITY }), [2]);
  assert.deepEqual(keys({ text: "sync", label: "bug", priority: "P1" }), [1]);
  assert.deepEqual(keys({ text: "nothing" }), []);
});

test("facets list the labels by name and the priorities from urgent down", () => {
  const issues = [
    listed(issue(1, { labels: ["ui", "bug"] }), null, "Low"),
    listed(issue(2, { labels: ["bug"] }), null, "P0"),
    listed(issue(3), null, "Someday"),
    listed(issue(4), null, "High"),
  ];
  assert.deepEqual(facets(issues), { labels: ["bug", "ui"], priorities: ["P0", "High", "Low", "Someday"] });
});

test("priority values and status names map to the marker tokens", () => {
  assert.deepEqual(
    ["P0", "urgent", "P1", "High", "p2", "Medium", "P3", "low", "Someday", null].map(priorityLevel),
    ["urgent", "urgent", "high", "high", "medium", "medium", "low", "low", "none", "none"],
  );
  assert.deepEqual(
    ["Backlog", "Todo", "In progress", "In review", "Done", "Canceled", "Odd one", "No status", "Closed"].map(statusTone),
    ["backlog", "todo", "in-progress", "in-progress", "done", "canceled", "todo", "backlog", "done"],
  );
});

test("focus moves between issues, skips group headers and stops at the ends", () => {
  const rows = buildRows([listed(issue(1), "Todo"), listed(issue(2), "Done"), listed(issue(3), "Done")]);
  // [Todo] #1 [Done] #2 #3 (#2 and #3 tie on date, so by key)
  assert.equal(moveFocus(rows, null, 1), "kuxyy/pard#1");
  assert.equal(moveFocus(rows, "kuxyy/pard#1", 1), "kuxyy/pard#2");
  assert.equal(moveFocus(rows, "kuxyy/pard#2", -1), "kuxyy/pard#1");
  assert.equal(moveFocus(rows, "kuxyy/pard#1", -1), "kuxyy/pard#1");
  assert.equal(moveFocus(rows, "kuxyy/pard#3", 1), "kuxyy/pard#3");
  assert.equal(moveFocus(rows, "kuxyy/pard#99", 1), "kuxyy/pard#1");
  assert.equal(moveFocus([], null, 1), null);

  assert.equal(focusIndex(rows, "kuxyy/pard#2"), 3);
  assert.equal(focusIndex(rows, "gone#1"), 1);
  assert.equal(focusIndex(rows, null), 1);
});

test("letters move and open only outside fields; the text filter has its own Esc", () => {
  const key = (k: string, mods: Partial<{ ctrlKey: boolean }> = {}) => ({
    key: k,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    ...mods,
  });
  assert.deepEqual(
    ["j", "J", "ArrowDown", "k", "K", "ArrowUp", "Enter", "/", "x"].map((k) => listAction(key(k), null, "")),
    ["down", "down", "down", "up", "up", "up", "open", "search", null],
  );
  assert.equal(listAction(key("j", { ctrlKey: true }), null, ""), null);
  // Typing in the text filter.
  assert.equal(listAction(key("j"), "search", "pr"), null);
  assert.equal(listAction(key("/"), "search", "pr"), null);
  assert.equal(listAction(key("Escape"), "search", "pr"), "clear-search");
  assert.equal(listAction(key("Escape"), "search", ""), "leave");
  assert.equal(listAction(key("Enter"), "search", "pr"), "leave");
  assert.equal(listAction(key("ArrowDown"), "search", "pr"), "leave");
  // A filter menu keeps its own keys.
  assert.equal(listAction(key("j"), "control", ""), null);
  assert.equal(listAction(key("ArrowDown"), "control", ""), null);
  assert.equal(listAction(key("Escape"), "control", ""), "leave");
});

test("the date shows month and day, and the year only when it is not the current one", () => {
  const now = new Date("2026-12-10T12:00:00Z");
  assert.equal(shortDate("2026-12-09T00:00:00Z", now, "UTC"), "Dec 9");
  assert.equal(shortDate("2025-03-02T00:00:00Z", now, "UTC"), "Mar 2, 2025");
  assert.equal(shortDate("not a date", now, "UTC"), "");
});
