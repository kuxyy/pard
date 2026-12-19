import { test } from "node:test";
import assert from "node:assert/strict";

import { NO_SELECTION, selectAll, toggleSelection } from "./selection.ts";
import { pruneSelection } from "./use-selection.ts";

test("pruneSelection drops the keys, the anchor and the range base that the list no longer shows", () => {
  const all = selectAll(["a", "b", "c", "d"], "d");
  const kept = pruneSelection(all, ["a", "c"]);
  assert.deepEqual([...kept.keys], ["a", "c"]);
  assert.deepEqual([...kept.rangeBase], ["a", "c"]);
  assert.equal(kept.anchor, null, "an anchor that left is no anchor");
  assert.equal(pruneSelection(all, ["a", "c", "d"]).anchor, "d");
});

test("pruneSelection keeps the very same state when nothing was hidden, and for an empty one", () => {
  const two = toggleSelection(toggleSelection(NO_SELECTION, "a"), "b");
  assert.equal(pruneSelection(two, ["a", "b", "c"]), two);
  assert.equal(pruneSelection(NO_SELECTION, []), NO_SELECTION);
});
