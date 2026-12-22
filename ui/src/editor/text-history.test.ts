import { test } from "node:test";
import assert from "node:assert/strict";
import { record, redo, startHistory, undo, type TextHistory } from "./text-history.ts";

/** Every text on the way back to the first, the present one first. */
function wayBack(history: TextHistory): string[] {
  const texts = [history.present];
  let at = history;
  for (let next = undo(at); next !== at && next.present !== at.present; next = undo(at)) {
    texts.push(next.present);
    at = next;
  }
  return texts;
}

const typed = (from: TextHistory, text: string) => [...text].reduce((h, c) => record(h, h.present + c), from);

test("wiping the text by accident is one step back", () => {
  const wiped = record(startHistory("Barra lateral: padronizar"), "x");
  assert.equal(undo(wiped).present, "Barra lateral: padronizar");
  const emptied = record(startHistory("Barra lateral: padronizar"), "");
  assert.equal(undo(emptied).present, "Barra lateral: padronizar");
});

test("the text comes back whole after a wipe and more typing", () => {
  const after = typed(record(startHistory("Fix the sync loop"), ""), "oops then more");
  assert.equal(wayBack(after).at(-1), "Fix the sync loop");
  assert.ok(wayBack(after).includes(""), "the typing and the wipe are apart");
});

test("typing goes back a word at a time, not a letter at a time", () => {
  const texts = wayBack(typed(startHistory("Fix"), " the loop"));
  assert.equal(texts[0], "Fix the loop");
  assert.equal(texts.at(-1), "Fix");
  assert.ok(texts.length <= 4, `three words' worth of steps at most: ${JSON.stringify(texts)}`);
  assert.ok(texts.some((t) => t.trimEnd() === "Fix the"), `a stop between the words: ${JSON.stringify(texts)}`);
});

test("backspacing letter by letter is one step, apart from the typing before it", () => {
  let h = typed(startHistory("Fix"), "ed");
  for (const text of ["Fixe", "Fix", "Fi"]) h = record(h, text);
  assert.deepEqual(wayBack(h), ["Fi", "Fixed", "Fix"]);
});

test("a paste is its own step", () => {
  const h = record(typed(startHistory(""), "a"), "a pasted text");
  assert.deepEqual(wayBack(h), ["a pasted text", "a", ""]);
});

test("redo walks forward again, and typing drops what was ahead", () => {
  const h = record(startHistory("one"), "a whole new title");
  assert.equal(redo(undo(h)).present, "a whole new title");
  const branched = record(undo(h), "one!");
  assert.equal(redo(branched).present, "one!", "nothing is ahead after a new change");
});

test("the ends change nothing", () => {
  const h = startHistory("one");
  assert.deepEqual(undo(h), h);
  assert.deepEqual(redo(h), h);
  assert.deepEqual(record(h, "one"), h, "the same text is no step");
});
