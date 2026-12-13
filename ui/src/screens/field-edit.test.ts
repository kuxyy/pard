import { test } from "node:test";
import assert from "node:assert/strict";

import { loadStore } from "../store/store.ts";
import { issue, item, project, unreadProject } from "../test/fixtures.ts";
import {
  bulkEditPlan,
  editPlan,
  filterChoices,
  resolveBulkChoice,
  withBulkChanges,
  withChange,
  writeNote,
  type BulkEditTarget,
  type EditTarget,
} from "./field-edit.ts";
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
  return loadStore({ pull_requests: [],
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
  const noPriority = loadStore({ pull_requests: [],
    comments: [],
    issues: [issue(1)],
    project_items: [item(1, "P3", {})],
    projects: [project("P3", "Plain", { status: [["Todo", "Todo"]], priorityName: null })],
  });
  assert.deepEqual(editPlan(noPriority, "kuxyy/pard#1", "Priority", ["P3"]), {
    kind: "note",
    text: "Plain has no priority field. Choose one in Sources.",
  });
  const unread = loadStore({ pull_requests: [],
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
    pull_requests: [],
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

test("bulkEditPlan maps cross-project options by name and semantic meaning/level, skipping unmatched", () => {
  const projA = project("PA", "Alpha", {
    status: [
      ["Backlog", "Backlog"],
      ["Todo", "Todo"],
      ["In progress", "InProgress"],
      ["Done", "Done"],
    ],
    priority: [
      ["P0", "Urgent"],
      ["P1", "High"],
    ],
  });
  const projB = project("PB", "Beta", {
    status: [
      ["To Do", "Todo"],
      ["Done", "Done"],
    ],
    priorityName: "Severity",
    priority: [
      ["Critical", "Urgent"],
      ["High", "High"],
    ],
  });
  const s = loadStore({ pull_requests: [],
    comments: [],
    issues: [issue(1), issue(2), issue(3)],
    project_items: [
      item(1, "PA", { Status: "Backlog", Priority: "P0" }),
      item(2, "PB", { Status: "To Do", Severity: "Critical" }),
      // Issue 3 is in no chosen Project -> skipped.
    ],
    projects: [projA, projB],
  });

  // Status: picking "Done" maps to each Project's own optionId.
  const statusPlan = bulkEditPlan(s, ["kuxyy/pard#1", "kuxyy/pard#2", "kuxyy/pard#3"], "Status", ["PA", "PB"]);
  assert.equal(statusPlan.kind, "menu");
  const statusTarget = (statusPlan as { target: BulkEditTarget }).target;
  assert.equal(statusTarget.label, "3 issues");
  assert.equal(statusTarget.current, null, "mixed values -> no current check");
  assert.equal(statusTarget.skipped, 1, "issue 3 has no Project");

  const doneChoice = statusTarget.choices.find((c) => c.name === "Done");
  assert.ok(doneChoice);
  const doneResolved = resolveBulkChoice(statusTarget, doneChoice);
  assert.equal(doneResolved.skipped, 1);
  assert.deepEqual(
    doneResolved.updates.map((u) => [u.issueId, u.projectId, u.optionId, u.optionName]),
    [
      ["I_1", "PA", "PA_status_3", "Done"],
      ["I_2", "PB", "PB_status_1", "Done"],
    ],
  );

  // Status: picking "In progress" has no match in PB -> PB item skipped, PA item updated.
  const wipChoice = statusTarget.choices.find((c) => c.name === "In progress");
  assert.ok(wipChoice);
  const wipResolved = resolveBulkChoice(statusTarget, wipChoice);
  assert.equal(wipResolved.skipped, 2, "issue 3 (no Project) + issue 2 (no InProgress in PB)");
  assert.deepEqual(
    wipResolved.updates.map((u) => [u.issueId, u.projectId, u.optionId]),
    [["I_1", "PA", "PA_status_2"]],
  );

  // Priority: picking "P1" (High) maps to PB's "High" via semantic level and PB's fieldName "Severity".
  const prioPlan = bulkEditPlan(s, ["kuxyy/pard#1", "kuxyy/pard#2"], "Priority", ["PA", "PB"]);
  assert.equal(prioPlan.kind, "menu");
  const prioTarget = (prioPlan as { target: BulkEditTarget }).target;
  const p1Choice = prioTarget.choices.find((c) => c.name === "P1");
  assert.ok(p1Choice);
  const prioResolved = resolveBulkChoice(prioTarget, p1Choice);
  assert.equal(prioResolved.skipped, 0);
  assert.deepEqual(
    prioResolved.updates.map((u) => [u.issueId, u.projectId, u.fieldName, u.optionId, u.optionName]),
    [
      ["I_1", "PA", "Priority", "PA_priority_1", "P1"],
      ["I_2", "PB", "Severity", "PB_priority_1", "High"],
    ],
  );

  // Single-pass optimistic update applies all changes at once and leaves the original store intact.
  const updated = withBulkChanges(s, prioResolved.updates);
  assert.equal(updated.items.get("PVTI_PA_1")?.fields.Priority, "P1");
  assert.deepEqual(updated.items.get("PVTI_PA_1")?.write, { state: "Pending" });
  assert.equal(updated.items.get("PVTI_PB_2")?.fields.Severity, "High");
  assert.deepEqual(updated.items.get("PVTI_PB_2")?.write, { state: "Pending" });
  assert.equal(s.items.get("PVTI_PA_1")?.fields.Priority, "P0");
});

test("bulkEditPlan shows a note when no selected issue has the field, and checks current when all match", () => {
  const s = store();
  const none = bulkEditPlan(s, ["kuxyy/pard#3", "kuxyy/pard#9"], "Status", ["P1"]);
  assert.deepEqual(none, { kind: "note", text: "None of the 2 selected issues have a status field to set." });

  const sameStatusStore = loadStore({ pull_requests: [],
    comments: [],
    issues: [issue(1), issue(2)],
    project_items: [item(1, "P1", { Status: "Todo" }), item(2, "P1", { Status: "Todo" })],
    projects: [ROADMAP],
  });
  const shared = bulkEditPlan(sameStatusStore, ["kuxyy/pard#1", "kuxyy/pard#2"], "Status", ["P1"]);
  assert.equal(shared.kind, "menu");
  assert.equal((shared as { target: BulkEditTarget }).target.current?.name, "Todo");
});

test("bulk status never guesses between two columns with the same meaning", () => {
  const data = loadStore({ pull_requests: [],
    issues: [issue(1), issue(2)], comments: [],
    project_items: [item(1, "A", {}), item(2, "B", {})],
    projects: [
      project("A", "Alpha", { status: [["Working", "InProgress"]] }),
      project("B", "Beta", { status: [["Building", "InProgress"], ["Review", "InProgress"]] }),
    ],
  });
  const plan = bulkEditPlan(data, ["kuxyy/pard#1", "kuxyy/pard#2"], "Status", ["A", "B"]);
  assert.ok(plan.kind === "menu");
  const working = plan.target.choices.find((choice) => choice.name === "Working");
  assert.ok(working);
  const result = resolveBulkChoice(plan.target, working);
  assert.equal(result.skipped, 1);
  assert.deepEqual(result.updates.map((update) => update.projectId), ["A"]);
});
