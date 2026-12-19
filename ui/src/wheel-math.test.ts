import { test } from "node:test";
import assert from "node:assert/strict";

import { atScrollEdge } from "./wheel-math.ts";

test("the top edge is reached at 0 and within a pixel of it", () => {
  assert.equal(atScrollEdge(-10, 0, 1000, 400), true);
  assert.equal(atScrollEdge(-10, 0.6, 1000, 400), true);
  assert.equal(atScrollEdge(-10, 5, 1000, 400), false);
});

test("the bottom edge tolerates a fractional maximum", () => {
  assert.equal(atScrollEdge(10, 600, 1000, 400), true);
  assert.equal(atScrollEdge(10, 599.4, 1000, 400), true);
  assert.equal(atScrollEdge(10, 599.6, 1000.5, 400), true);
  assert.equal(atScrollEdge(10, 590, 1000, 400), false);
});

test("an edge only blocks the direction that points at it", () => {
  assert.equal(atScrollEdge(10, 0, 1000, 400), false);
  assert.equal(atScrollEdge(-10, 600, 1000, 400), false);
});
