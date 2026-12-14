import { test } from "node:test";
import assert from "node:assert/strict";

import { createHintStore, hint } from "./hint-store.ts";

const list = [hint("search", "list.search")];
const detail = [hint("back", "detail.back")];
const box = [hint("leave", "box.leave")];

test("the footer shows the most specific hints, and falls back as they go away", () => {
  const store = createHintStore();
  let told = 0;
  store.subscribe(() => told++);
  assert.deepEqual(store.current(), []);
  const closeBox = store.show("focus", box);
  // A page that renders later does not take over from the focused box.
  const closeList = store.show("page", list);
  const closeDetail = store.show("over", detail);
  assert.equal(store.current(), box);
  closeBox();
  assert.equal(store.current(), detail);
  closeDetail();
  assert.equal(store.current(), list);
  closeList();
  assert.deepEqual(store.current(), []);
  assert.equal(told, 4);
});

test("of two at one level, the newer wins", () => {
  const store = createHintStore();
  store.show("page", list);
  store.show("page", detail);
  assert.equal(store.current(), detail);
});
