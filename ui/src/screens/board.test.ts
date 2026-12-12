import { test } from "node:test";
import assert from "node:assert/strict";

import { loadStore } from "../store/store.ts";
import { issue, item, project } from "../test/fixtures.ts";
import { listIssues, NO_STATUS, CLOSED, scopedProjectOrder } from "./issue-list.ts";
import {
  adjacentMoveTarget,
  boardFocusLocation,
  buildColumns,
  dropDisposition,
  moveBoardFocusHorizontal,
  moveBoardFocusVertical,
  planBoardMove,
} from "./board.ts";

const ROADMAP = project("PVT_roadmap", "Roadmap", {
  status: [
    ["Backlog", "Backlog"],
    ["Todo", "Todo"],
    ["In progress", "InProgress"],
    ["Done", "Done"],
  ],
});

const INFRA = project("PVT_infra", "Infra", {
  status: [
    ["Queued", "Todo"],
    ["Shipped", "Done"],
  ],
});

test("buildColumns keeps empty Project status columns in order and appends No status and Closed when present", () => {
  const store = loadStore({ pull_requests: [],
    issues: [
      issue(1, { updated_at: "2026-12-09T00:00:00Z" }),
      issue(2, { updated_at: "2026-12-08T00:00:00Z" }),
      issue(3),
      issue(4, { state: "Closed" }),
    ],
    project_items: [
      item(1, "PVT_roadmap", { Status: "Todo" }),
      item(2, "PVT_roadmap", { Status: "Todo" }),
    ],
    projects: [ROADMAP],
    comments: [],
  });

  const cols = buildColumns(listIssues(store, ["PVT_roadmap"]), [ROADMAP]);
  assert.deepEqual(
    cols.map((c) => [c.name, c.items.map((i) => i.issue.number), c.droppable]),
    [
      ["Backlog", [], true],
      ["Todo", [1, 2], true],
      ["In progress", [], true],
      ["Done", [], true],
      [NO_STATUS, [3], true],
      [CLOSED, [4], false],
    ],
  );
});

test("board keyboard navigation moves vertically within a column and horizontally across non-empty columns", () => {
  const store = loadStore({ pull_requests: [],
    issues: [
      issue(1, { updated_at: "2026-12-09T00:00:00Z" }),
      issue(2, { updated_at: "2026-12-08T00:00:00Z" }),
      issue(3, { updated_at: "2026-12-07T00:00:00Z" }),
    ],
    project_items: [
      item(1, "PVT_roadmap", { Status: "Backlog" }),
      item(2, "PVT_roadmap", { Status: "Backlog" }),
      // Todo is empty; Done has #3.
      item(3, "PVT_roadmap", { Status: "Done" }),
    ],
    projects: [ROADMAP],
    comments: [],
  });
  const cols = buildColumns(listIssues(store, ["PVT_roadmap"]), [ROADMAP]);

  assert.deepEqual(boardFocusLocation(cols, null), { col: 0, row: 0 });
  assert.equal(moveBoardFocusVertical(cols, "kuxyy/pard#1", 1), "kuxyy/pard#2");
  assert.equal(moveBoardFocusVertical(cols, "kuxyy/pard#2", 1), "kuxyy/pard#2", "stops at bottom of column");
  assert.equal(moveBoardFocusVertical(cols, "kuxyy/pard#1", -1), "kuxyy/pard#1", "stops at top of column");

  // Horizontal navigation skips empty Todo and In progress columns and clamps row index to Done's length.
  assert.equal(moveBoardFocusHorizontal(cols, "kuxyy/pard#2", 1), "kuxyy/pard#3");
  assert.equal(moveBoardFocusHorizontal(cols, "kuxyy/pard#3", 1), "kuxyy/pard#3", "stays at rightmost non-empty column");
  assert.equal(moveBoardFocusHorizontal(cols, "kuxyy/pard#3", -1), "kuxyy/pard#1");

  // Direct move target includes empty droppable columns so a card can move from Backlog -> Todo.
  assert.equal(adjacentMoveTarget(cols, "kuxyy/pard#1", 1)?.name, "Todo");
  assert.equal(adjacentMoveTarget(cols, "kuxyy/pard#1", -1), null);
});

test("adjacentMoveTarget skips non-droppable Closed column", () => {
  const store = loadStore({ pull_requests: [],
    issues: [issue(1), issue(2, { state: "Closed" })],
    project_items: [item(1, "PVT_roadmap", { Status: "Done" })],
    projects: [ROADMAP],
    comments: [],
  });
  const cols = buildColumns(listIssues(store, ["PVT_roadmap"]), [ROADMAP]);
  assert.equal(adjacentMoveTarget(cols, "kuxyy/pard#1", 1), null);
});

test("planBoardMove resolves the right Project optionId and guards invalid drops", () => {
  const store = loadStore({ pull_requests: [],
    issues: [issue(1), issue(2)],
    project_items: [item(1, "PVT_roadmap", { Status: "Todo" })],
    projects: [ROADMAP],
    comments: [],
  });
  const cols = buildColumns(listIssues(store, ["PVT_roadmap"]), [ROADMAP]);
  const todo = cols.find((c) => c.name === "Todo");
  const inProgress = cols.find((c) => c.name === "In progress");
  const noStatus = cols.find((c) => c.name === NO_STATUS);
  assert.ok(todo && inProgress && noStatus);

  // Moving #1 from Todo -> In progress resolves PVT_roadmap's exact optionId.
  const move = planBoardMove(store, ["kuxyy/pard#1"], inProgress, ["PVT_roadmap"]);
  assert.equal(move.kind, "move");
  if (move.kind === "move") {
    assert.deepEqual(move.updates, [
      {
        issueId: "I_1",
        itemId: "PVTI_PVT_roadmap_1",
        projectId: "PVT_roadmap",
        fieldName: "Status",
        optionId: "PVT_roadmap_status_2",
        optionName: "In progress",
      },
    ]);
  }

  // Dropping on the same column is a no-op.
  assert.equal(dropDisposition(store, ["kuxyy/pard#1"], todo, ["PVT_roadmap"]), "noop");

  // Dropping on No status clears the optionId.
  const clear = planBoardMove(store, ["kuxyy/pard#1"], noStatus, ["PVT_roadmap"]);
  assert.equal(clear.kind, "move");
  if (clear.kind === "move") {
    assert.equal(clear.updates[0]?.optionId, null);
    assert.equal(clear.updates[0]?.optionName, null);
  }

  // Dropping an issue with no chosen Project is rejected cleanly.
  const orphan = planBoardMove(store, ["kuxyy/pard#2"], inProgress, ["PVT_roadmap"]);
  assert.equal(orphan.kind, "invalid");

  // Dropping into Closed is rejected cleanly.
  const closedCol = { name: CLOSED, targetStatus: undefined, droppable: false, meaning: null };
  assert.equal(dropDisposition(store, ["kuxyy/pard#1"], closedCol, ["PVT_roadmap"]), "invalid");
});

test("single-Project scope targets that Project's optionId even when the issue is in multiple Projects", () => {
  const store = loadStore({ pull_requests: [],
    issues: [issue(1)],
    project_items: [
      item(1, "PVT_roadmap", { Status: "Todo" }),
      item(1, "PVT_infra", { Status: "Queued" }),
    ],
    projects: [ROADMAP, INFRA],
    comments: [],
  });
  const infraOrder = scopedProjectOrder(["PVT_roadmap", "PVT_infra"], "PVT_infra");
  const cols = buildColumns(listIssues(store, infraOrder), [INFRA]);
  const shipped = cols.find((c) => c.name === "Shipped");
  assert.ok(shipped);

  const move = planBoardMove(store, ["kuxyy/pard#1"], shipped, infraOrder);
  assert.equal(move.kind, "move");
  if (move.kind === "move") {
    assert.equal(move.updates[0]?.projectId, "PVT_infra");
    assert.equal(move.updates[0]?.optionId, "PVT_infra_status_1");
    assert.equal(move.updates[0]?.optionName, "Shipped");
  }
});

test("cross-project drop rejects moving an issue into a status with no match in its Project", () => {
  const customOnly = project("PVT_custom", "Custom", {
    status: [["OnlyCustom", "Backlog"]],
  });
  const store = loadStore({ pull_requests: [],
    issues: [issue(1)],
    project_items: [item(1, "PVT_custom", { Status: "OnlyCustom" })],
    projects: [ROADMAP, customOnly],
    comments: [],
  });
  const cols = buildColumns(listIssues(store, ["PVT_roadmap", "PVT_custom"]), [ROADMAP, customOnly]);
  // In progress has meaning InProgress, which PVT_custom does not have.
  const inProgress = cols.find((c) => c.name === "In progress");
  assert.ok(inProgress);
  const plan = planBoardMove(store, ["kuxyy/pard#1"], inProgress, ["PVT_roadmap", "PVT_custom"]);
  assert.equal(plan.kind, "invalid");
});
