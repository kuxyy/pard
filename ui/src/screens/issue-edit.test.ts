import { test } from "node:test";
import assert from "node:assert/strict";

import { loadStore } from "../store/store.ts";
import { issue } from "../test/fixtures.ts";
import {
  bulkStatePlan,
  cannotWrite,
  deletableIssues,
  deleteQuestion,
  editorAction,
  hasEdits,
  textChange,
  toggled,
  withBulkState,
  withState,
  withText,
  withoutIssues,
} from "./issue-edit.ts";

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
  const store = loadStore({ issues: [issue(1), issue(2)], comments: [], pull_requests: [] });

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

test("bulkStatePlan closes when any eligible issue is open, reopens when all are closed, and skips new issues", () => {
  const s = loadStore({ pull_requests: [],
    comments: [],
    issues: [
      issue(1, { state: "Open" }),
      issue(2, { state: "Closed" }),
      issue(3, { state: "Open" }),
      issue(0, { node_id: "new-1", state: "Open" }),
    ],
    });

  // Mixed open + closed + new: closes only the open eligible ones (#1 and #3), skips new-1.
  const mixed = bulkStatePlan(s, ["kuxyy/pard#1", "kuxyy/pard#2", "kuxyy/pard#3", "kuxyy/pard#new-1"]);
  assert.equal(mixed.state, "Closed");
  assert.deepEqual(mixed.issueIds, ["I_1", "I_3"]);
  assert.equal(mixed.skipped, 1);
  assert.equal(mixed.note, null);

  // Single-pass optimistic update closes both at once.
  const closed = withBulkState(s, mixed.issueIds, mixed.state);
  assert.equal(closed.issues.get("I_1")?.state, "Closed");
  assert.deepEqual(closed.issues.get("I_1")?.write, { state: "Pending" });
  assert.equal(closed.issues.get("I_3")?.state, "Closed");
  assert.equal(closed.issues.get("I_2"), s.issues.get("I_2"), "already closed issue untouched");

  // All closed: reopens all of them.
  const allClosed = bulkStatePlan(closed, ["kuxyy/pard#1", "kuxyy/pard#2"]);
  assert.equal(allClosed.state, "Open");
  assert.deepEqual(allClosed.issueIds, ["I_1", "I_2"]);
  assert.equal(allClosed.skipped, 0);

  // Only a new issue: returns a note and no writes.
  const onlyNew = bulkStatePlan(s, ["kuxyy/pard#new-1"]);
  assert.deepEqual(onlyNew.issueIds, []);
  assert.match(onlyNew.note ?? "", /not on GitHub yet/);
});

test("only issues GitHub has can be deleted, and they leave the store at once", () => {
  const s = loadStore({ pull_requests: [], comments: [], issues: [issue(1), issue(2), issue(0, { node_id: "new-1" })] });

  const picked = deletableIssues(s, ["kuxyy/pard#1", "kuxyy/pard#new-1", "kuxyy/pard#9"]);
  assert.deepEqual(picked.map((i) => i.node_id), ["I_1"]);
  assert.equal(deleteQuestion(picked), "Delete kuxyy/pard#1?");
  assert.equal(deleteQuestion([issue(1), issue(2)]), "Delete 2 issues?");

  const after = withoutIssues(s, ["I_1"]);
  assert.deepEqual([...after.issues.keys()].sort(), ["I_2", "new-1"]);
  assert.equal(withoutIssues(s, ["I_9"]), s, "nothing to take out: the same store");
});
