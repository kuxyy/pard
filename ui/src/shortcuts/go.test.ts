import { test } from "node:test";
import assert from "node:assert/strict";

import { goKey } from "./go.ts";

const press = (key: string, extra: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean }> = {}) => ({
  key,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  ...extra,
});

test("G then I jumps to the issue list, G then P to the pull requests, G then S to the sources", () => {
  const g = goKey(false, press("g"), false);
  assert.deepEqual(g, { pending: true, jump: null, consumed: true });
  assert.deepEqual(goKey(true, press("i"), false), { pending: false, jump: "issues", consumed: true });
  assert.deepEqual(goKey(true, press("b"), false), { pending: false, jump: "board", consumed: true });
  assert.deepEqual(goKey(true, press("p"), false), { pending: false, jump: "prs", consumed: true });
  assert.deepEqual(goKey(true, press("S"), false), { pending: false, jump: "sources", consumed: true });
  assert.deepEqual(goKey(true, press("n"), false), { pending: false, jump: "inbox", consumed: true });
  assert.deepEqual(goKey(true, press("t"), false), { pending: false, jump: "timeline", consumed: true });
  assert.deepEqual(goKey(true, press("d"), false), { pending: false, jump: "split", consumed: true });
  // G L is the list too: the same as G I.
  assert.deepEqual(goKey(true, press("l"), false), { pending: false, jump: "issues", consumed: true });
  // Shift on its way to a capital letter keeps the G waiting.
  assert.deepEqual(goKey(true, press("Shift"), false), { pending: true, jump: null, consumed: false });
});

test("a letter without a G, or with no screen, is left to the screen", () => {
  assert.deepEqual(goKey(false, press("i"), false), { pending: false, jump: null, consumed: false });
  assert.deepEqual(goKey(true, press("j"), false), { pending: false, jump: null, consumed: false });
});

test("G never fires while typing or with a modifier, and a modifier cancels a pending G", () => {
  assert.deepEqual(goKey(false, press("g"), true), { pending: false, jump: null, consumed: false });
  assert.deepEqual(goKey(true, press("i"), true), { pending: false, jump: null, consumed: false });
  assert.deepEqual(goKey(false, press("g", { ctrlKey: true }), false), { pending: false, jump: null, consumed: false });
  assert.deepEqual(goKey(true, press("i", { metaKey: true }), false), { pending: false, jump: null, consumed: false });
  assert.deepEqual(goKey(true, press("s", { altKey: true }), false), { pending: false, jump: null, consumed: false });
});
