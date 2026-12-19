import { test } from "node:test";
import assert from "node:assert/strict";

import { updateText } from "./update.ts";

const restart = { version: "0.2.0", how: { kind: "Restart" as const } };
const download = { version: "0.2.0", how: { kind: "Download" as const, url: "https://github.com/kuxyy/pard/releases/tag/v0.2.0" } };

test("nothing newer: no button", () => {
  assert.equal(updateText({ kind: "none" }), null);
});

test("the button says what it does: an AppImage restarts, a .deb install downloads", () => {
  assert.deepEqual(updateText({ kind: "found", update: restart }), {
    label: "Update",
    tooltip: "pard 0.2.0 is out. Install it and restart.",
  });
  assert.deepEqual(updateText({ kind: "found", update: download }), {
    label: "Update",
    tooltip: "pard 0.2.0 is out. Download it from GitHub.",
  });
});

test("while installing it says so, and a failure says why", () => {
  assert.equal(updateText({ kind: "installing", update: restart })?.label, "Updating");
  assert.match(updateText({ kind: "failed", update: restart, problem: "signature mismatch." })?.tooltip ?? "", /failed: signature mismatch\. Try again\.$/);
});
