import { test } from "node:test";
import assert from "node:assert/strict";
import { draftView, isDirty, NAME_MAX, setName, startDraft, suggestedName, toggleRepo } from "./project-editor.ts";

// A new project takes its name from the repositories picked for it, until the user types one.

const CHOSEN = ["kuxyy/pard", "kuxyy/haven", "acme/pard", "acme/docs"];

test("one repository gives its name, several join with a dash", () => {
  assert.equal(suggestedName([]), "");
  assert.equal(suggestedName(["kuxyy/pard"]), "pard");
  assert.equal(suggestedName(["kuxyy/pard", "kuxyy/haven"]), "pard - haven");
});

test("the same repository name from two owners counts once", () => {
  assert.equal(suggestedName(["kuxyy/pard", "acme/Pard", "acme/docs"]), "pard - docs");
});

test("a suggestion always fits the name field", () => {
  const long = (n: number) => `acme/${String(n).repeat(30)}`;
  const joined = suggestedName([long(1), long(2), long(3)]);
  assert.equal(joined, `${"1".repeat(30)} - ${"2".repeat(30)}`, "a name that does not fit whole is left out");
  assert.equal(suggestedName([`acme/${"x".repeat(100)}`]).length, NAME_MAX);
});

test("checking and unchecking repositories rewrites the suggestion, in the order of the lines", () => {
  let draft = startDraft(null, CHOSEN);
  assert.equal(draft.name, "");
  draft = toggleRepo(draft, "kuxyy/haven");
  assert.equal(draft.name, "haven");
  draft = toggleRepo(draft, "kuxyy/pard");
  assert.equal(draft.name, "pard - haven");
  assert.equal(draftView(draft, null).name, "pard - haven", "it is what Save sends");
  draft = toggleRepo(toggleRepo(draft, "kuxyy/haven"), "kuxyy/pard");
  assert.equal(draft.name, "");
});

test("a typed name is never touched again, until it is emptied", () => {
  let draft = setName(toggleRepo(startDraft(null, CHOSEN), "kuxyy/pard"), "Core");
  draft = toggleRepo(draft, "kuxyy/haven");
  assert.equal(draft.name, "Core");
  draft = toggleRepo(setName(draft, "  "), "acme/docs");
  assert.equal(draft.name, "pard - haven - docs");
});

test("an existing project keeps its name whatever its repositories become", () => {
  const start = startDraft({ id: "pp_1", name: "Backend", icon: "box", color: null, sources: [{ repo: "kuxyy/pard", label: null }] }, CHOSEN);
  assert.equal(toggleRepo(start, "kuxyy/haven").name, "Backend");
  assert.equal(isDirty(startDraft(null, CHOSEN), startDraft(null, CHOSEN)), false);
});
