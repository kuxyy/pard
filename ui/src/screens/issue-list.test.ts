import { test } from "node:test";
import assert from "node:assert/strict";

import { loadStore, type Issue } from "../store/store.ts";
import { issue, item, project, pullRequest, unreadProject } from "../test/fixtures.ts";
import {
  ambiguousRepos,
  buildRows,
  facets,
  filterIssues,
  focusIndex,
  linkedPrsByIssue,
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
  priorityLevel,
  rowLabels,
  scopedProjectOrder,
  shortDate,
  statusTone,
  type ListIssue,
  type Row,
} from "./issue-list.ts";

function listed(
  issue: Issue,
  status: string | null = null,
  priority: string | null = null,
  cycle: string | null = null,
  projectId: string | null = null,
  projectIds: readonly string[] = projectId === null ? [] : [projectId],
): ListIssue {
  return {
    issue,
    key: `${issue.repo}#${issue.number}`,
    status,
    priority,
    cycle,
    level: priorityLevel(priority),
    write: null,
    projectId,
    projectTitle: null,
    projectIds,
  };
}

const label = (name: string) => ({ name, color: "d73a4a" });

const shape = (rows: Row[]) => rows.map((r) => (r.kind === "group" ? `[${r.name} ${r.count}]` : r.item.key));

test("an issue takes Status and Priority from the first chosen Project that holds it", () => {
  const store = loadStore({ pull_requests: [],
    issues: [issue(1), issue(2), issue(3)],
    project_items: [
      item(1, "PVT_b", { Status: "Done", Priority: "P2" }),
      item(1, "PVT_a", { Status: "In progress", Priority: "P0" }),
      item(2, "PVT_b", { status: "Todo" }),
    ],
    projects: [],
    comments: [],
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

test("each issue row knows its group and its place among all issues, for screen readers", () => {
  const rows = buildRows([listed(issue(1), "Done"), listed(issue(2), "Todo"), listed(issue(3), "Todo")]);
  assert.deepEqual(
    rows.flatMap((r) => (r.kind === "issue" ? [[r.item.key, r.group, r.position]] : [])),
    [
      ["kuxyy/pard#2", "Todo", 1],
      ["kuxyy/pard#3", "Todo", 2],
      ["kuxyy/pard#1", "Done", 3],
    ],
  );
});

test("each issue row carries its group's status tone, for the status icon before its title", () => {
  const rows = buildRows([listed(issue(1), "In progress"), listed(issue(2), "Todo"), listed(issue(3, { state: "Closed" }))]);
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
  const issues = [listed(issue(1), "Done"), listed(issue(2), "Todo"), listed(issue(3), "Todo"), listed(issue(4))];
  const rows = buildRows(issues, [], new Set(["Todo"]));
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
  assert.deepEqual(shape(buildRows(issues, [], new Set(["Gone"]))), shape(buildRows(issues)));
});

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

// The owner's test Project "teste marco 0" names its priority field Prioridade.
const PORTUGUESE = project("PVT_pt", "teste marco 0", {
  status: [
    ["Todo", "Todo"],
    ["Em andamento", "InProgress"],
    ["Feito", "Done"],
  ],
  priorityName: "Prioridade",
  priority: [
    ["Urgente", "Urgent"],
    ["Alta", "High"],
    ["Média", "Medium"],
    ["Baixa", "Low"],
  ],
  cycleName: "Ciclo",
  cycles: ["Ciclo 1", "Ciclo 2", "Ciclo 3"],
});

test("an issue reads status, priority and cycle through its Project's mapped fields", () => {
  const store = loadStore({ pull_requests: [],
    issues: [issue(1), issue(2), issue(3), issue(4)],
    project_items: [
      item(1, "PVT_pt", { Status: "Em andamento", Prioridade: "Alta", Ciclo: "Ciclo 2", Priority: "P0" }),
      item(2, "PVT_pt", { Status: "Todo", Prioridade: "Média" }),
      // A Project whose fields were not read yet still reads the usual names.
      item(3, "PVT_unread", { Status: "Todo", Priority: "P1" }),
      // A Project the store does not hold, too.
      item(4, "PVT_gone", { Status: "Done", Priority: "Urgent" }),
    ],
    projects: [PORTUGUESE, unreadProject("PVT_unread")],
    comments: [],
  });
  const issues = listIssues(store, ["PVT_pt", "PVT_unread", "PVT_gone"]);
  assert.deepEqual(
    issues.map((i) => [i.issue.number, i.status, i.priority, i.cycle, i.level]),
    [
      [1, "Em andamento", "Alta", "Ciclo 2", "high"],
      [2, "Todo", "Média", null, "medium"],
      [3, "Todo", "P1", null, "high"],
      [4, "Done", "Urgent", null, "urgent"],
    ],
  );
});

test("a Project with no priority or cycle field gives its issues none, whatever the fields are named", () => {
  const store = loadStore({ pull_requests: [],
    issues: [issue(1)],
    project_items: [item(1, "PVT_x", { Status: "Todo", Priority: "P0", Iteration: "Cycle 4" })],
    projects: [project("PVT_x", "No priority", { status: [["Todo", "Todo"]], priorityName: null })],
    comments: [],
  });
  const [first] = listIssues(store, ["PVT_x"]);
  assert.deepEqual([first?.status, first?.priority, first?.cycle, first?.level], ["Todo", null, null, "none"]);
});

test("groups follow the Project's Status option order, then other statuses, No status and Closed", () => {
  // Deliberately not the usual order: Review before Doing before Backlog.
  const custom = project("PVT_c", "Custom", {
    status: [
      ["Review", "InProgress"],
      ["Doing", "InProgress"],
      ["Backlog", "Backlog"],
      ["Shipped", "Done"],
    ],
  });
  const second = project("PVT_d", "Second", {
    status: [
      ["Shipped", "Done"],
      ["Parked", "Canceled"],
    ],
  });
  const rows = buildRows(
    [
      listed(issue(1), "Shipped"),
      listed(issue(2), "Backlog"),
      listed(issue(3), "Doing"),
      listed(issue(4), "Review"),
      listed(issue(5), "Todo"),
      listed(issue(6)),
      listed(issue(7, { state: "Closed" })),
      listed(issue(8), "Parked"),
    ],
    [custom, second],
  );
  assert.deepEqual(shape(rows), [
    "[Review 1]",
    "kuxyy/pard#4",
    "[Doing 1]",
    "kuxyy/pard#3",
    "[Backlog 1]",
    "kuxyy/pard#2",
    "[Shipped 1]",
    "kuxyy/pard#1",
    "[Parked 1]",
    "kuxyy/pard#8",
    "[Todo 1]",
    "kuxyy/pard#5",
    "[No status 1]",
    "kuxyy/pard#6",
    "[Closed 1]",
    "kuxyy/pard#7",
  ]);
  // Tones come from each option's meaning, not its name.
  assert.deepEqual(
    rows.flatMap((r) => (r.kind === "group" ? [`${r.name}:${r.tone}`] : [])),
    [
      "Review:in-progress",
      "Doing:in-progress",
      "Backlog:backlog",
      "Shipped:done",
      "Parked:canceled",
      "Todo:todo",
      "No status:backlog",
      "Closed:done",
    ],
  );
  // With no Project loaded, the fixed order of the usual names applies.
  assert.deepEqual(
    shape(buildRows([listed(issue(1), "Shipped"), listed(issue(2), "Backlog"), listed(issue(3), "Doing")], [])),
    ["[Backlog 1]", "kuxyy/pard#2", "[Doing 1]", "kuxyy/pard#3", "[Shipped 1]", "kuxyy/pard#1"],
  );
});

test("the cycle filter keeps any cycle, no cycle or one cycle, and its menu follows the iterations", () => {
  const issues = [
    listed(issue(1), "Todo", null, "Ciclo 3"),
    listed(issue(2), "Todo", null, "Ciclo 1"),
    listed(issue(3), "Todo", null, null),
    listed(issue(4), "Todo", null, "Alpha sprint"),
  ];
  const keys = (cycle: string | null) => filterIssues(issues, { ...NO_FILTERS, cycle }).map((i) => i.issue.number);
  assert.deepEqual(keys(null), [1, 2, 3, 4]);
  assert.deepEqual(keys(NO_CYCLE), [3]);
  assert.deepEqual(keys("Ciclo 1"), [2]);
  assert.deepEqual(keys("Ciclo 2"), []);
  // Project iterations come first in Project order, before unlisted cycles sorted by name.
  assert.deepEqual(facets(issues, [PORTUGUESE]).cycles, ["Ciclo 1", "Ciclo 3", "Alpha sprint"]);
  assert.deepEqual(facets(issues).cycles, ["Alpha sprint", "Ciclo 1", "Ciclo 3"]);
});

test("mapped priority options order the priority menu by level", () => {
  const store = loadStore({ pull_requests: [],
    issues: [issue(1), issue(2), issue(3)],
    project_items: [
      item(1, "PVT_pt", { Prioridade: "Baixa" }),
      item(2, "PVT_pt", { Prioridade: "Urgente" }),
      item(3, "PVT_pt", { Prioridade: "Alta" }),
    ],
    projects: [PORTUGUESE],
    comments: [],
  });
  assert.deepEqual(facets(listIssues(store, ["PVT_pt"])).priorities, ["Urgente", "Alta", "Baixa"]);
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
    listed(issue(1, { title: "Fix the Sync loop", labels: [label("bug")] }), "Todo", "P1"),
    listed(issue(2, { title: "Write docs", labels: [label("docs"), label("bug")] }), "Todo", null),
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
    listed(issue(1, { labels: [label("ui"), label("bug")] }), null, "Low"),
    listed(issue(2, { labels: [label("bug")] }), null, "P0"),
    listed(issue(3), null, "Someday"),
    listed(issue(4), null, "High"),
  ];
  assert.deepEqual(facets(issues), {
    labels: ["bug", "ui"],
    priorities: ["P0", "High", "Low", "Someday"],
    cycles: [],
  });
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

test("a new issue reads #new, and its own change shows before its item's", () => {
  assert.equal(numberLabel({ repo: "kuxyy/pard", number: 0 }), "pard#new");
  const store = loadStore({ pull_requests: [],
    issues: [issue(1, { write: { state: "Rejected", reason: "locked" } }), issue(2)],
    project_items: [{ ...item(1, "PVT_a", { Status: "Todo" }), write: { state: "Pending" } }, { ...item(2, "PVT_a", {}), write: { state: "Pending" } }],
    projects: [],
    comments: [],
  });
  const [first, second] = listIssues(store, ["PVT_a"]);
  assert.deepEqual(first?.write, { state: "Rejected", reason: "locked" });
  assert.deepEqual(second?.write, { state: "Pending" });
});

test("the date shows month and day, and the year only when it is not the current one", () => {
  const now = new Date("2026-12-10T12:00:00Z");
  assert.equal(shortDate("2026-12-09T00:00:00Z", now, "UTC"), "Dec 9");
  assert.equal(shortDate("2025-03-02T00:00:00Z", now, "UTC"), "Mar 2, 2025");
  assert.equal(shortDate("not a date", now, "UTC"), "");
});

test("project scope filter keeps all, no-project, or one Project and uses that Project for values", () => {
  const pA = project("PVT_a", "Roadmap", {
    status: [["Todo", "Todo"], ["In progress", "InProgress"]],
    priority: [["P0", "Urgent"], ["P1", "High"]],
  });
  const pB = project("PVT_b", "Infra", {
    status: [["Queued", "Todo"], ["Shipped", "Done"]],
    priority: [["Low", "Low"]],
  });
  const store = loadStore({ pull_requests: [],
    issues: [issue(1), issue(2), issue(3)],
    project_items: [
      item(1, "PVT_a", { Status: "In progress", Priority: "P0" }),
      item(1, "PVT_b", { Status: "Shipped", Priority: "Low" }),
      item(2, "PVT_b", { Status: "Queued", Priority: "Low" }),
    ],
    projects: [pA, pB],
    comments: [],
  });

  // Unscoped: first chosen Project wins for issue #1, and all 3 issues appear with origin metadata.
  const allOrder = scopedProjectOrder(["PVT_a", "PVT_b"], null);
  assert.deepEqual(allOrder, ["PVT_a", "PVT_b"]);
  const all = listIssues(store, allOrder);
  assert.deepEqual(
    all.map((i) => [i.issue.number, i.projectId, i.projectTitle, i.status, i.projectIds]),
    [
      [1, "PVT_a", "Roadmap", "In progress", ["PVT_a", "PVT_b"]],
      [2, "PVT_b", "Infra", "Queued", ["PVT_b"]],
      [3, null, null, null, []],
    ],
  );
  assert.deepEqual(
    filterIssues(all, { ...NO_FILTERS, project: NO_PROJECT }).map((i) => i.issue.number),
    [3],
  );

  // Single-Project scope: PVT_b takes precedence for issue #1 and excludes issue #3.
  const bOrder = scopedProjectOrder(["PVT_a", "PVT_b"], "PVT_b");
  assert.deepEqual(bOrder, ["PVT_b"]);
  const scopedB = filterIssues(listIssues(store, bOrder), { ...NO_FILTERS, project: "PVT_b" });
  assert.deepEqual(
    scopedB.map((i) => [i.issue.number, i.projectId, i.projectTitle, i.status, i.priority]),
    [
      [1, "PVT_b", "Infra", "Shipped", "Low"],
      [2, "PVT_b", "Infra", "Queued", "Low"],
    ],
  );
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
