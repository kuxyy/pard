import { test } from "node:test";
import assert from "node:assert/strict";

import { revealScroll, rowOffsets, visibleRange } from "./virtual-window.ts";

test("offsets add up the row heights", () => {
  assert.deepEqual(rowOffsets([36, 44, 44, 36]), [0, 36, 80, 124, 160]);
  assert.deepEqual(rowOffsets([]), [0]);
});

test("only the rows in the viewport, plus the overscan, are rendered", () => {
  // 2,000 rows of 44 px in a 440 px viewport.
  const offsets = rowOffsets(new Array<number>(2000).fill(44));
  assert.deepEqual(visibleRange(offsets, 0, 440, 0), { start: 0, end: 10 });
  assert.deepEqual(visibleRange(offsets, 0, 440, 5), { start: 0, end: 15 });
  assert.deepEqual(visibleRange(offsets, 4400, 440, 5), { start: 95, end: 115 });
  // A row cut at the top or bottom is still rendered.
  assert.deepEqual(visibleRange(offsets, 22, 440, 0), { start: 0, end: 11 });
  assert.deepEqual(visibleRange(offsets, 88000 - 440, 440, 5), { start: 1985, end: 2000 });
  assert.deepEqual(visibleRange(rowOffsets([]), 0, 440, 5), { start: 0, end: 0 });
});

test("mixed heights find the right rows", () => {
  const offsets = rowOffsets([36, 44, 44, 36, 44]); // 0 36 80 124 160 204
  assert.deepEqual(visibleRange(offsets, 80, 60, 0), { start: 2, end: 4 });
});

test("revealing a row scrolls as little as possible, and not at all when it is in view", () => {
  const offsets = rowOffsets(new Array<number>(100).fill(44));
  assert.equal(revealScroll(offsets, 5, 5, 0, 440), 0);
  // Below the viewport: its bottom lines up with the viewport's.
  assert.equal(revealScroll(offsets, 12, 12, 0, 440), 13 * 44 - 440);
  // Above: its top lines up with the viewport's.
  assert.equal(revealScroll(offsets, 3, 3, 440, 440), 3 * 44);
  // A header above the row comes into view with it.
  assert.equal(revealScroll(offsets, 2, 3, 440, 440), 2 * 44);
});
