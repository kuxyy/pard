import { test } from "node:test";
import assert from "node:assert/strict";

import { comment, issue, milestone, planned, planningStore, repoPlanning } from "../test/fixtures.ts";
import { buildRows, listIssues } from "./issue-list.ts";
import { detailAction, initial, issueDetail, labelColor, longDate, stepOpen } from "./issue-detail.ts";
import { statusEntries } from "./planning.ts";

const keys = { key: "", ctrlKey: false, metaKey: false, altKey: false };
const NOW = new Date(2026, 11, 17, 12, 0, 0);

test("a label's dot takes its GitHub color only when it is six hex digits", () => {
  // eslint-disable-next-line pard/no-literal-colors-ts -- a label's GitHub color is data under test, not a theme color
  assert.equal(labelColor("d73a4a"), "#d73a4a");
  // eslint-disable-next-line pard/no-literal-colors-ts -- as above
  assert.equal(labelColor("0E8A16"), "#0E8A16");
  assert.equal(labelColor(""), null);
  assert.equal(labelColor("red"), null);
  assert.equal(labelColor("d73a4a;background:url(x)"), null);
  // eslint-disable-next-line pard/no-literal-colors-ts -- as above
  assert.equal(labelColor("#d73a4a"), null);
});

test("an assignee without an avatar shows the first letter of the login", () => {
  assert.equal(initial("octocat"), "O");
  assert.equal(initial(" kuxyy"), "K");
  assert.equal(initial(""), "?");
});

test("the detail's date has the year", () => {
  assert.equal(longDate("2026-12-09T15:00:00Z", "UTC"), "Dec 9, 2026");
  assert.equal(longDate("not a date"), "");
});

test("E edits, C creates and Shift+C closes or reopens, whatever Caps Lock says", () => {
  const press = (key: string, shiftKey = false) => ({ ...keys, key, shiftKey });
  assert.equal(detailAction(press("e"), false), "edit");
  assert.equal(detailAction(press("c"), false), "create");
  assert.equal(detailAction(press("C", true), false), "toggle-state");
  assert.equal(detailAction(press("C"), false), "create", "Caps Lock alone");
  assert.equal(detailAction(press("c", true), false), "toggle-state", "Shift with Caps Lock");
  assert.equal(detailAction(press("C", true), true), null, "never while typing");
});

test("the detail shows the issue's own status, priority, estimate and milestone, with their markers", () => {
  const store = planningStore(
    [planned(1, { status: ["In progress", "Started"], priority: "P0", effort: "M", milestone: [3, "v1"] }, { labels: [{ name: "bug", color: "d73a4a" }] })],
    [repoPlanning("kuxyy/pard")],
    [milestone("kuxyy/pard", 3, "v1", "2026-12-10")],
  );
  const detail = issueDetail(store, "kuxyy/pard#1", NOW);
  assert.ok(detail);
  assert.equal(detail.status, "In progress");
  assert.equal(detail.statusTone, "in-progress");
  assert.equal(detail.priority, "P0");
  assert.equal(detail.priorityLevel, "urgent");
  assert.equal(detail.estimate, "M");
  assert.deepEqual(detail.milestone, { title: "v1", detail: "Dec 10 · overdue", overdue: true });
});

test("an issue with nothing planned shows nothing, and a milestone with no date or no longer open still shows", () => {
  const store = planningStore(
    [issue(1), planned(2, { milestone: [4, "Someday"] }), planned(3, { milestone: [5, "Old"] })],
    [],
    [milestone("kuxyy/pard", 4, "Someday"), milestone("kuxyy/pard", 5, "old", "2999-01-02", "closed")],
  );
  const bare = issueDetail(store, "kuxyy/pard#1", NOW);
  assert.deepEqual([bare?.status, bare?.statusTone, bare?.priority, bare?.priorityLevel, bare?.estimate, bare?.milestone], [null, null, null, "none", null, null]);
  assert.deepEqual(issueDetail(store, "kuxyy/pard#2", NOW)?.milestone, { title: "Someday", detail: null, overdue: false });
  assert.deepEqual(issueDetail(store, "kuxyy/pard#3", NOW)?.milestone, { title: "Old", detail: "Jan 2, 2999", overdue: false });
});

test("the detail names linked issues the store holds and marks the others", () => {
  const store = planningStore(
    [
      issue(1, { sub_issues: ["I_2", "I_9"], blocked_by: ["I_3"] }),
      issue(2, { title: "Child" }),
      issue(3, { title: "Blocker", state: "Closed" }),
    ],
    [],
  );
  const detail = issueDetail(store, "kuxyy/pard#1");
  assert.ok(detail);
  assert.deepEqual(detail.subIssues, [
    { nodeId: "I_2", key: "kuxyy/pard#2", title: "Child", state: "Open" },
    { nodeId: "I_9", key: null, title: null, state: null },
  ]);
  assert.deepEqual(detail.blockedBy, [{ nodeId: "I_3", key: "kuxyy/pard#3", title: "Blocker", state: "Closed" }]);
});

test("an issue the store no longer holds has no detail", () => {
  assert.equal(issueDetail(planningStore([issue(1)], []), "kuxyy/pard#2"), null);
});

test("J/K in the detail walk the list order, stop at the ends and do nothing outside the list", () => {
  const store = planningStore(
    [planned(1, { status: ["Todo", "Planned"] }), planned(2, { status: ["Done", "Completed"] }), issue(3)],
    [repoPlanning("kuxyy/pard")],
  );
  // Todo: #1; Done: #2; No status: #3.
  const issues = listIssues(store);
  const rows = buildRows(issues, statusEntries(store, ["kuxyy/pard"], issues.map((i) => i.issue)));
  assert.equal(stepOpen(rows, "kuxyy/pard#1", 1), "kuxyy/pard#2");
  assert.equal(stepOpen(rows, "kuxyy/pard#2", 1), "kuxyy/pard#3");
  assert.equal(stepOpen(rows, "kuxyy/pard#2", -1), "kuxyy/pard#1");
  assert.equal(stepOpen(rows, "kuxyy/pard#3", 1), null);
  assert.equal(stepOpen(rows, "kuxyy/pard#1", -1), null);
  assert.equal(stepOpen(rows, "kuxyy/pard#7", 1), null);
});

test("the detail's keys: Esc goes back, J/K step, S P M and Shift+E plan, nothing while typing or with a modifier", () => {
  assert.equal(detailAction({ ...keys, key: "Escape" }, false), "back");
  assert.equal(detailAction({ ...keys, key: "j" }, false), "next");
  assert.equal(detailAction({ ...keys, key: "J" }, false), "next");
  assert.equal(detailAction({ ...keys, key: "k" }, false), "previous");
  assert.equal(detailAction({ ...keys, key: "s" }, false), "status");
  assert.equal(detailAction({ ...keys, key: "P" }, false), "priority");
  assert.equal(detailAction({ ...keys, key: "m" }, false), "milestone");
  assert.equal(detailAction({ ...keys, key: "E", shiftKey: true }, false), "estimate");
  assert.equal(detailAction({ ...keys, key: "e" }, false), "edit");
  assert.equal(detailAction({ ...keys, key: "l" }, false), "labels");
  assert.equal(detailAction({ ...keys, key: "A" }, false), "assignees");
  assert.equal(detailAction({ ...keys, key: "l" }, true), null);
  assert.equal(detailAction({ ...keys, key: "a" }, true), null);
  assert.equal(detailAction({ ...keys, key: "s" }, true), null);
  assert.equal(detailAction({ ...keys, key: "m" }, true), null);
  // Arrows scroll the description.
  assert.equal(detailAction({ ...keys, key: "ArrowDown" }, false), null);
  assert.equal(detailAction({ ...keys, key: "j" }, true), null);
  assert.equal(detailAction({ ...keys, key: "Escape" }, true), null);
  assert.equal(detailAction({ ...keys, key: "j", ctrlKey: true }, false), null);
  // R (reply) goes to the comment box; typing an r in a field is just a letter.
  assert.equal(detailAction({ ...keys, key: "r" }, false), "comment");
  assert.equal(detailAction({ ...keys, key: "R" }, false), "comment");
  assert.equal(detailAction({ ...keys, key: "r" }, true), null);
  // Enter and Delete act on a new issue GitHub refused; never while typing.
  assert.equal(detailAction({ ...keys, key: "Enter" }, false), "reopen");
  assert.equal(detailAction({ ...keys, key: "Delete" }, false), "discard");
  assert.equal(detailAction({ ...keys, key: "Delete" }, true), null);
});

test("the detail lists its issue's comments oldest first, and none of another issue's", () => {
  const base = planningStore([issue(1), issue(2)], []);
  const store = { ...base, comments: new Map([comment(2, 1, 30), comment(1, 1, 10), comment(3, 2, 5)].map((c) => [c.node_id, c])) };
  assert.deepEqual(issueDetail(store, "kuxyy/pard#1")?.comments.map((c) => c.node_id), ["IC_1", "IC_2"]);
  assert.deepEqual(issueDetail(store, "kuxyy/pard#2")?.comments.map((c) => c.node_id), ["IC_3"]);
  assert.deepEqual(issueDetail(planningStore([issue(1)], []), "kuxyy/pard#1")?.comments, []);
});
