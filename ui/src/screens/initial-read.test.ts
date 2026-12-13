import { test } from "node:test";
import assert from "node:assert/strict";

import type { InitialReadView } from "../ipc/bindings.ts";
import { initialReadPercent, initialReadRunning, initialReadText, overallReadPercent } from "./initial-read.ts";

function read(phase: InitialReadView["phase"], pages: number, pages_total: number | null, items: number): InitialReadView {
  return { what: "issues of kuxyy/pard", phase, pages, pages_total, items };
}

test("the initial read runs until every scope is done", () => {
  assert.equal(initialReadRunning([]), false, "nothing reported, nothing to show");
  assert.equal(initialReadRunning([read("Done", 3, 3, 250), read("Waiting", 0, null, 0)]), true);
  assert.equal(initialReadRunning([read("Done", 3, 3, 250), read("Reading", 1, null, 100)]), true);
  assert.equal(initialReadRunning([read("Done", 3, 3, 250), read("Done", 0, null, 0)]), false);
});

test("each scope says how far it got, with the total when GitHub said it", () => {
  assert.equal(initialReadText(read("Waiting", 0, null, 0)), "waiting");
  assert.equal(initialReadText(read("Reading", 0, null, 0)), "starting");
  assert.equal(initialReadText(read("Reading", 2, 5, 200)), "page 2 of 5 · 200 items");
  assert.equal(initialReadText(read("Reading", 1, null, 1)), "page 1 · 1 item");
  assert.equal(initialReadText(read("Done", 3, 3, 250)), "done · 250 items");
  assert.equal(initialReadText(read("Done", 0, null, 0)), "done", "read in full in an earlier run");
});

test("the bar fills only when the number of pages is known", () => {
  assert.equal(initialReadPercent(read("Reading", 2, 5, 200)), 40);
  assert.equal(initialReadPercent(read("Reading", 2, null, 200)), null);
  assert.equal(initialReadPercent(read("Waiting", 0, null, 0)), 0);
  assert.equal(initialReadPercent(read("Done", 3, 3, 250)), 100);
});

test("the overall percent is the mean of the scopes whose share is known", () => {
  const read = (phase: "Waiting" | "Reading" | "Done", pages: number, pages_total: number | null) => ({
    what: "x",
    phase,
    pages,
    pages_total,
    items: 0,
  });
  assert.equal(overallReadPercent([read("Done", 3, 3), read("Reading", 1, 4), read("Waiting", 0, null)]), 42);
  // A scope with no known share is left out, not counted as zero.
  assert.equal(overallReadPercent([read("Done", 3, 3), read("Reading", 2, null)]), 100);
  assert.equal(overallReadPercent([read("Reading", 2, null)]), null);
  assert.equal(overallReadPercent([]), null);
});
