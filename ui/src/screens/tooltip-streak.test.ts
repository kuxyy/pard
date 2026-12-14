import { test } from "node:test";
import assert from "node:assert/strict";
import { createTooltipStreak, parseDuration, STREAK_WINDOW_MS } from "./tooltip-streak.ts";

test("the first tooltip waits for the delay", () => {
  assert.equal(createTooltipStreak().delay(1000, 500), 500);
});

test("a neighbour hovered within the window shows at once, up to its last millisecond", () => {
  const streak = createTooltipStreak();
  streak.left(1000);
  assert.equal(streak.delay(1000, 500), 0);
  assert.equal(streak.delay(1000 + STREAK_WINDOW_MS, 500), 0);
  assert.equal(streak.delay(1001 + STREAK_WINDOW_MS, 500), 500);
});

test("a dismissed tooltip ends the streak", () => {
  const streak = createTooltipStreak();
  streak.left(1000);
  streak.end();
  assert.equal(streak.delay(1001, 500), 500);
});

test("the delay is read from a CSS time, in either unit", () => {
  assert.equal(parseDuration("500ms"), 500);
  assert.equal(parseDuration(" .5s "), 500);
  assert.equal(parseDuration(""), 0);
});
