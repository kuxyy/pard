import { test } from "node:test";
import assert from "node:assert/strict";

import { issue, planned, planningStore, repoPlanning } from "../test/fixtures.ts";
import { listIssues, NO_STATUS, CLOSED } from "./issue-list.ts";
import {
  adjacentMoveTarget,
  boardFocusLocation,
  buildColumns,
  dropDisposition,
  moveBoardFocusHorizontal,
  moveBoardFocusVertical,
  planBoardMove,
} from "./board.ts";
import { statusEntries } from "./planning.ts";
import type { Issue, Store } from "../store/store.ts";

const columnsOf = (store: Store, repos: string[]) => {
  const issues = listIssues(store);
  return buildColumns(issues, statusEntries(store, repos, issues.map((i) => i.issue)));
};
const column = (store: Store, name: string, repos = ["kuxyy/pard"]) => {
  const found = columnsOf(store, repos).find((c) => c.name === name);
  assert.ok(found, `a column named ${name}`);
  return found;
};

test("a column per status the repository offers, empty ones included, with No status and Closed only when needed", () => {
  const issues = [
    planned(1, { status: ["Todo", "Planned"] }, { updated_at: "2026-12-09T00:00:00Z" }),
    planned(2, { status: ["Todo", "Planned"] }, { updated_at: "2026-12-08T00:00:00Z" }),
    issue(3),
    issue(4, { state: "Closed" }),
  ];
  const store = planningStore(issues, [repoPlanning("kuxyy/pard")]);
  const cols = columnsOf(store, ["kuxyy/pard"]);
  assert.deepEqual(cols.map((c) => [c.name, c.items.map((i) => i.issue.number), c.droppable]), [
    ["Backlog", [], true],
    ["Todo", [1, 2], true],
    ["In progress", [], true],
    ["In review", [], true],
    ["Done", [], true],
    ["Not planned", [], true],
    [NO_STATUS, [3], false],
    [CLOSED, [4], false],
  ]);
  assert.deepEqual(cols.map((c) => c.tone), ["backlog", "todo", "in-progress", "in-progress", "done", "canceled", "backlog", "done"]);
  // Without those issues, the two columns are not there.
  const clean = columnsOf(planningStore([planned(1, { status: ["Todo", "Planned"] })], [repoPlanning("kuxyy/pard")]), ["kuxyy/pard"]);
  assert.ok(!clean.some((c) => c.name === NO_STATUS || c.name === CLOSED));
});

test("Duplicate is a column only when an issue has it, and takes no drop", () => {
  const store = planningStore([planned(1, { status: ["Duplicate", "Duplicate"] })], [repoPlanning("kuxyy/pard")]);
  const dup = column(store, "Duplicate");
  assert.equal(dup.droppable, false);
  assert.equal(dup.tone, "canceled");
  assert.deepEqual(dup.items.map((i) => i.issue.number), [1]);
  assert.ok(!columnsOf(planningStore([issue(1)], [repoPlanning("kuxyy/pard")]), ["kuxyy/pard"]).some((c) => c.name === "Duplicate"));
});

test("a drop on No status, Closed or Duplicate is refused with the reason", () => {
  const store = planningStore(
    [issue(1), issue(2, { state: "Closed" }), planned(3, { status: ["Duplicate", "Duplicate"] }), planned(4, { status: ["Todo", "Planned"] })],
    [repoPlanning("kuxyy/pard")],
  );
  const reasons = [NO_STATUS, CLOSED, "Duplicate"].map((name) => planBoardMove(store, ["kuxyy/pard#4"], column(store, name)));
  assert.deepEqual(reasons, [
    { kind: "invalid", reason: "A status cannot be cleared. Drop the issue on the status it should have." },
    { kind: "invalid", reason: "Closed has no status of its own. Drop the issue on Done or Not planned." },
    { kind: "invalid", reason: "Duplicate needs the other issue: set it on GitHub." },
  ]);
  assert.equal(dropDisposition(store, ["kuxyy/pard#4"], column(store, NO_STATUS)), "invalid");
});

test("board keyboard navigation moves vertically within a column and horizontally across non-empty columns", () => {
  const store = planningStore(
    [
      planned(1, { status: ["Backlog", "Backlog"] }, { updated_at: "2026-12-09T00:00:00Z" }),
      planned(2, { status: ["Backlog", "Backlog"] }, { updated_at: "2026-12-08T00:00:00Z" }),
      // Todo is empty; Done has #3.
      planned(3, { status: ["Done", "Completed"] }, { updated_at: "2026-12-07T00:00:00Z" }),
    ],
    [repoPlanning("kuxyy/pard")],
  );
  const cols = columnsOf(store, ["kuxyy/pard"]);

  assert.deepEqual(boardFocusLocation(cols, null), { col: 0, row: 0 });
  assert.equal(moveBoardFocusVertical(cols, "kuxyy/pard#1", 1), "kuxyy/pard#2");
  assert.equal(moveBoardFocusVertical(cols, "kuxyy/pard#2", 1), "kuxyy/pard#2", "stops at bottom of column");
  assert.equal(moveBoardFocusVertical(cols, "kuxyy/pard#1", -1), "kuxyy/pard#1", "stops at top of column");

  // Horizontal navigation skips the empty columns and clamps the row index to Done's length.
  assert.equal(moveBoardFocusHorizontal(cols, "kuxyy/pard#2", 1), "kuxyy/pard#3");
  assert.equal(moveBoardFocusHorizontal(cols, "kuxyy/pard#3", 1), "kuxyy/pard#3", "stays at rightmost non-empty column");
  assert.equal(moveBoardFocusHorizontal(cols, "kuxyy/pard#3", -1), "kuxyy/pard#1");

  // Direct move target includes empty droppable columns so a card can move from Backlog -> Todo.
  assert.equal(adjacentMoveTarget(cols, "kuxyy/pard#1", 1)?.name, "Todo");
  assert.equal(adjacentMoveTarget(cols, "kuxyy/pard#1", -1), null);
});

test("adjacentMoveTarget skips the columns that take no drop", () => {
  const store = planningStore([issue(1), issue(2, { state: "Closed" }), planned(3, { status: ["Not planned", "NotPlanned"] })], [repoPlanning("kuxyy/pard")]);
  const cols = columnsOf(store, ["kuxyy/pard"]);
  assert.equal(adjacentMoveTarget(cols, "kuxyy/pard#3", 1), null, "No status and Closed follow Not planned");
  assert.equal(adjacentMoveTarget(cols, "kuxyy/pard#3", -1)?.name, "Done");
});

test("a move names the issues that are not in the status yet, in one change", () => {
  const store = planningStore(
    [planned(1, { status: ["Todo", "Planned"] }), planned(2, { status: ["Done", "Completed"] }), issue(3)],
    [repoPlanning("kuxyy/pard")],
  );
  const done = column(store, "Done");
  assert.deepEqual(planBoardMove(store, ["kuxyy/pard#1", "kuxyy/pard#2", "kuxyy/pard#3"], done), {
    kind: "move",
    issueIds: ["I_1", "I_3"],
    name: "Done",
    skipped: 0,
  });
  // Already there: nothing to send.
  assert.deepEqual(planBoardMove(store, ["kuxyy/pard#2"], done), { kind: "noop" });
  assert.deepEqual(planBoardMove(store, [], done), { kind: "noop" });
  assert.equal(dropDisposition(store, ["kuxyy/pard#1"], done), "valid");
  assert.equal(dropDisposition(store, ["kuxyy/pard#2"], done), "noop");
  // The names compare ignoring case.
  assert.deepEqual(planBoardMove(store, ["kuxyy/pard#1"], { ...done, status: "done" }), { kind: "move", issueIds: ["I_1"], name: "Done", skipped: 0 });
});

test("a mixed selection moves only when every repository offers the status", () => {
  const other: Issue = issue(2, { repo: "acme/web", node_id: "I_w2" });
  const store = planningStore(
    [planned(1, { status: ["Todo", "Planned"] }), other],
    [repoPlanning("kuxyy/pard"), repoPlanning("acme/web", { statuses: [["Backlog", "Backlog"], ["Todo", "Planned"], ["Done", "Completed"]] })],
  );
  const keys = ["kuxyy/pard#1", "acme/web#2"];
  const cols = columnsOf(store, ["kuxyy/pard", "acme/web"]);
  const at = (name: string) => {
    const found = cols.find((c) => c.name === name);
    assert.ok(found, name);
    return found;
  };
  assert.deepEqual(planBoardMove(store, keys, at("Done")), { kind: "move", issueIds: ["I_1", "I_w2"], name: "Done", skipped: 0 });
  assert.deepEqual(planBoardMove(store, keys, at("In review")), { kind: "invalid", reason: "acme/web has no status “In review”" });
});

test("a status no repository offers, a repository still unread and an unwritable issue are refused with their reason", () => {
  const store = planningStore([planned(1, { status: ["Waiting", "Started"] }), issue(0, { node_id: "new-1" })], [repoPlanning("kuxyy/pard")]);
  const waiting = column(store, "Waiting");
  assert.equal(waiting.droppable, true);
  assert.deepEqual(planBoardMove(store, ["kuxyy/pard#1"], waiting), {
    kind: "invalid",
    reason: "Cannot move to Waiting: no repository of the selection offers it.",
  });
  const done = column(store, "Done");
  assert.deepEqual(planBoardMove(store, ["kuxyy/pard#new-1"], done), {
    kind: "invalid",
    reason: "This issue is not on GitHub yet. Change it once it has its number.",
  });
  const unread = planningStore([issue(1)], []);
  assert.deepEqual(planBoardMove(unread, ["kuxyy/pard#1"], { name: "Done", status: "Done", droppable: true, refusal: null }), {
    kind: "invalid",
    reason: "Reading the options from GitHub…",
  });
});
