import { test } from "node:test";
import assert from "node:assert/strict";
import { flattenOptions, placeBox, shownLabel, stepActive, type SelectItem } from "./select-menu.ts";

const FONTS: SelectItem[] = [
  { label: "Bundled", options: [{ value: "", label: "Geist (bundled default)" }] },
  { label: "Installed", options: [{ value: "Verdana", label: "Verdana" }] },
  { value: "other", label: "Other" },
];

test("grouped and flat options walk in the order the menu shows them", () => {
  assert.deepEqual(
    flattenOptions(FONTS).map((o) => o.value),
    ["", "Verdana", "other"],
  );
});

test("the trigger reads the chosen label, and never another option's", () => {
  const options = flattenOptions(FONTS);
  assert.equal(shownLabel(options, ""), "Geist (bundled default)");
  assert.equal(shownLabel(options, "Verdana"), "Verdana");
  assert.equal(shownLabel(options, "v9.9.9"), "v9.9.9");
  assert.equal(shownLabel([], ""), "—");
});

test("the arrows wrap at both ends", () => {
  assert.equal(stepActive(0, 1, 3), 1);
  assert.equal(stepActive(2, 1, 3), 0);
  assert.equal(stepActive(0, -1, 3), 2);
  assert.equal(stepActive(0, 1, 0), 0);
});

test("the menu opens under the trigger, above it without room, and stays in the window", () => {
  const view = { width: 800, height: 600 };
  const size = { width: 200, height: 264 };
  assert.deepEqual(placeBox({ left: 100, top: 40, bottom: 72 }, size, view), { top: 76, left: 100, origin: "0px top" });
  assert.deepEqual(placeBox({ left: 100, top: 500, bottom: 532 }, size, view), { top: 232, left: 100, origin: "0px bottom" });
  assert.deepEqual(placeBox({ left: 700, top: 40, bottom: 72 }, size, view), { top: 76, left: 592, origin: "108px top" });
  assert.deepEqual(placeBox({ left: -20, top: 100, bottom: 132 }, size, { width: 800, height: 300 }), { top: 28, left: 8, origin: "0px top" });
});
