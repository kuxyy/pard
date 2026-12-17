import { test } from "node:test";
import assert from "node:assert/strict";

import { filterChoices, writeNote } from "./field-edit.ts";
import { planningPlan, type PlanningMenu } from "./planning.ts";
import { issue, planningStore, repoPlanning } from "../test/fixtures.ts";

test("typing filters the options by name, ignoring case and accents", () => {
  const store = planningStore([issue(1)], [repoPlanning("kuxyy/pard", { priority: ["Urgente", "Média", "Baixa"] })]);
  const plan = planningPlan(store, ["kuxyy/pard#1"], "Priority");
  assert.equal(plan.kind, "menu");
  const { choices } = (plan as { target: PlanningMenu }).target;
  assert.deepEqual(filterChoices(choices, "MEDIA").map((c) => c.name), ["Média"]);
  assert.deepEqual(filterChoices(choices, "ur").map((c) => c.name), ["Urgente"]);
  assert.equal(filterChoices(choices, "  ").length, 4);
  assert.deepEqual(filterChoices(choices, "zzz"), []);
  // "No priority" is found by typing too.
  assert.deepEqual(filterChoices(choices, "no pri").map((c) => c.name), ["No priority"]);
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
