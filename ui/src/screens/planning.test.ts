import assert from "node:assert/strict";
import test from "node:test";
import { issue, milestone, planned, planningStore, repoPlanning } from "../test/fixtures.ts";
import {
  CLOSED,
  categoryTone,
  dueText,
  entryTone,
  fieldOptions,
  groupOf,
  isOverdue,
  milestoneOptions,
  NO_STATUS,
  optionRank,
  planningChange,
  planningPlan,
  priorityHints,
  priorityLevel,
  READING,
  statusEntries,
  withPlanning,
  type PlanningMenu,
} from "./planning.ts";

const NOW = new Date(2026, 11, 17, 12, 0, 0);
const menu = (plan: ReturnType<typeof planningPlan>): PlanningMenu => {
  assert.equal(plan.kind, "menu", plan.kind === "note" ? plan.text : "");
  return (plan as { target: PlanningMenu }).target;
};
const names = (m: PlanningMenu) => m.choices.map((c) => c.name);

test("a status takes its tone from its category, whatever its name", () => {
  assert.equal(categoryTone("Backlog"), "backlog");
  assert.equal(categoryTone("Planned"), "todo");
  assert.equal(categoryTone("Started"), "in-progress");
  assert.equal(categoryTone("Completed"), "done");
  assert.equal(categoryTone("NotPlanned"), "canceled");
  assert.equal(categoryTone("Duplicate"), "canceled");
  assert.equal(categoryTone("Other"), "todo");
  // A status named like another stage keeps its own category's tone.
  assert.equal(entryTone({ name: "Done", category: "Started" }), "in-progress");
  assert.equal(entryTone({ name: "Shipped", category: "Completed" }), "done");
  assert.equal(entryTone({ name: NO_STATUS, category: null }), "backlog");
  assert.equal(entryTone({ name: CLOSED, category: null }), "done");
});

test("the statuses of the repositories in view come in GitHub's order, the first repository first", () => {
  const a = repoPlanning("acme/api", { statuses: [["Backlog", "Backlog"], ["Todo", "Planned"], ["Done", "Completed"]] });
  const b = repoPlanning("acme/web", {
    statuses: [["Todo", "Planned"], ["Review", "Started"], ["Backlog", "Backlog"], ["Done", "Completed"]],
  });
  const store = planningStore([], [a, b]);
  assert.deepEqual(statusEntries(store, ["acme/api", "acme/web"], []).map((e) => e.name), ["Backlog", "Todo", "Done", "Review"]);
  assert.deepEqual(statusEntries(store, ["acme/web", "acme/api"], []).map((e) => e.name), ["Todo", "Review", "Backlog", "Done"]);
  assert.ok(statusEntries(store, ["acme/api"], []).every((e) => e.offered));
});

test("a status no repository offers follows by category and then name, then No status and Closed", () => {
  const store = planningStore([], [repoPlanning("acme/api", { statuses: [["Backlog", "Backlog"], ["Done", "Completed"]] })]);
  const issues = [
    planned(1, { status: ["Zeta", "Started"] }),
    planned(2, { status: ["Alpha", "Started"] }),
    planned(3, { status: ["Dup", "Duplicate"] }),
    planned(4, { status: ["Wont", "NotPlanned"] }),
    planned(5, { status: ["Odd", "Other"] }),
    issue(6),
    issue(7, { state: "Closed" }),
  ];
  const entries = statusEntries(store, ["acme/api"], issues);
  assert.deepEqual(entries.map((e) => e.name), ["Backlog", "Done", "Alpha", "Zeta", "Odd", "Wont", "Dup", NO_STATUS, CLOSED]);
  assert.deepEqual(entries.map((e) => e.offered), [true, true, false, false, false, false, false, false, false]);
});

test("No status and Closed show only when an issue needs them, and a repeated name is one entry", () => {
  const store = planningStore([], [repoPlanning("acme/api")]);
  const open = statusEntries(store, ["acme/api"], [issue(1), planned(2, { status: ["todo", "Planned"] })]);
  assert.ok(open.some((e) => e.name === NO_STATUS));
  assert.ok(!open.some((e) => e.name === CLOSED));
  // "todo" is GitHub's "Todo", ignoring case: no second entry.
  assert.equal(open.filter((e) => e.name.toLowerCase() === "todo").length, 1);
  const none = statusEntries(store, ["acme/api"], []);
  assert.ok(!none.some((e) => e.name === NO_STATUS || e.name === CLOSED));
});

test("a repository with no definitions yet adds no status", () => {
  const store = planningStore([], [repoPlanning("acme/api")]);
  assert.deepEqual(
    statusEntries(store, ["acme/web"], []).map((e) => e.name),
    [],
  );
  assert.equal(statusEntries(store, ["ACME/API"], []).length, 6, "found ignoring case");
});

test("an issue is grouped by its status, else Closed or No status", () => {
  assert.equal(groupOf(planned(1, { status: ["Todo", "Planned"] })), "Todo");
  assert.equal(groupOf(issue(2)), NO_STATUS);
  assert.equal(groupOf(issue(3, { state: "Closed" })), CLOSED);
});

test("two owners with different priority options give each name once, in the first owner's order", () => {
  const store = planningStore([], [
    repoPlanning("acme/api", { priority: ["P1", "P2"], effort: ["S"] }),
    repoPlanning("kuxyy/pard", { priority: ["p2", "Urgent", "P3"], effort: null }),
    repoPlanning("none/repo", { priority: null }),
  ]);
  assert.deepEqual(fieldOptions(store, ["acme/api", "kuxyy/pard", "none/repo"], "priority"), ["P1", "P2", "Urgent", "P3"]);
  assert.deepEqual(fieldOptions(store, ["kuxyy/pard", "acme/api"], "priority"), ["p2", "Urgent", "P3", "P1"]);
  assert.deepEqual(fieldOptions(store, ["acme/api", "kuxyy/pard"], "effort"), ["S"]);
  assert.deepEqual(fieldOptions(store, ["none/repo"], "priority"), []);
  assert.deepEqual(fieldOptions(store, ["unread/repo"], "priority"), []);
});

test("a priority takes its marker from its name, else none, and ranks by its option's place", () => {
  assert.deepEqual(["P0", "Urgent", "p1", "High", "Medium", "P2", "Low", "P5", "Whenever", ""].map(priorityLevel), [
    "urgent", "urgent", "high", "high", "medium", "medium", "low", "low", "none", "none",
  ]);
  assert.equal(priorityLevel(null), "none");
  assert.equal(optionRank(["Urgent", "High"], "high"), 1);
  assert.equal(optionRank(["Urgent", "High"], "Mystery"), 2);
});

test("milestones: open ones only, dated by due date first, then the rest by title, a shared title once", () => {
  const store = planningStore([], [], [
    milestone("acme/api", 1, "v2", "2026-12-30"),
    milestone("acme/web", 2, "V2", "2026-12-20"),
    milestone("acme/api", 3, "v1", "2026-12-10"),
    milestone("acme/api", 4, "Later"),
    milestone("acme/api", 5, "Backlog"),
    milestone("acme/api", 6, "Old", "2026-01-01", "closed"),
    milestone("other/repo", 7, "Elsewhere", "2026-12-01"),
  ]);
  const options = milestoneOptions(store, ["acme/api", "acme/web"]);
  assert.deepEqual(options.map((o) => o.title), ["v1", "v2", "Backlog", "Later"]);
  assert.equal(options[1]?.due, "2026-12-20", "the shared title keeps its earliest date");
  assert.deepEqual(milestoneOptions(store, []), []);
});

test("a due date is shown next to the milestone and an overdue one says so in words", () => {
  assert.equal(dueText("2026-12-30", NOW), "Dec 30");
  assert.equal(dueText("2026-12-10", NOW), "Dec 10 · overdue");
  assert.equal(dueText("2027-01-05", NOW), "Jan 5, 2027");
  assert.equal(dueText(null, NOW), null);
  assert.equal(isOverdue("2026-12-17", NOW), false, "due today is not overdue");
  assert.equal(isOverdue("2026-12-16", NOW), true);
  assert.equal(isOverdue(null, NOW), false);
});

test("the menu of one issue lists the repository's statuses with their tones and checks the current one", () => {
  const i = planned(1, { status: ["In progress", "Started"] });
  const store = planningStore([i], [repoPlanning("kuxyy/pard")]);
  const target = menu(planningPlan(store, ["kuxyy/pard#1"], "Status", NOW));
  assert.equal(target.label, "kuxyy/pard#1");
  assert.deepEqual(names(target), ["Backlog", "Todo", "In progress", "In review", "Done", "Not planned"]);
  assert.deepEqual(target.choices.map((c) => c.tone), ["backlog", "todo", "in-progress", "in-progress", "done", "canceled"]);
  assert.equal(target.current?.name, "In progress");
  assert.ok(target.choices.every((c) => !c.disabled));
  assert.ok(!names(target).includes("No status"), "a status cannot be cleared");
});

test("Priority and Estimate can be cleared, and a clear choice is current when nothing is set", () => {
  const store = planningStore([issue(1), planned(2, { priority: "High", effort: "M" })], [repoPlanning("kuxyy/pard")]);
  const priority = menu(planningPlan(store, ["kuxyy/pard#1"], "Priority", NOW));
  assert.deepEqual(names(priority), ["No priority", "Urgent", "High", "Medium", "Low"]);
  assert.equal(priority.current?.name, "No priority");
  assert.equal(priority.choices[1]?.level, "urgent");
  const estimate = menu(planningPlan(store, ["kuxyy/pard#2"], "Estimate", NOW));
  assert.deepEqual(names(estimate), ["No estimate", "S", "M", "L"]);
  assert.equal(estimate.current?.name, "M");
  assert.equal(estimate.fieldName, "Estimate");
  assert.ok(estimate.choices.every((c) => c.level === null));
});

test("the milestone menu offers the open milestones with their dates, and No milestone", () => {
  const store = planningStore(
    [planned(1, { milestone: [3, "v1"] })],
    [repoPlanning("kuxyy/pard")],
    [milestone("kuxyy/pard", 3, "v1", "2026-12-10"), milestone("kuxyy/pard", 4, "v2", "2026-12-30"), milestone("kuxyy/pard", 5, "Soon")],
  );
  const target = menu(planningPlan(store, ["kuxyy/pard#1"], "Milestone", NOW));
  assert.deepEqual(names(target), ["No milestone", "v1", "v2", "Soon"]);
  assert.deepEqual(target.choices.map((c) => c.detail), [null, "Dec 10 · overdue", "Dec 30", null]);
  assert.deepEqual(target.choices.map((c) => c.overdue), [false, true, false, false]);
  assert.equal(target.current?.name, "v1");
});

test("until a repository's options are read, its menu says so instead of listing nothing", () => {
  const store = planningStore([issue(1)], []);
  for (const field of ["Status", "Priority", "Estimate", "Milestone"] as const) {
    const target = menu(planningPlan(store, ["kuxyy/pard#1"], field, NOW));
    assert.equal(target.empty, READING, field);
    assert.deepEqual(target.choices, [], field);
  }
});

test("an owner with no Priority field has an empty priority menu that says why", () => {
  const store = planningStore([issue(1)], [repoPlanning("kuxyy/pard", { priority: null })]);
  const target = menu(planningPlan(store, ["kuxyy/pard#1"], "Priority", NOW));
  assert.equal(target.empty, "kuxyy/pard has no Priority field.");
  assert.deepEqual(target.choices, []);
});

test("for several repositories a value is offered when one has it, and disabled with the reason when another lacks it", () => {
  const store = planningStore(
    [issue(1), issue(2, { repo: "acme/web", node_id: "I_w2" })],
    [repoPlanning("kuxyy/pard"), repoPlanning("acme/web", { priority: null, effort: ["S", "XL"] })],
  );
  const keys = ["kuxyy/pard#1", "acme/web#2"];
  const priority = menu(planningPlan(store, keys, "Priority", NOW));
  assert.equal(priority.label, "2 issues");
  assert.deepEqual(priority.choices.map((c) => [c.name, c.disabled, c.reason]), [
    ["No priority", true, "acme/web has no Priority field"],
    ["Urgent", true, "acme/web has no Priority field"],
    ["High", true, "acme/web has no Priority field"],
    ["Medium", true, "acme/web has no Priority field"],
    ["Low", true, "acme/web has no Priority field"],
  ]);
  const estimate = menu(planningPlan(store, keys, "Estimate", NOW));
  assert.deepEqual(estimate.choices.map((c) => [c.name, c.disabled, c.reason]), [
    ["No estimate", false, null],
    ["S", false, null],
    ["M", true, "acme/web has no estimate “M”"],
    ["L", true, "acme/web has no estimate “L”"],
    ["XL", true, "kuxyy/pard has no estimate “XL”"],
  ]);
});

test("a status or milestone that some repository of the selection lacks is disabled and names it", () => {
  const store = planningStore(
    [issue(1), issue(2, { repo: "acme/web", node_id: "I_w2" })],
    [
      repoPlanning("kuxyy/pard"),
      repoPlanning("acme/web", { statuses: [["Backlog", "Backlog"], ["Review", "Started"], ["Done", "Completed"]] }),
    ],
    [milestone("kuxyy/pard", 1, "v2"), milestone("acme/web", 2, "v3"), milestone("acme/web", 3, "v2")],
  );
  const keys = ["kuxyy/pard#1", "acme/web#2"];
  const status = menu(planningPlan(store, keys, "Status", NOW));
  assert.deepEqual(status.choices.filter((c) => c.disabled).map((c) => [c.name, c.reason]), [
    ["Todo", "acme/web has no status “Todo”"],
    ["In progress", "acme/web has no status “In progress”"],
    ["In review", "acme/web has no status “In review”"],
    ["Not planned", "acme/web has no status “Not planned”"],
    ["Review", "kuxyy/pard has no status “Review”"],
  ]);
  const milestones = menu(planningPlan(store, keys, "Milestone", NOW));
  assert.deepEqual(milestones.choices.map((c) => [c.name, c.disabled, c.reason]), [
    ["No milestone", false, null],
    ["v2", false, null],
    ["v3", true, "kuxyy/pard has no open milestone “v3”"],
  ]);
});

test("three or more repositories lacking a value are named as the first and a count", () => {
  const plannings = ["a/one", "b/two", "c/three"].map((r) => repoPlanning(r, { priority: null }));
  const store = planningStore(
    [issue(1, { repo: "a/one", node_id: "I_a" }), issue(2, { repo: "b/two", node_id: "I_b" }), issue(3, { repo: "c/three", node_id: "I_c" }), issue(4)],
    [...plannings, repoPlanning("kuxyy/pard")],
  );
  const target = menu(planningPlan(store, ["a/one#1", "b/two#2", "c/three#3", "kuxyy/pard#4"], "Priority", NOW));
  assert.equal(target.choices[1]?.reason, "a/one and 2 more has no Priority field");
});

test("the current value is checked only when every issue shares it", () => {
  const store = planningStore(
    [planned(1, { priority: "High" }), planned(2, { priority: "high" }), planned(3, { priority: "Low" }), issue(4)],
    [repoPlanning("kuxyy/pard")],
  );
  const same2 = menu(planningPlan(store, ["kuxyy/pard#1", "kuxyy/pard#2"], "Priority", NOW));
  assert.equal(same2.current?.name, "High", "ignoring case");
  assert.equal(menu(planningPlan(store, ["kuxyy/pard#1", "kuxyy/pard#3"], "Priority", NOW)).current, null);
  assert.equal(menu(planningPlan(store, ["kuxyy/pard#1", "kuxyy/pard#4"], "Priority", NOW)).current, null, "set and unset differ");
  assert.equal(menu(planningPlan(store, ["kuxyy/pard#4"], "Priority", NOW)).current?.name, "No priority");
});

test("issues that cannot be changed are skipped, and a note says why when none can", () => {
  const fresh = issue(0, { node_id: "new-1" });
  const store = planningStore([fresh, issue(1)], [repoPlanning("kuxyy/pard")]);
  const plan = planningPlan(store, ["kuxyy/pard#new-1", "kuxyy/pard#1", "kuxyy/pard#99"], "Status", NOW);
  assert.equal(menu(plan).skipped, 2);
  assert.deepEqual(menu(plan).issueIds, ["I_1"]);
  assert.deepEqual(planningPlan(store, ["kuxyy/pard#new-1"], "Status", NOW), {
    kind: "note",
    text: "This issue is not on GitHub yet. Change it once it has its number.",
  });
  assert.deepEqual(planningPlan(store, ["kuxyy/pard#99"], "Status", NOW), { kind: "note", text: "kuxyy/pard#99 is not loaded." });
  assert.deepEqual(planningPlan(store, ["kuxyy/pard#new-1", "kuxyy/pard#99"], "Status", NOW), {
    kind: "note",
    text: "None of the 2 selected issues can be changed yet.",
  });
  assert.deepEqual(planningPlan(store, [], "Status", NOW), { kind: "note", text: "No issues selected." });
});

test("a pick becomes the command that sets or clears the field", () => {
  assert.deepEqual(planningChange("Status", { id: "Done" }), { kind: "Status", name: "Done" });
  assert.deepEqual(planningChange("Priority", { id: "High" }), { kind: "Priority", name: "High" });
  assert.deepEqual(planningChange("Priority", { id: null }), { kind: "Priority", name: null });
  assert.deepEqual(planningChange("Estimate", { id: "M" }), { kind: "Effort", name: "M" });
  assert.deepEqual(planningChange("Estimate", { id: null }), { kind: "Effort", name: null });
  assert.deepEqual(planningChange("Milestone", { id: "v1" }), { kind: "Milestone", title: "v1" });
  assert.deepEqual(planningChange("Milestone", { id: null }), { kind: "Milestone", title: null });
});

test("a change shows at once with a pending write: a status also closes or reopens the issue", () => {
  const store = planningStore(
    [issue(1), planned(2, { status: ["Done", "Completed"], priority: "High", effort: "M", milestone: [3, "v1"] }), issue(3, { repo: "other/repo", node_id: "I_o3" })],
    [repoPlanning("kuxyy/pard")],
    [milestone("kuxyy/pard", 8, "v2")],
  );
  const done = withPlanning(store, ["I_1"], { kind: "Status", name: "done" });
  assert.deepEqual(done.issues.get("I_1")?.planning.status, { name: "Done", category: "Completed" });
  assert.equal(done.issues.get("I_1")?.state, "Closed");
  assert.deepEqual(done.issues.get("I_1")?.write, { state: "Pending" });
  const reopened = withPlanning(store, ["I_2"], { kind: "Status", name: "Todo" });
  assert.equal(reopened.issues.get("I_2")?.state, "Open");
  assert.equal(reopened.issues.get("I_2")?.planning.status?.category, "Planned");
  const cleared = withPlanning(store, ["I_2"], { kind: "Priority", name: null });
  assert.equal(cleared.issues.get("I_2")?.planning.priority, null);
  assert.equal(withPlanning(store, ["I_2"], { kind: "Effort", name: "L" }).issues.get("I_2")?.planning.effort, "L");
  assert.equal(withPlanning(store, ["I_2"], { kind: "Effort", name: null }).issues.get("I_2")?.planning.effort, null);
  assert.deepEqual(withPlanning(store, ["I_2"], { kind: "Milestone", title: "V2" }).issues.get("I_2")?.planning.milestone, { number: 8, title: "v2" });
  assert.equal(withPlanning(store, ["I_2"], { kind: "Milestone", title: null }).issues.get("I_2")?.planning.milestone, null);
  // The other issues, and the store it came from, stay as they were.
  assert.equal(done.issues.get("I_2"), store.issues.get("I_2"));
  assert.equal(store.issues.get("I_1")?.state, "Open");
  assert.equal(withPlanning(store, ["I_missing"], { kind: "Priority", name: "Low" }), store);
});

test("a status of a repository whose options are unread is shown and the state is kept", () => {
  const store = planningStore([issue(3, { repo: "other/repo", node_id: "I_o3" })], []);
  const next = withPlanning(store, ["I_o3"], { kind: "Status", name: "Done" });
  assert.deepEqual(next.issues.get("I_o3")?.planning.status, { name: "Done", category: "Other" });
  assert.equal(next.issues.get("I_o3")?.state, "Open");
  const unknownMilestone = withPlanning(store, ["I_o3"], { kind: "Milestone", title: "v9" });
  assert.deepEqual(unknownMilestone.issues.get("I_o3")?.planning.milestone, { number: 0, title: "v9" });
});

test("the Priority hint names each owner without the field, a personal account apart from an organization", () => {
  const store = planningStore([], [
    repoPlanning("kuxyy/pard", { priority: null }),
    repoPlanning("kuxyy/other", { priority: null }),
    repoPlanning("acme/api", { priority: null }),
    repoPlanning("fine/repo"),
  ]);
  const hints = priorityHints(store, ["kuxyy/pard", "kuxyy/other", "acme/api", "fine/repo", "unread/repo"], "Kuxyy");
  assert.deepEqual(hints, [
    { owner: "kuxyy", text: "Turn on Priority for kuxyy on GitHub", url: "https://github.com/settings/issue-fields" },
    { owner: "acme", text: "Turn on Priority for acme on GitHub", url: "https://github.com/organizations/acme/settings/issue-fields" },
  ]);
  assert.deepEqual(priorityHints(store, ["fine/repo", "unread/repo"], "kuxyy"), []);
  assert.deepEqual(priorityHints(store, ["kuxyy/pard"], "someone"), [], "another person's account: only they can turn it on");
  assert.deepEqual(priorityHints(store, ["kuxyy/pard"], null), []);
});
