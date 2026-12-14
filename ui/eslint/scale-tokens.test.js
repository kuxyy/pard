import { test } from "node:test";
import assert from "node:assert/strict";
import { parseDuration } from "../src/screens/tooltip-streak.ts";
import { SCALE_TOKENS } from "./scale-rule.js";

// The tooltip reads these at run time, and a token that does not parse reads as 0: tooltips at
// once, or no streak, with no warning.
test("the tooltip's times in scale.css are plain CSS times", () => {
  for (const token of ["--delay-tooltip", "--delay-tooltip-streak"]) {
    const value = SCALE_TOKENS.get(token) ?? "";
    assert.ok(parseDuration(value) > 0, `${token} must be a time such as 300ms in src/themes/scale.css, not "${value}"`);
  }
});
