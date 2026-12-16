import { test } from "node:test";
import assert from "node:assert/strict";

import { loadStore } from "../store/store.ts";
import { issue, item, project } from "../test/fixtures.ts";
import { editPlan, bulkEditPlan } from "./field-edit.ts";
import { filterIssues, NO_FILTERS } from "./issue-list.ts";
import { openScope, scopedIssues, scopeFor, showsIn, workflowStore } from "./scope.ts";

// The Project's scope (ADR-0011 decision 9): its items plus every issue of its linked
// repositories, read through its workflow alone.

const APP = { kind: "project", id: "PVT_app" } as const;
const CHOSEN = [{ id: "PVT_other" }, { id: "PVT_app" }];

function store() {
  return loadStore({
    pull_requests: [],
    comments: [],
    issues: [
      issue(1),
      issue(2),
      issue(3, { state: "Closed" }),
      issue(4, { repo: "acme/elsewhere" }),
      issue(5, { repo: "acme/stray" }),
    ],
    project_items: [
      item(1, "PVT_other", { Status: "Done" }),
      item(1, "PVT_app", { Status: "Todo" }),
      item(2, "PVT_other", { Status: "Done" }),
      item(5, "PVT_app", { Status: "Todo" }),
    ],
    projects: [
      { ...project("PVT_app", "App"), repositories: ["kuxyy/pard"] },
      { ...project("PVT_other", "Other"), repositories: ["acme/elsewhere"] },
    ],
  });
}

const listed = () => scopedIssues(workflowStore(store(), APP), [APP.id]);
const keys = () => listed().map((i) => i.key);

test("an item of a repository the Project does not link still shows", () => {
  assert.ok(keys().includes("acme/stray#5"));
});

test("an issue of a linked repository shows without an item, open or closed, with no status", () => {
  const byKey = new Map(listed().map((i) => [i.key, i]));
  assert.equal(byKey.get("kuxyy/pard#2")?.status, null);
  assert.equal(byKey.get("kuxyy/pard#3")?.issue.state, "Closed");
});

test("an issue of another repository with no item in the Project does not show", () => {
  assert.deepEqual(keys().sort(), ["acme/stray#5", "kuxyy/pard#1", "kuxyy/pard#2", "kuxyy/pard#3"]);
});

test("inside a Project its workflow alone is used; All issues keeps every Project's", () => {
  assert.equal(listed().find((i) => i.key === "kuxyy/pard#1")?.status, "Todo");
  const all = scopedIssues(workflowStore(store(), { kind: "all" }), ["PVT_other", "PVT_app"]);
  assert.equal(all.length, 5);
  assert.equal(all.find((i) => i.key === "kuxyy/pard#1")?.status, "Done");
});

test("S and P on an issue without an item in the Project say it is not in it yet", () => {
  const view = workflowStore(store(), APP);
  assert.deepEqual(editPlan(view, "kuxyy/pard#2", "Status", [APP.id]), {
    kind: "note",
    text: "kuxyy/pard#2 is not in this Project yet, so it has no status to set.",
  });
  assert.deepEqual(bulkEditPlan(view, ["kuxyy/pard#2", "kuxyy/pard#3"], "Priority", [APP.id]), {
    kind: "note",
    text: "None of the 2 selected issues are in this Project yet, so they have no priority to set.",
  });
});

test("the repository filter keeps one repository", () => {
  const only = filterIssues(listed(), { ...NO_FILTERS, repo: "acme/stray" });
  assert.deepEqual(only.map((i) => i.key), ["acme/stray#5"]);
});

test("the app starts in the first chosen Project, or All issues with none", () => {
  assert.deepEqual(openScope(null, CHOSEN), { kind: "project", id: "PVT_other" });
  assert.deepEqual(openScope(null, []), { kind: "all" });
  assert.deepEqual(openScope(APP, CHOSEN), APP);
  assert.deepEqual(openScope({ kind: "all" }, CHOSEN), { kind: "all" });
  // A Project no longer chosen leaves its scope.
  assert.deepEqual(openScope(APP, [{ id: "PVT_other" }]), { kind: "project", id: "PVT_other" });
});

test("an issue opened from outside the list moves to a scope that shows it", () => {
  const s = store();
  const outside = { node_id: "I_4", repo: "acme/elsewhere" };
  assert.equal(showsIn(s, APP.id, outside), false);
  assert.equal(scopeFor(s, APP, CHOSEN, { node_id: "I_2", repo: "kuxyy/pard" }), APP);
  assert.deepEqual(scopeFor(s, APP, CHOSEN, outside), { kind: "project", id: "PVT_other" });
  assert.deepEqual(scopeFor(s, APP, CHOSEN, { node_id: "I_9", repo: "acme/none" }), { kind: "all" });
});
