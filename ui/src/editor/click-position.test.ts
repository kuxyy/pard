import { test } from "node:test";
import assert from "node:assert/strict";

import { sourceOffset } from "./click-position.ts";

test("a click after a word lands after that word in the source, past the marks before it", () => {
  const source = "# Title\n\nSome **bold** text and more";
  assert.equal(sourceOffset(source, "TitleSome bold", 0.5), source.indexOf("bold") + 4);
});

test("a click in the middle of the spaces after a word lands one character on", () => {
  const source = "alpha beta gamma";
  assert.equal(sourceOffset(source, "alpha beta ", 0.7), "alpha beta".length + 1);
});

test("a word found twice is taken where the click's ratio says it is", () => {
  const source = "one two\n\nthree one four";
  assert.equal(sourceOffset(source, "three one", 0.8), source.lastIndexOf("one") + 3);
  assert.equal(sourceOffset(source, "one", 0.05), 3);
});

test("with no word to go by, the place is the ratio of the way through", () => {
  assert.equal(sourceOffset("0123456789", "", 0.5), 5);
  assert.equal(sourceOffset("0123456789", "", 2), 10);
});
