import { test } from "node:test";
import assert from "node:assert/strict";

import { planned, planningStore, pullRequest, repoPlanning, issue } from "../test/fixtures.ts";
import type { Issue } from "../store/store.ts";
import {
  ambiguousRepos,
  buildRows,
  facets,
  filterIssues,
  focusIndex,
  holdWritten,
  linkedPrsByIssue,
  listAction,
  listIssues,
  moveFocus,
  neighbour,
  NO_FILTERS,
  NO_HELD,
  NO_MILESTONE,
  NO_PRIORITY,
  numberLabel,
  numberWidth,
  rowLabels,
  shortDate,
  type ListIssue,
  type Row,
  clickOpens,
} from "./issue-list.ts";
import { statusEntries } from "./planning.ts";

/** An issue as the list shows it, with the status, priority and milestone it has. */
function listed(
  issue: Issue,
  status: string | null = null,
  priority: string | null = null,
  milestone: string | null = null,
): ListIssue {
  return {
    issue,
    key: `${issue.repo}#${issue.number}`,
    status,
    category: null,
    priority,
    effort: null,
    milestone,
    level: "none",
    write: null,
  };
}

const label = (name: string) => ({ name, color: "d73a4a" });

const shape = (rows: Row[]) => rows.map((r) => (r.kind === "group" ? `[${r.name} ${r.count}]` : r.item.key));

test("an issue's linked pull requests are those whose closing issues name it, open ones first", () => {
  const prs = new Map(
    [
      pullRequest(7, { closing_issue_ids: ["I_1"], state: "merged" }),
      pullRequest(9, { closing_issue_ids: ["I_1", "I_2"] }),
      pullRequest(3, { closing_issue_ids: ["I_1"], is_draft: true }),
      pullRequest(4, { closing_issue_ids: ["I_2"], state: "closed" }),
      pullRequest(5, { closing_issue_ids: [] }),
    ].map((pr) => [pr.node_id, pr]),
  );
  const linked = linkedPrsByIssue(prs);
  assert.deepEqual(
    linked.get("I_1")?.map((pr) => [pr.key, pr.state]),
    [
      ["kuxyy/pard#9", "open"],
      ["kuxyy/pard#3", "draft"],
      ["kuxyy/pard#7", "merged"],
    ],
  );
  assert.deepEqual(
    linked.get("I_2")?.map((pr) => [pr.number, pr.state, pr.title]),
    [
      [9, "open", "PR 9"],
      [4, "closed", "PR 4"],
    ],
  );
  assert.equal(linked.get("I_3"), undefined);
  assert.equal(linkedPrsByIssue(new Map()).size, 0);
});

test("a row shows at most a few label pills and counts the rest", () => {
  const labels = ["a", "b", "c", "d", "e"].map(label);
  assert.deepEqual(rowLabels(labels, 3), { shown: labels.slice(0, 3), more: 2 });
  assert.deepEqual(rowLabels(labels.slice(0, 2), 3), { shown: labels.slice(0, 2), more: 0 });
  assert.deepEqual(rowLabels([], 3), { shown: [], more: 0 });
});

test("the number column fits the longest short key, without the owner", () => {
  assert.equal(numberLabel({ repo: "acme/elsewhere", number: 9 }), "elsewhere#9");
  const issues = [listed(issue(1)), listed({ ...issue(12), repo: "acme/elsewhere" })];
  assert.equal(numberWidth(issues), "elsewhere#12".length);
  assert.equal(numberWidth([]), 0);
});

test("inside a group the most recently updated issue comes first", () => {
  const rows = buildRows([
    listed(issue(1, { updated_at: "2026-12-01T00:00:00Z" }), "Todo"),
    listed(issue(2, { updated_at: "2026-12-05T00:00:00Z" }), "Todo"),
    listed(issue(10, { updated_at: "2026-12-01T00:00:00Z" }), "Todo"),
  ]);
  assert.deepEqual(shape(rows), ["[Todo 3]", "kuxyy/pard#2", "kuxyy/pard#1", "kuxyy/pard#10"]);
});

test("an issue changed in pard keeps its group, its order and its filter until the hold is dropped", () => {
  const old = "2026-12-01T00:00:00Z";
  const before = [
    listed(issue(1, { updated_at: "2026-12-05T00:00:00Z" }), "Todo", "High"),
    listed(issue(2, { updated_at: old }), "Todo", "High"),
    listed(issue(3, { updated_at: old }), "Done", "High"),
  ];
  // #2 is moved to Done and to Low in pard: its write is pending and GitHub dated the change.
  const write = { state: "Pending" } as ListIssue["write"];
  const moved = { ...listed(issue(2, { updated_at: "2026-12-19T00:00:00Z" }), "Done", "Low"), category: "Completed" as const, write };
  const after = [before[0], moved, before[2]].filter((i) => i !== undefined);

  const held = holdWritten(NO_HELD, before, after);
  assert.deepEqual([...held.keys()], ["kuxyy/pard#2"]);
  assert.equal(holdWritten(held, after, after), held, "an issue already held keeps its first place");
  assert.equal(holdWritten(NO_HELD, before, before), NO_HELD, "nothing written, nothing held");
  assert.equal(holdWritten(NO_HELD, [], after), NO_HELD, "a new issue is not held");

  const high = { ...NO_FILTERS, priority: "High" };
  assert.deepEqual(shape(buildRows(filterIssues(after, high, held), [], undefined, held)), [
    "[Todo 2]",
    "kuxyy/pard#1",
    "kuxyy/pard#2",
    "[Done 1]",
    "kuxyy/pard#3",
  ]);
  const entries = [
    { name: "Todo", category: "Planned" as const, offered: true },
    { name: "Done", category: "Completed" as const, offered: true },
  ];
  const row = buildRows(after, entries, undefined, held).find((r) => r.kind === "issue" && r.item.key === "kuxyy/pard#2");
  assert.equal(row?.kind === "issue" && row.tone, "done", "its marker draws its own status, not Todo's");
  // Once the hold is dropped it moves, and the filter takes it out.
  assert.deepEqual(shape(buildRows(after)), ["[Todo 1]", "kuxyy/pard#1", "[Done 2]", "kuxyy/pard#2", "kuxyy/pard#3"]);
  assert.deepEqual(filterIssues(after, high).map((i) => i.issue.number), [1, 3]);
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

  assert.equal(neighbour(rows, "kuxyy/pard#1"), "kuxyy/pard#2", "the next one");
  assert.equal(neighbour(rows, "kuxyy/pard#3"), "kuxyy/pard#2", "the last one: the previous one");
  assert.equal(neighbour(buildRows([listed(issue(1), "Todo")]), "kuxyy/pard#1"), null, "the only one");

  assert.equal(focusIndex(rows, "kuxyy/pard#2"), 3);
  assert.equal(focusIndex(rows, "gone#1"), 1);
  assert.equal(focusIndex(rows, null), 1);
});

test("letters move, select and open only outside fields; the text filter has its own Esc", () => {
  const key = (k: string, mods: Partial<{ ctrlKey: boolean; shiftKey: boolean }> = {}) => ({
    key: k,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    ...mods,
  });
  assert.deepEqual(
    ["j", "J", "ArrowDown", "k", "K", "ArrowUp", "Enter", "/", "s", "S", "p", "P", "x", "X", "l", "a", "z"].map((k) =>
      listAction(key(k), null, ""),
    ),
    [
      "down",
      "down",
      "down",
      "up",
      "up",
      "up",
      "open",
      "search",
      "status",
      "status",
      "priority",
      "priority",
      "toggle-select",
      "toggle-select",
      "labels",
      "assignees",
      null,
    ],
  );
  assert.equal(listAction(key("J", { shiftKey: true }), null, ""), "select-down");
  assert.equal(listAction(key("ArrowDown", { shiftKey: true }), null, ""), "select-down");
  assert.equal(listAction(key("K", { shiftKey: true }), null, ""), "select-up");
  assert.equal(listAction(key("ArrowUp", { shiftKey: true }), null, ""), "select-up");
  assert.equal(listAction(key("Escape"), null, "", false), null);
  assert.equal(listAction(key("Escape"), null, "", true), "clear-selection");
  assert.equal(listAction(key("s"), "search", ""), null, "S types into the filter");
  assert.equal(listAction(key("x"), "search", ""), null, "X types into the filter");
  assert.equal(listAction(key("j", { ctrlKey: true }), null, ""), null);
  // Ctrl+A checks the list; typed into a field it stays the field's own select-all.
  assert.equal(listAction(key("a", { ctrlKey: true }), null, ""), "select-all");
  assert.equal(listAction(key("a", { ctrlKey: true }), "search", ""), null);
  assert.equal(listAction(key("a", { ctrlKey: true }), "control", ""), null);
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

test("E edits the focused issue, C creates one, and Shift+C closes or reopens", () => {
  const key = (k: string, shiftKey = false) => ({ key: k, ctrlKey: false, metaKey: false, altKey: false, shiftKey });
  assert.equal(listAction(key("e"), null, ""), "edit");
  assert.equal(listAction(key("E"), null, ""), "edit");
  assert.equal(listAction(key("c"), null, ""), "create");
  assert.equal(listAction(key("Delete"), null, ""), "discard");
  assert.equal(listAction(key("Delete"), "search", ""), null, "Delete edits the filter");
  assert.equal(listAction(key("C"), null, ""), "create", "Caps Lock");
  assert.equal(listAction(key("C", true), null, ""), "toggle-state");
  assert.equal(listAction(key("c"), "search", ""), null, "C types into the filter");
});

test("the date shows month and day, and the year only when it is not the current one", () => {
  const now = new Date("2026-12-10T12:00:00Z");
  assert.equal(shortDate("2026-12-09T00:00:00Z", now, "UTC"), "Dec 9");
  assert.equal(shortDate("2025-03-02T00:00:00Z", now, "UTC"), "Mar 2, 2025");
  assert.equal(shortDate("not a date", now, "UTC"), "");
});

test("ambiguous repo short names across owners disambiguate with owner/name", () => {
  const issues = [
    listed({ ...issue(1), repo: "kuxyy/app" }),
    listed({ ...issue(2), repo: "acme/app" }),
    listed({ ...issue(3), repo: "kuxyy/pard" }),
  ];
  const dupes = ambiguousRepos(issues);
  assert.equal(dupes.has("kuxyy/app"), true);
  assert.equal(dupes.has("acme/app"), true);
  assert.equal(dupes.has("kuxyy/pard"), false);
  const first = issues[0];
  const third = issues[2];
  assert.ok(first && third);
  assert.equal(numberLabel(first.issue, dupes.has("kuxyy/app")), "kuxyy/app#1");
  assert.equal(numberLabel(third.issue, dupes.has("kuxyy/pard")), "pard#3");
  assert.equal(numberWidth(issues), "kuxyy/app#1".length);
});

test("board mode maps arrow left/right and direct move shortcuts while keeping L for labels", () => {
  const key = (k: string, shiftKey = false) => ({ key: k, ctrlKey: false, metaKey: false, altKey: false, shiftKey });
  // In list mode, arrows left/right and brackets do nothing.
  assert.equal(listAction(key("ArrowLeft"), null, "", false, false), null);
  assert.equal(listAction(key("ArrowRight"), null, "", false, false), null);
  assert.equal(listAction(key("["), null, "", false, false), null);
  assert.equal(listAction(key("]"), null, "", false, false), null);
  // In board mode, arrows move columns, Shift+Arrow / [ / ] move cards, and L stays labels.
  assert.equal(listAction(key("ArrowLeft"), null, "", false, true), "left");
  assert.equal(listAction(key("ArrowRight"), null, "", false, true), "right");
  assert.equal(listAction(key("ArrowLeft", true), null, "", false, true), "move-left");
  assert.equal(listAction(key("ArrowRight", true), null, "", false, true), "move-right");
  assert.equal(listAction(key("["), null, "", false, true), "move-left");
  assert.equal(listAction(key("]"), null, "", false, true), "move-right");
  assert.equal(listAction(key("l"), null, "", false, true), "labels");
  assert.equal(listAction(key("["), "search", "", false, true), null);
});


test("an issue reads its own status, priority, estimate and milestone, and its own write", () => {
  const store = planningStore(
    [
      planned(1, { status: ["In progress", "Started"], priority: "P0", effort: "M", milestone: [2, "v1"] }, { write: { state: "Rejected", reason: "locked" } }),
      issue(2),
    ],
    [],
  );
  const [first, second] = listIssues(store);
  assert.deepEqual(
    [first?.key, first?.status, first?.category, first?.priority, first?.effort, first?.milestone, first?.level, first?.write],
    ["kuxyy/pard#1", "In progress", "Started", "P0", "M", "v1", "urgent", { state: "Rejected", reason: "locked" }],
  );
  assert.deepEqual(
    [second?.status, second?.category, second?.priority, second?.effort, second?.milestone, second?.level, second?.write],
    [null, null, null, null, null, "none", null],
  );
});

test("each issue row knows its group and its place among all issues, for screen readers", () => {
  const store = planningStore([], [repoPlanning("kuxyy/pard")]);
  const rows = buildRows(
    [listed(issue(1), "Done"), listed(issue(2), "Todo"), listed(issue(3), "Todo")],
    statusEntries(store, ["kuxyy/pard"], [planned(1, { status: ["Done", "Completed"] }), planned(2, { status: ["Todo", "Planned"] })]),
  );
  assert.deepEqual(
    rows.flatMap((r) => (r.kind === "issue" ? [[r.item.key, r.group, r.position]] : [])),
    [
      ["kuxyy/pard#2", "Todo", 1],
      ["kuxyy/pard#3", "Todo", 2],
      ["kuxyy/pard#1", "Done", 3],
    ],
  );
});

test("groups follow the repositories' statuses in GitHub's order, then the others, No status and Closed", () => {
  const store = planningStore([], [repoPlanning("kuxyy/pard")]);
  const issues = [
    planned(1, { status: ["Done", "Completed"] }),
    planned(2, { status: ["Todo", "Planned"] }),
    planned(3, { status: ["Waiting on design", "Started"] }),
    planned(4, { status: ["Backlog", "Backlog"] }),
    issue(5),
    issue(6, { state: "Closed" }),
    planned(7, { status: ["Duplicate", "Duplicate"] }),
  ];
  const rows = buildRows(
    issues.map((i) => listed(i, i.planning.status?.name ?? null)),
    statusEntries(store, ["kuxyy/pard"], issues),
  );
  assert.deepEqual(shape(rows), [
    "[Backlog 1]", "kuxyy/pard#4",
    "[Todo 1]", "kuxyy/pard#2",
    "[Done 1]", "kuxyy/pard#1",
    "[Waiting on design 1]", "kuxyy/pard#3",
    "[Duplicate 1]", "kuxyy/pard#7",
    "[No status 1]", "kuxyy/pard#5",
    "[Closed 1]", "kuxyy/pard#6",
  ]);
  // The tone comes from the category: "Waiting on design" is Started, "Duplicate" is canceled.
  assert.deepEqual(
    rows.flatMap((r) => (r.kind === "group" ? [`${r.name}:${r.tone}`] : [])),
    ["Backlog:backlog", "Todo:todo", "Done:done", "Waiting on design:in-progress", "Duplicate:canceled", "No status:backlog", "Closed:done"],
  );
});

test("a group differing only in case joins the status's own, and empty statuses show no header", () => {
  const store = planningStore([], [repoPlanning("kuxyy/pard")]);
  const issues = [planned(1, { status: ["todo", "Planned"] }), planned(2, { status: ["Todo", "Planned"] })];
  const rows = buildRows(issues.map((i) => listed(i, i.planning.status?.name ?? null)), statusEntries(store, ["kuxyy/pard"], issues));
  assert.deepEqual(shape(rows), ["[Todo 2]", "kuxyy/pard#1", "kuxyy/pard#2"]);
});

test("each issue row carries its group's status tone, for the status icon before its title", () => {
  const store = planningStore([], [repoPlanning("kuxyy/pard")]);
  const issues = [planned(1, { status: ["In progress", "Started"] }), planned(2, { status: ["Todo", "Planned"] }), issue(3, { state: "Closed" })];
  const rows = buildRows(issues.map((i) => listed(i, i.planning.status?.name ?? null)), statusEntries(store, ["kuxyy/pard"], issues));
  assert.deepEqual(
    rows.map((r) => (r.kind === "issue" ? [r.item.key, r.tone] : [`[${r.name}]`, r.tone])),
    [
      ["[Todo]", "todo"],
      ["kuxyy/pard#2", "todo"],
      ["[In progress]", "in-progress"],
      ["kuxyy/pard#1", "in-progress"],
      ["[Closed]", "done"],
      ["kuxyy/pard#3", "done"],
    ],
  );
});

test("a collapsed group keeps its header with the full count but hides its issues", () => {
  const store = planningStore([], [repoPlanning("kuxyy/pard")]);
  const issues = [
    planned(1, { status: ["Done", "Completed"] }),
    planned(2, { status: ["Todo", "Planned"] }),
    planned(3, { status: ["Todo", "Planned"] }),
    issue(4),
  ];
  const entries = statusEntries(store, ["kuxyy/pard"], issues);
  const all = issues.map((i) => listed(i, i.planning.status?.name ?? null));
  const rows = buildRows(all, entries, new Set(["Todo"]));
  assert.deepEqual(shape(rows), ["[Todo 2]", "[Done 1]", "kuxyy/pard#1", "[No status 1]", "kuxyy/pard#4"]);
  // The open groups keep the places they have with every group open.
  assert.deepEqual(
    rows.flatMap((r) => (r.kind === "issue" ? [[r.item.key, r.position]] : [])),
    [
      ["kuxyy/pard#1", 3],
      ["kuxyy/pard#4", 4],
    ],
  );
  // Focus and J/K only reach the issues still shown.
  assert.equal(focusIndex(rows, "kuxyy/pard#2"), 2);
  assert.equal(moveFocus(rows, "kuxyy/pard#1", -1), "kuxyy/pard#1");
  // No collapsed group, or one that is not there: every issue shows.
  assert.deepEqual(shape(buildRows(all, entries, new Set(["Gone"]))), shape(buildRows(all, entries)));
});

test("filters keep issues by title text ignoring case, label, priority, milestone and repository", () => {
  const issues = [
    listed(issue(1, { title: "Fix the Sync loop", labels: [label("bug")] }), "Todo", "P1", "v1"),
    listed(issue(2, { title: "Write docs", labels: [label("docs"), label("bug")], repo: "acme/web" }), "Todo", null, null),
    listed(issue(3, { title: "sync status bar" }), "Todo", "P1", "v2"),
  ];
  const keys = (f: Partial<typeof NO_FILTERS>) => filterIssues(issues, { ...NO_FILTERS, ...f }).map((i) => i.issue.number);
  assert.deepEqual(keys({}), [1, 2, 3]);
  assert.deepEqual(keys({ text: "  SYNC " }), [1, 3]);
  assert.deepEqual(keys({ label: "bug" }), [1, 2]);
  assert.deepEqual(keys({ priority: "P1" }), [1, 3]);
  assert.deepEqual(keys({ priority: NO_PRIORITY }), [2]);
  assert.deepEqual(keys({ milestone: "v1" }), [1]);
  assert.deepEqual(keys({ milestone: NO_MILESTONE }), [2]);
  assert.deepEqual(keys({ repo: "acme/web" }), [2]);
  assert.deepEqual(keys({ text: "sync", label: "bug", priority: "P1", milestone: "v1" }), [1]);
  assert.deepEqual(keys({ text: "nothing" }), []);
});

test("facets list the labels by name, priorities in their options' order and milestones in theirs", () => {
  const issues = [
    listed(issue(1, { labels: [label("ui"), label("bug")] }), null, "Low", "v2"),
    listed(issue(2, { labels: [label("bug")] }), null, "Urgent", "Later"),
    listed(issue(3), null, "Someday", "v1"),
    listed(issue(4), null, "High", "v1"),
    listed(issue(5), null, "high", "V1"),
  ];
  assert.deepEqual(facets(issues, { priorities: ["Urgent", "High", "Medium", "Low"], milestones: ["v1", "v2"] }), {
    labels: ["bug", "ui"],
    priorities: ["Urgent", "High", "Low", "Someday"],
    milestones: ["v1", "v2", "Later"],
  });
  // With no order known, by name.
  assert.deepEqual(facets([listed(issue(1), null, "b"), listed(issue(2), null, "a")]).priorities, ["a", "b"]);
});

test("a new issue reads #new", () => {
  assert.equal(numberLabel({ repo: "kuxyy/pard", number: 0 }), "pard#new");
});

test("the first click on a row picks it, a click on the row it picked opens it", () => {
  assert.equal(clickOpens(null, "a", "a"), false, "focused by the keyboard: the click picks it");
  assert.equal(clickOpens("a", "a", "a"), true, "clicked again");
  assert.equal(clickOpens("a", "b", "a"), false, "another row");
  assert.equal(clickOpens("a", "a", "b"), false, "the keyboard moved on since");
});
