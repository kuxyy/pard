import { test } from "node:test";
import assert from "node:assert/strict";

import { planned, planningStore, repoPlanning } from "../test/fixtures.ts";
import { buildRows, listIssues } from "./issue-list.ts";
import { statusEntries } from "./planning.ts";
import {
  clearSelection,
  extendSelection,
  extendSelectionOver,
  selectAll,
  NO_SELECTION,
  toggleSelection,
  visibleSelection,
} from "./selection.ts";

function sampleRows() {
  const store = planningStore(
    [
      planned(1, { status: ["Todo", "Planned"] }, { updated_at: "2026-12-09T05:00:00Z" }),
      planned(2, { status: ["Todo", "Planned"] }, { updated_at: "2026-12-09T04:00:00Z" }),
      planned(3, { status: ["Done", "Completed"] }, { updated_at: "2026-12-09T03:00:00Z" }),
      planned(4, { status: ["Done", "Completed"] }, { updated_at: "2026-12-09T02:00:00Z" }),
      planned(5, { status: ["Done", "Completed"] }, { updated_at: "2026-12-09T01:00:00Z" }),
    ],
    [repoPlanning("kuxyy/pard")],
  );
  const issues = listIssues(store);
  return buildRows(issues, statusEntries(store, ["kuxyy/pard"], issues.map((i) => i.issue)));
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

test("extendSelectionOver ranges over plain keys, and selectAll anchors the range", () => {
  const keys = ["a", "b", "c", "d"];
  const first = extendSelectionOver(NO_SELECTION, keys, "b", "c");
  assert.deepEqual([...first.keys], ["b", "c"]);
  const shrunk = extendSelectionOver(first, keys, "b", "b");
  assert.deepEqual([...shrunk.keys], ["b"]);
  const all = selectAll(keys, "c");
  assert.deepEqual([...all.keys], keys);
  assert.deepEqual([...extendSelectionOver(all, keys, null, "d").keys], keys);
  assert.equal(all.anchor, "c");
});

test("a flat list extends a Shift range from its anchor, and shrinking it unselects the rows left behind", () => {
  const keys = ["r:1", "r:2", "r:3", "r:4"];
  const first = extendSelectionOver(NO_SELECTION, keys, "r:1", "r:2");
  assert.deepEqual([...first.keys], ["r:1", "r:2"]);
  const longer = extendSelectionOver(first, keys, "r:2", "r:4");
  assert.deepEqual([...longer.keys], ["r:1", "r:2", "r:3", "r:4"]);
  const back = extendSelectionOver(longer, keys, "r:4", "r:2");
  assert.deepEqual([...back.keys], ["r:1", "r:2"]);
});
