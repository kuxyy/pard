import { test } from "node:test";
import assert from "node:assert/strict";
import { loadStore } from "../store/store.ts";
import { issue } from "../test/fixtures.ts";
import { membershipChoices, withMembership } from "./membership.ts";

const bug = { name: "bug", color: "d73a4a" };
const local = { name: "Bug", color: "aabbcc" };
const docs = { name: "docs", color: "" };
const dev = { login: "alex", avatar_url: "" };

test("mixed selection adds only missing labels using each repository's color, even on replay", () => {
  const issues = [issue(1, { labels: [bug, docs] }), issue(2, { repo: "other/app" })];
  const store = loadStore({ issues, projects: [], comments: [], project_items: [], pull_requests: [] });
  const options = new Map([["other/app", { labels: [local], assignees: [] }]]);
  const choices = membershipChoices("labels", issues, options);
  assert.equal(choices.length, 1);
  const [choice] = choices;
  assert.ok(choice);
  assert.deepEqual([...choice.changes.keys()], ["I_2"]);
  const next = withMembership(withMembership(store, choice), choice);
  assert.equal(next.issues.get("I_1"), issues[0]);
  assert.deepEqual(next.issues.get("I_2")?.labels, [local]);
  assert.deepEqual(store.issues.get("I_2")?.labels, []);
});

test("remove an assignee present on every issue without changing other assignees or labels", () => {
  const sam = { login: "sam", avatar_url: "" };
  const issues = [issue(1, { assignees: [dev, sam], labels: [docs] }), issue(2, { assignees: [dev] })];
  const store = loadStore({ issues, projects: [], comments: [], project_items: [], pull_requests: [] });
  const [choice] = membershipChoices("assignees", issues, new Map());
  assert.ok(choice?.remove);
  const next = withMembership(store, choice);
  assert.deepEqual(next.issues.get("I_1")?.assignees, [sam]);
  assert.deepEqual(next.issues.get("I_1")?.labels, [docs]);
  assert.deepEqual(next.issues.get("I_2")?.assignees, []);
});
