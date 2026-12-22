import { test } from "node:test";
import assert from "node:assert/strict";
import { placeBox } from "./select-menu.ts";

// Where a button's menu opens and what corner it grows from (issue #44, docs/design.md › Motion).

const VIEW = { width: 800, height: 600 };
const SIZE = { width: 200, height: 264 };
/** A 28 px button at `left`, `top`. */
const button = (left: number, top: number, width = 28) => ({ left, top, right: left + width, bottom: top + 28 });

test("it opens under the button and grows from the button's middle", () => {
  assert.deepEqual(placeBox(button(100, 40), SIZE, VIEW), { top: 72, left: 100, origin: "14px top" });
});

test("aligned to the end, its right edge is the button's, and the origin follows", () => {
  assert.deepEqual(placeBox(button(400, 40), SIZE, VIEW, "end"), { top: 72, left: 228, origin: "186px top" });
});

test("without room below it opens above and grows from its bottom edge", () => {
  assert.deepEqual(placeBox(button(100, 500), SIZE, VIEW), { top: 232, left: 100, origin: "14px bottom" });
});

test("with too little room both ways it takes the larger side and stays in the window", () => {
  const low = { width: 800, height: 300 };
  const below = placeBox(button(100, 60), SIZE, low);
  assert.equal(below.origin, "14px top");
  assert.equal(below.top, 28);
  const above = placeBox(button(100, 230), SIZE, low);
  assert.equal(above.origin, "14px bottom");
  assert.equal(above.top, 8);
});

test("pushed in from an edge, the origin still points at the button", () => {
  const right = placeBox(button(764, 40), SIZE, VIEW);
  assert.deepEqual(right, { top: 72, left: 592, origin: "186px top" });
  const left = placeBox(button(10, 40), SIZE, VIEW, "end");
  assert.deepEqual(left, { top: 72, left: 8, origin: "16px top" });
});

test("the origin never leaves the box", () => {
  assert.equal(placeBox({ left: -40, top: 40, bottom: 68, right: -12 }, SIZE, VIEW).origin, "0px top");
  assert.equal(placeBox({ left: 900, top: 40, bottom: 68, right: 928 }, SIZE, VIEW).origin, "200px top");
});

test("a bare point, like a text caret, is its own middle", () => {
  assert.equal(placeBox({ left: 120, top: 40, bottom: 60 }, SIZE, VIEW).origin, "0px top");
});
