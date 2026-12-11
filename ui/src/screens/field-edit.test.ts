import { test } from "node:test";
import assert from "node:assert/strict";

import { loadStore } from "../store/store.ts";
import { issue, item, project, unreadProject } from "../test/fixtures.ts";
import { editPlan, filterChoices, withChange, writeNote, type EditTarget } from "./field-edit.ts";
import { listIssues } from "./issue-list.ts";

const ROADMAP = project("P1", "Roadmap", {
  status: [
    ["Backlog", "Backlog"],
    ["Todo", "Todo"],
    ["In progress", "InProgress"],
    ["Done", "Done"],
  ],
  priorityName: "Prioridade",
  priority: [
    ["Urgente", "Urgent"],
    ["Média", "Medium"],
  ],
});
const OTHER = project("P2", "Other", { status: [["Todo", "Todo"]], priority: [["P0", "Urgent"]] });

function store() {
  return loadStore({
    comments: [],
    issues: [issue(1), issue(2), issue(3)],
    project_items: [
      item(1, "P2", { Status: "Todo", Priority: "P0" }),
      item(1, "P1", { Status: "In progress", Prioridade: "Média" }),
      item(2, "P1", {}),
    ],
    projects: [ROADMAP, OTHER],
  });
}

function menu(plan: ReturnType<typeof editPlan>): EditTarget {
  assert.equal(plan.kind, "menu", JSON.stringify(plan));
  return (plan as { target: EditTarget }).target;
}

test("S acts on the item of the first chosen Project that holds the issue, as the list shows it", () => {
  const target = menu(editPlan(store(), "kuxyy/pard#1", "Status", ["P1", "P2"]));
  assert.equal(target.itemId, "PVTI_P1_1");
  assert.equal(target.projectId, "P1");
  assert.equal(target.issueId, "I_1");
  assert.equal(target.fieldName, "Status");
  assert.deepEqual(
    target.choices.map((c) => [c.id, c.name, c.tone]),
    [
      ["P1_status_0", "Backlog", "backlog"],
      ["P1_status_1", "Todo", "todo"],
      ["P1_status_2", "In progress", "in-progress"],
      ["P1_status_3", "Done", "done"],
      [null, "No status", "backlog"],
    ],
  );
  assert.equal(target.current.name, "In progress");

  // Another source order, another Project.
  assert.equal(menu(editPlan(store(), "kuxyy/pard#1", "Status", ["P2", "P1"])).itemId, "PVTI_P2_1");
});

test("P lists no priority first, then the Project's options, through its mapping", () => {
  const target = menu(editPlan(store(), "kuxyy/pard#1", "Priority", ["P1", "P2"]));
  assert.equal(target.fieldName, "Prioridade");
  assert.deepEqual(
    target.choices.map((c) => [c.id, c.name, c.level]),
    [
      [null, "No priority", "none"],
      ["P1_priority_0", "Urgente", "urgent"],
      ["P1_priority_1", "Média", "medium"],
    ],
  );
  assert.equal(target.current.name, "Média");
  // An empty field checks the clearing option.
  assert.equal(menu(editPlan(store(), "kuxyy/pard#2", "Priority", ["P1"])).current.id, null);
  assert.equal(menu(editPlan(store(), "kuxyy/pard#2", "Status", ["P1"])).current.name, "No status");
});

test("an issue in no chosen Project gets a note instead of a menu", () => {
  assert.deepEqual(editPlan(store(), "kuxyy/pard#3", "Status", ["P1"]), {
    kind: "note",
    text: "kuxyy/pard#3 is in no chosen Project, so it has no status to set.",
  });
  assert.equal(editPlan(store(), "kuxyy/pard#9", "Priority", ["P1"]).kind, "note");
});

test("a Project without the field, or not read yet, gets a note", () => {
  const noPriority = loadStore({
    comments: [],
    issues: [issue(1)],
    project_items: [item(1, "P3", {})],
    projects: [project("P3", "Plain", { status: [["Todo", "Todo"]], priorityName: null })],
  });
  assert.deepEqual(editPlan(noPriority, "kuxyy/pard#1", "Priority", ["P3"]), {
    kind: "note",
    text: "Plain has no priority field. Choose one in Sources.",
  });
  const unread = loadStore({
    comments: [],
    issues: [issue(1)],
    project_items: [item(1, "P4", {})],
    projects: [unreadProject("P4", "Fresh")],
  });
  assert.deepEqual(editPlan(unread, "kuxyy/pard#1", "Status", ["P4"]), {
    kind: "note",
    text: "Fresh's fields are not read yet. Try again after the next sync.",
  });
});

test("typing filters the options by name, ignoring case and accents", () => {
  const { choices } = menu(editPlan(store(), "kuxyy/pard#1", "Priority", ["P1"]));
  assert.deepEqual(
    filterChoices(choices, "MEDIA").map((c) => c.name),
    ["Média"],
  );
  assert.deepEqual(
    filterChoices(choices, "ur").map((c) => c.name),
    ["Urgente"],
  );
  assert.equal(filterChoices(choices, "  ").length, 3);
  assert.deepEqual(filterChoices(choices, "zzz"), []);
});

test("a change shows at once on the item, pending, and the list reads it", () => {
  const before = store();
  const target = menu(editPlan(before, "kuxyy/pard#1", "Status", ["P1", "P2"]));
  const done = target.choices.find((c) => c.name === "Done");
  assert.ok(done);
  const after = withChange(before, target, done);

  assert.deepEqual(after.items.get("PVTI_P1_1")?.fields, { Status: "Done", Prioridade: "Média" });
  assert.deepEqual(after.items.get("PVTI_P1_1")?.write, { state: "Pending" });
  assert.equal(before.items.get("PVTI_P1_1")?.fields.Status, "In progress", "a new store, the old one untouched");
  const listed = listIssues(after, ["P1", "P2"]).find((i) => i.key === "kuxyy/pard#1");
  assert.equal(listed?.status, "Done");
  assert.deepEqual(listed?.write, { state: "Pending" });

  // Clearing removes the value, whatever case the item used for the field's name.
  const priority = menu(editPlan(before, "kuxyy/pard#1", "Priority", ["P1"]));
  const none = priority.choices[0];
  assert.ok(none);
  const odd = loadStore({
    comments: [],
    ...{ issues: [issue(1)], projects: [ROADMAP] },
    project_items: [item(1, "P1", { prioridade: "Média" })],
  });
  assert.deepEqual(withChange(odd, priority, none).items.get("PVTI_P1_1")?.fields, {});
});

test("the write state reads as one line for people", () => {
  assert.equal(writeNote(null), null);
  assert.deepEqual(writeNote({ state: "Pending" }), { kind: "sending", text: "Saving to GitHub…" });
  assert.deepEqual(writeNote({ state: "Retrying", error: "could not reach GitHub" }), {
    kind: "sending",
    text: "Not saved yet, trying again: could not reach GitHub",
  });
  assert.deepEqual(writeNote({ state: "Rejected", reason: "no access" }), {
    kind: "refused",
    text: "GitHub refused the change: no access",
  });
});
