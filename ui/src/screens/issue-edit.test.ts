import { test } from "node:test";
import assert from "node:assert/strict";

import { loadStore } from "../store/store.ts";
import { issue } from "../test/fixtures.ts";
import { cannotWrite, editorAction, hasEdits, textChange, toggled, withState, withText } from "./issue-edit.ts";

const press = (key: string, mods: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) => ({
  key,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  ...mods,
});

test("Ctrl+Enter or Cmd+Enter saves, Esc cancels, a plain Enter is a new line", () => {
  assert.equal(editorAction(press("Enter", { ctrlKey: true })), "save");
  assert.equal(editorAction(press("Enter", { metaKey: true })), "save");
  assert.equal(editorAction(press("Enter")), null);
  assert.equal(editorAction(press("Enter", { ctrlKey: true, shiftKey: true })), null);
  assert.equal(editorAction(press("Escape")), "cancel");
  assert.equal(editorAction(press("e")), null);
});

test("only the texts that differ are sent, and nothing when none does", () => {
  const shown = { title: "Fix the sync", body: "Steps" };
  assert.equal(textChange(shown, "Fix the sync", "Steps"), null);
  assert.equal(textChange(shown, "  Fix the sync ", "Steps"), null, "spaces around the title are not a change");
  assert.deepEqual(textChange(shown, "Fix the sync loop", "Steps"), { title: "Fix the sync loop", body: null });
  assert.deepEqual(textChange(shown, "Fix the sync", "Steps\n\nMore"), { title: null, body: "Steps\n\nMore" });
  assert.equal(hasEdits(shown, "Fix the sync", "Steps"), false);
  assert.equal(hasEdits(shown, "Fix", "Steps"), true);
});

test("an edit and a close show at once, waiting for GitHub", () => {
  const store = loadStore({ issues: [issue(1), issue(2)], project_items: [], projects: [], comments: [] });

  const edited = withText(store, "I_1", { title: "Renamed", body: null });
  assert.equal(edited.issues.get("I_1")?.title, "Renamed");
  assert.equal(edited.issues.get("I_1")?.body, "");
  assert.deepEqual(edited.issues.get("I_1")?.write, { state: "Pending" });
  assert.equal(edited.issues.get("I_2"), store.issues.get("I_2"), "other issues are untouched");
  assert.equal(store.issues.get("I_1")?.title, "Issue 1", "the old store is not changed");

  const closed = withState(store, "I_1", toggled("Open"));
  assert.equal(closed.issues.get("I_1")?.state, "Closed");
  assert.equal(toggled("Closed"), "Open");
  assert.equal(withText(store, "I_9", { title: "x", body: null }), store, "an issue not loaded changes nothing");
});

test("a new issue cannot be changed before GitHub gives it its number", () => {
  assert.equal(cannotWrite(issue(1)), null);
  assert.match(cannotWrite(issue(0, { node_id: "new-1" })) ?? "", /not on GitHub yet/);
});
