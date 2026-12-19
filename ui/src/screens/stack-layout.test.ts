import assert from "node:assert/strict";
import { test } from "node:test";
import { stackLayout } from "./stack-layout.ts";

test("the last pill stays put and the others lie over each other, a slice showing", () => {
  const { shifts, reserved } = stackLayout(
    [
      { width: 80, sliced: true },
      { width: 100, sliced: true },
      { width: 60, sliced: false },
    ],
    4,
  );
  assert.deepEqual(shifts, [80 + 4 - 50 + (100 + 4 - 50), 100 + 4 - 50, 0]);
  assert.equal(reserved, 50 + 50 + 60);
});

test("a short pill shows what is left after the overlap, and the PR shows whole", () => {
  const { shifts, reserved } = stackLayout(
    [
      { width: 28, sliced: false },
      { width: 70, sliced: false },
      { width: 90, sliced: false },
    ],
    4,
  );
  assert.equal(reserved, 16 + 58 + 90);
  assert.deepEqual(shifts, [28 + 4 - 16 + (70 + 4 - 58), 70 + 4 - 58, 0]);
});

test("stacked, every pill's left edge is its visible slice from the next one's", () => {
  const pills = [
    { width: 120, sliced: true },
    { width: 80, sliced: true },
    { width: 100, sliced: false },
    { width: 200, sliced: false },
  ];
  const gap = 4;
  const { shifts } = stackLayout(pills, gap);
  // Spread left edges, right-anchored at 0.
  let right = 0;
  const left: number[] = [];
  for (let i = pills.length - 1; i >= 0; i--) {
    const w = pills[i]?.width ?? 0;
    left[i] = right - w;
    right = right - w - gap;
  }
  const stacked = left.map((l, i) => l + (shifts[i] ?? 0));
  assert.equal(stacked[3], left[3]);
  assert.equal((stacked[3] ?? 0) - (stacked[2] ?? 0), 100 - 12);
  assert.equal((stacked[2] ?? 0) - (stacked[1] ?? 0), 50);
  assert.equal((stacked[1] ?? 0) - (stacked[0] ?? 0), 50);
});

test("no pills, no layout", () => {
  assert.deepEqual(stackLayout([], 4), { shifts: [], reserved: 0, clips: [] });
});

test("stacked, a pill is cut to its slice and the overlap, so a wide label never shows past a short PR", () => {
  // `enhancement` (100 px) under `#32` (48 px): the label shows 50 px, 12 more lie under the PR.
  const { shifts, clips } = stackLayout(
    [
      { width: 100, sliced: true },
      { width: 48, sliced: false },
    ],
    4,
  );
  assert.deepEqual(clips, [100 - 50 - 12, 0]);
  // The label's drawn right edge (spread right edge + shift - clip) ends inside the PR, never past it.
  const labelRight = -48 - 4 + (shifts[0] ?? 0) - (clips[0] ?? 0);
  assert.ok(labelRight <= 0 && labelRight >= -48);
  // A pill no wider than what shows is not cut.
  assert.deepEqual(stackLayout([{ width: 40, sliced: true }, { width: 48, sliced: false }], 4).clips, [0, 0]);
});
