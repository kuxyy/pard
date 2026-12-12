import { test } from "node:test";
import assert from "node:assert/strict";

import { commentsOfIssue, loadStore } from "../store/store.ts";
import { storeSync, type StoreState } from "../store/sync.ts";
import { comment, issue } from "../test/fixtures.ts";
import {
  avatarOf,
  boxAction,
  canChange,
  commentNote,
  isLocal,
  mergeRefused,
  modifierLabel,
  newLocalId,
  newRefusals,
  runCommentWrite,
  shownComments,
  withDeleted,
  withEdited,
  withPosted,
} from "./comment-write.ts";

const keys = { key: "", ctrlKey: false, metaKey: false, altKey: false };

function store() {
  return loadStore({ pull_requests: [],
    issues: [issue(1), issue(2)],
    project_items: [],
    projects: [],
    comments: [
      comment(1, 1, 10, { author_login: "kuxyy", author_avatar_url: "https://avatars/kuxyy" }),
      comment(2, 1, 20),
    ],
  });
}

test("a post shows at once at the end of its issue, by the viewer, pending", () => {
  const id = newLocalId(() => "a");
  assert.equal(id, "pending:a");
  const posted = withPosted(
    store(),
    issue(1),
    id,
    "Looks good",
    { login: "kuxyy", avatarUrl: "https://avatars/kuxyy" },
    new Date("2026-12-11T10:00:00Z"),
  );
  const shown = commentsOfIssue(posted, "kuxyy/pard#1");
  assert.deepEqual(
    shown.map((c) => c.node_id),
    ["IC_1", "IC_2", "pending:a"],
  );
  const mine = shown[2];
  assert.ok(mine !== undefined);
  assert.equal(mine.author_login, "kuxyy");
  assert.equal(mine.body, "Looks good");
  assert.deepEqual(mine.write, { state: "Pending" });
  assert.ok(isLocal(mine));
  assert.equal(commentsOfIssue(posted, "kuxyy/pard#2").length, 0);
});

test("an edit shows its body with a pending mark, a delete hides the comment", () => {
  const edited = withEdited(store(), "IC_1", "Edited");
  assert.equal(edited.comments.get("IC_1")?.body, "Edited");
  assert.deepEqual(edited.comments.get("IC_1")?.write, { state: "Pending" });
  assert.equal(withEdited(store(), "IC_9", "x").comments.size, 2, "an unknown comment changes nothing");
  const deleted = withDeleted(store(), "IC_1");
  assert.deepEqual([...deleted.comments.keys()], ["IC_2"]);
});

test("a refused post leaves the list, and its text goes back in front of what was typed", () => {
  const refused = comment(0, 1, 30, { node_id: "pending:a", body: "Refused", write: { state: "Rejected", reason: "locked" } });
  const list = [comment(1, 1, 10), refused];
  assert.deepEqual(
    shownComments(list).map((c) => c.node_id),
    ["IC_1"],
  );
  // A refused edit stays: GitHub's comment shows again with the reason.
  const refusedEdit = comment(3, 1, 30, { write: { state: "Rejected", reason: "locked" } });
  assert.equal(shownComments([refusedEdit]).length, 1);
  assert.deepEqual(
    newRefusals(list, new Set()).map((c) => c.node_id),
    ["pending:a"],
  );
  assert.deepEqual(newRefusals(list, new Set(["pending:a"])), []);
  assert.equal(mergeRefused("Refused", ""), "Refused");
  assert.equal(mergeRefused("Refused", "Typed since"), "Refused\n\nTyped since");
});

test("only the viewer's comments GitHub has can be edited or deleted", () => {
  const mine = comment(1, 1, 10, { author_login: "kuxyy" });
  assert.ok(canChange(mine, "kuxyy"));
  assert.ok(!canChange(mine, "octo"));
  assert.ok(!canChange(mine, null), "not before the viewer is known");
  assert.ok(!canChange({ ...mine, node_id: "pending:a" }, "kuxyy"), "a post GitHub has not answered");
  assert.equal(avatarOf(store(), "kuxyy"), "https://avatars/kuxyy");
  assert.equal(avatarOf(store(), "nobody"), "");
});

test("each write state says where the comment stands", () => {
  assert.equal(commentNote(null), null);
  assert.deepEqual(commentNote({ state: "Pending" }), { kind: "sending", text: "Saving to GitHub…" });
  assert.equal(commentNote({ state: "Unconfirmed" })?.kind, "sending");
  assert.deepEqual(commentNote({ state: "Retrying", error: "offline" }), {
    kind: "sending",
    text: "Not saved yet, trying again: offline",
  });
  assert.deepEqual(commentNote({ state: "Rejected", reason: "locked" }), {
    kind: "refused",
    text: "GitHub refused the change: locked",
  });
});

test("Ctrl+Enter or Cmd+Enter posts, Esc leaves, anything else types", () => {
  assert.equal(boxAction({ ...keys, key: "Enter", ctrlKey: true }), "post");
  assert.equal(boxAction({ ...keys, key: "Enter", metaKey: true }), "post");
  assert.equal(boxAction({ ...keys, key: "Enter" }), null, "Enter is a new line");
  assert.equal(boxAction({ ...keys, key: "Escape" }), "leave");
  assert.equal(boxAction({ ...keys, key: "r" }), null);
  assert.equal(modifierLabel("MacIntel"), "⌘");
  assert.equal(modifierLabel("Win32"), "Ctrl");
});

test("runCommentWrite releases the Pending overlay before refreshing on a no-op (false) or rejection", async () => {
  const canonical = comment(1, 1, 10, { body: "Canonical" });
  let fetchCount = 0;
  let state: StoreState | undefined;
  const sync = storeSync(
    {
      snapshot: () => Promise.resolve({ issues: [issue(1)], project_items: [], projects: [], comments: [canonical], pull_requests: [] }),
      fetch: () => {
        fetchCount++;
        return Promise.resolve({ issues: [], project_items: [], projects: [], comments: [canonical], pull_requests: [] });
      },
    },
    (s) => (state = s),
  );
  await sync.load();

  let refreshDone: Promise<void> = Promise.resolve();
  const handle = {
    edit: sync.edit,
    refresh: (entity: "Comments", ids: string[]) => {
      refreshDone = sync.changed(entity, ids);
    },
  };

  // No-op edit (engine returned false): overlay must clear before refresh so canonical copy is not left Pending.
  await runCommentWrite(handle, (s) => withEdited(s, "IC_1", "Canonical"), "IC_1", () => Promise.resolve(false));
  await refreshDone;
  assert.equal(fetchCount, 1);
  assert.equal(state?.store.comments.get("IC_1")?.write, null);
  assert.equal(state?.store.comments.get("IC_1")?.body, "Canonical");

  // No-op delete (engine returned false): comment returns without staying deleted.
  await runCommentWrite(handle, (s) => withDeleted(s, "IC_1"), "IC_1", () => Promise.resolve(false));
  await refreshDone;
  assert.equal(fetchCount, 2);
  assert.equal(state?.store.comments.get("IC_1")?.body, "Canonical");

  // Queued edit (engine returned true): no extra refresh; waits for the engine's changed event.
  await runCommentWrite(handle, (s) => withEdited(s, "IC_1", "Queued"), "IC_1", () => Promise.resolve(true));
  assert.equal(fetchCount, 2);
  assert.deepEqual(state?.store.comments.get("IC_1")?.write, { state: "Pending" });

  // Rejected edit: rolls back via refresh and throws a readable message.
  await assert.rejects(
    () => runCommentWrite(handle, (s) => withEdited(s, "IC_1", "Bad"), "IC_1", () => Promise.reject(new Error("locked"))),
    /locked/,
  );
  await refreshDone;
  assert.equal(fetchCount, 3);
  assert.equal(state?.store.comments.get("IC_1")?.write, null);
});
