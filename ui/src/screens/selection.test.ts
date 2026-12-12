import { test } from "node:test";
import assert from "node:assert/strict";

import { loadStore } from "../store/store.ts";
import { issue, item, project } from "../test/fixtures.ts";
import { buildRows, listIssues } from "./issue-list.ts";
import {
  clearSelection,
  extendSelection,
  NO_SELECTION,
  toggleSelection,
  visibleSelection,
} from "./selection.ts";

const P1 = project("P1", "Roadmap", {
  status: [
    ["Todo", "Todo"],
    ["Done", "Done"],
  ],
});

function sampleRows() {
  const store = loadStore({ pull_requests: [],
    comments: [],
    issues: [
      issue(1, { updated_at: "2026-12-09T05:00:00Z" }),
      issue(2, { updated_at: "2026-12-09T04:00:00Z" }),
      issue(3, { updated_at: "2026-12-09T03:00:00Z" }),
      issue(4, { updated_at: "2026-12-09T02:00:00Z" }),
      issue(5, { updated_at: "2026-12-09T01:00:00Z" }),
    ],
    project_items: [
      item(1, "P1", { Status: "Todo" }),
      item(2, "P1", { Status: "Todo" }),
      item(3, "P1", { Status: "Done" }),
      item(4, "P1", { Status: "Done" }),
      item(5, "P1", { Status: "Done" }),
    ],
    projects: [P1],
  });
  return buildRows(listIssues(store, ["P1"]), [P1]);
}

test("X toggles a single issue and Esc clears the selection", () => {
  const rows = sampleRows();
  let state = toggleSelection(NO_SELECTION, "kuxyy/pard#2");
  assert.deepEqual(visibleSelection(state.keys, rows), ["kuxyy/pard#2"]);
  assert.equal(state.anchor, "kuxyy/pard#2");

  state = toggleSelection(state, "kuxyy/pard#4");
  assert.deepEqual(visibleSelection(state.keys, rows), ["kuxyy/pard#2", "kuxyy/pard#4"]);

  state = toggleSelection(state, "kuxyy/pard#2");
  assert.deepEqual(visibleSelection(state.keys, rows), ["kuxyy/pard#4"]);

  state = clearSelection();
  assert.deepEqual(visibleSelection(state.keys, rows), []);
  assert.equal(state.anchor, null);
});

test("Shift range crosses group headers, grows, and shrinks cleanly", () => {
  const rows = sampleRows();
  // Start fresh from #2 and Shift+Down to #3 (crosses Todo -> Done group header).
  let state = extendSelection(NO_SELECTION, rows, "kuxyy/pard#2", "kuxyy/pard#3");
  assert.deepEqual(visibleSelection(state.keys, rows), ["kuxyy/pard#2", "kuxyy/pard#3"]);

  // Continue Shift+Down to #4.
  state = extendSelection(state, rows, "kuxyy/pard#3", "kuxyy/pard#4");
  assert.deepEqual(visibleSelection(state.keys, rows), ["kuxyy/pard#2", "kuxyy/pard#3", "kuxyy/pard#4"]);

  // Shift+Up back to #3 shrinks the range and unselects #4.
  state = extendSelection(state, rows, "kuxyy/pard#4", "kuxyy/pard#3");
  assert.deepEqual(visibleSelection(state.keys, rows), ["kuxyy/pard#2", "kuxyy/pard#3"]);

  // Shift+Up past the anchor (#2 -> #1) flips the range upward.
  state = extendSelection(state, rows, "kuxyy/pard#2", "kuxyy/pard#1");
  assert.deepEqual(visibleSelection(state.keys, rows), ["kuxyy/pard#1", "kuxyy/pard#2"]);
});

test("Shift range preserves earlier disjoint selections made with X", () => {
  const rows = sampleRows();
  let state = toggleSelection(NO_SELECTION, "kuxyy/pard#1");
  state = toggleSelection(state, "kuxyy/pard#3");
  state = extendSelection(state, rows, "kuxyy/pard#3", "kuxyy/pard#5");
  assert.deepEqual(visibleSelection(state.keys, rows), [
    "kuxyy/pard#1",
    "kuxyy/pard#3",
    "kuxyy/pard#4",
    "kuxyy/pard#5",
  ]);

  // Shrinking back to #4 unselects #5 but keeps #1.
  state = extendSelection(state, rows, "kuxyy/pard#5", "kuxyy/pard#4");
  assert.deepEqual(visibleSelection(state.keys, rows), ["kuxyy/pard#1", "kuxyy/pard#3", "kuxyy/pard#4"]);
});

test("visibleSelection drops issues no longer in the visible rows and preserves list order", () => {
  const rows = sampleRows();
  const state = toggleSelection(toggleSelection(NO_SELECTION, "kuxyy/pard#5"), "kuxyy/pard#99");
  assert.deepEqual(visibleSelection(state.keys, rows), ["kuxyy/pard#5"]);
});
