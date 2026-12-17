import assert from "node:assert/strict";
import { test } from "node:test";
import { parseRefusal, problemText } from "./use-event.ts";

test("a failed command is shown as the engine's message, or as it is", () => {
  assert.equal(problemText("The engine said no."), "The engine said no.");
  assert.equal(problemText(new Error("boom")), "boom");
  assert.equal(problemText(7), "7");
});

test("a refusal is read from the engine's error, and anything else lands at the foot", () => {
  assert.deepEqual(parseRefusal({ code: "name-taken", message: "There is already one." }), {
    code: "name-taken",
    message: "There is already one.",
  });
  assert.deepEqual(parseRefusal("The window lost the engine."), { code: "", message: "The window lost the engine." });
  assert.deepEqual(parseRefusal(new Error("boom")), { code: "", message: "boom" });
  assert.deepEqual(parseRefusal({ code: 3 }), { code: "", message: "[object Object]" });
});
