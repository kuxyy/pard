import { test } from "node:test";
import assert from "node:assert/strict";

import {
  addLabel,
  draftCount,
  draftSources,
  draftView,
  filterRepos,
  isDirty,
  labelsMissing,
  NAME_MAX,
  DELETED_ELSEWHERE,
  deletedElsewhere,
  parseRefusal,
  refusalPlace,
  removeLabel,
  setIcon,
  setMode,
  setName,
  showSearch,
  startDraft,
  toggleRepo,
} from "./project-editor.ts";
import type { PardProject } from "./project-sources.ts";
import { issue } from "../test/fixtures.ts";
import type { Issue } from "../store/store.ts";

const CHOSEN = ["acme/api", "acme/web", "acme/docs"];
const inRepo = (number: number, repo: string, ...labels: string[]): Issue =>
  issue(number, { repo, labels: labels.map((name) => ({ name, color: "" })) });
const held = (...sources: PardProject["sources"]): PardProject => ({ id: "pp_1", name: "Backend", icon: "Rocket", sources });

test("a new draft starts empty, on the cube, with every chosen repository as a line", () => {
  const draft = startDraft(null, CHOSEN);
  assert.equal(draft.name, "");
  assert.equal(draft.icon, "Cube");
  assert.deepEqual(draft.repos, CHOSEN);
  assert.deepEqual(draftSources(draft), []);
});

test("an edited project starts with what it holds checked, whole or narrowed", () => {
  const draft = startDraft(held({ repo: "acme/api", label: null }, { repo: "acme/web", label: "ui" }, { repo: "acme/web", label: "bug" }), CHOSEN);
  assert.equal(draft.name, "Backend");
  assert.equal(draft.icon, "Rocket");
  assert.deepEqual(draft.picks, { "acme/api": null, "acme/web": ["ui", "bug"] });
});

test("a repository held whole and by label counts as the whole repository", () => {
  const draft = startDraft(held({ repo: "acme/web", label: "ui" }, { repo: "acme/web", label: null }), CHOSEN);
  assert.deepEqual(draft.picks, { "acme/web": null });
});

test("a repository the project holds that Sources no longer has stays checked, after the chosen ones", () => {
  const draft = startDraft(held({ repo: "old/gone", label: null }, { repo: "acme/api", label: null }), CHOSEN);
  assert.deepEqual(draft.repos, [...CHOSEN, "old/gone"]);
  assert.deepEqual(draft.unchosen, ["old/gone"]);
  assert.deepEqual(draftSources(draft), [
    { repo: "acme/api", label: null },
    { repo: "old/gone", label: null },
  ]);
});

test("an unchosen repository can only be removed, and then it is gone from the lines", () => {
  const draft = startDraft(held({ repo: "old/gone", label: null }), CHOSEN);
  const removed = toggleRepo(draft, "old/gone");
  assert.deepEqual(removed.repos, CHOSEN);
  assert.deepEqual(removed.unchosen, []);
  assert.deepEqual(draftSources(removed), []);
});

test("checking a repository holds all of it; unchecking drops it and its labels", () => {
  let draft = toggleRepo(startDraft(null, CHOSEN), "acme/web");
  assert.deepEqual(draftSources(draft), [{ repo: "acme/web", label: null }]);
  draft = addLabel(setMode(draft, "acme/web", "labels"), "acme/web", "ui");
  draft = toggleRepo(draft, "acme/web");
  assert.deepEqual(draftSources(draft), []);
  draft = toggleRepo(draft, "acme/web");
  assert.deepEqual(draftSources(draft), [{ repo: "acme/web", label: null }], "checked again, it starts whole");
});

test("sources follow the lines' order, not the order they were checked in", () => {
  let draft = startDraft(null, CHOSEN);
  draft = toggleRepo(toggleRepo(draft, "acme/docs"), "acme/api");
  assert.deepEqual(
    draftSources(draft).map((s) => s.repo),
    ["acme/api", "acme/docs"],
  );
});

test("only some labels sends one source per label, and switching back to all drops them", () => {
  let draft = toggleRepo(startDraft(null, CHOSEN), "acme/web");
  draft = setMode(draft, "acme/web", "labels");
  assert.deepEqual(draftSources(draft), [], "no label yet: nothing to send for it");
  draft = addLabel(addLabel(draft, "acme/web", "ui"), "acme/web", "bug");
  assert.deepEqual(draftSources(draft), [
    { repo: "acme/web", label: "ui" },
    { repo: "acme/web", label: "bug" },
  ]);
  draft = setMode(draft, "acme/web", "all");
  assert.deepEqual(draftSources(draft), [{ repo: "acme/web", label: null }]);
  draft = setMode(draft, "acme/web", "labels");
  assert.deepEqual(draft.picks["acme/web"], [], "the labels were dropped with the mode");
});

test("labels merge: the same label twice, in any case, is one; blanks are ignored", () => {
  let draft = setMode(toggleRepo(startDraft(null, CHOSEN), "acme/web"), "acme/web", "labels");
  draft = addLabel(draft, "acme/web", "UI");
  draft = addLabel(draft, "acme/web", "ui");
  draft = addLabel(draft, "acme/web", "  ");
  draft = addLabel(draft, "acme/web", " bug ");
  assert.deepEqual(draft.picks["acme/web"], ["UI", "bug"]);
  draft = removeLabel(draft, "acme/web", "ui");
  assert.deepEqual(draft.picks["acme/web"], ["bug"]);
});

test("adding a label to a repository that is not narrowed changes nothing", () => {
  const draft = toggleRepo(startDraft(null, CHOSEN), "acme/web");
  assert.deepEqual(addLabel(draft, "acme/web", "ui"), draft);
  assert.deepEqual(addLabel(draft, "acme/api", "ui"), draft, "nor on a repository that is not checked");
});

test("a repository narrowed with no label yet blocks Save and is named", () => {
  let draft = toggleRepo(toggleRepo(startDraft(null, CHOSEN), "acme/api"), "acme/web");
  draft = setMode(draft, "acme/web", "labels");
  assert.deepEqual(labelsMissing(draft), ["acme/web"]);
  assert.deepEqual(labelsMissing(addLabel(draft, "acme/web", "ui")), []);
});

test("what Save sends: the id, the trimmed name, the icon and the sources", () => {
  let draft = setName(setIcon(startDraft(null, CHOSEN), "Bug"), "  Web  ");
  draft = addLabel(setMode(toggleRepo(draft, "acme/web"), "acme/web", "labels"), "acme/web", "ui");
  assert.deepEqual(draftView(draft, null), {
    id: null,
    name: "Web",
    icon: "Bug",
    sources: [{ repo: "acme/web", label: "ui" }],
  });
  assert.equal(draftView(draft, "pp_9").id, "pp_9");
});

test("the name is cut at 80 characters", () => {
  assert.equal(NAME_MAX, 80);
  assert.equal(setName(startDraft(null, CHOSEN), "x".repeat(120)).name.length, 80);
});

test("a draft is dirty once the name, the icon or the sources differ from where it started", () => {
  const start = startDraft(null, CHOSEN);
  assert.equal(isDirty(start, start), false);
  assert.equal(isDirty(setName(start, "A"), start), true);
  assert.equal(isDirty(setName(start, "A"), setName(start, "A")), false);
  assert.equal(isDirty(setIcon(start, "Star"), start), true);
  assert.equal(isDirty(toggleRepo(start, "acme/api"), start), true);
  assert.equal(isDirty(toggleRepo(toggleRepo(start, "acme/api"), "acme/api"), start), false, "changed and put back");
  const narrowed = setMode(toggleRepo(start, "acme/api"), "acme/api", "labels");
  assert.equal(isDirty(narrowed, toggleRepo(start, "acme/api")), true);
});

test("an edited project is not dirty until something changes; removing an unchosen line is a change", () => {
  const start = startDraft(held({ repo: "old/gone", label: null }), CHOSEN);
  assert.equal(isDirty(start, start), false);
  assert.equal(isDirty(toggleRepo(start, "old/gone"), start), true);
});

test("the count is the issues the draft would hold, live", () => {
  const issues = [inRepo(1, "acme/api"), inRepo(2, "acme/web", "ui"), inRepo(3, "acme/web"), inRepo(4, "acme/docs")];
  let draft = toggleRepo(startDraft(null, CHOSEN), "acme/api");
  assert.equal(draftCount(issues, draft), 1);
  draft = toggleRepo(draft, "acme/web");
  assert.equal(draftCount(issues, draft), 3);
  draft = setMode(draft, "acme/web", "labels");
  assert.equal(draftCount(issues, draft), 1, "narrowed with no label holds nothing of it");
  draft = addLabel(draft, "acme/web", "ui");
  assert.equal(draftCount(issues, draft), 2);
});

test("a search box appears only over 8 repositories, and matches any word, ignoring case", () => {
  assert.equal(showSearch(new Array(8).fill("a/b")), false);
  assert.equal(showSearch(new Array(9).fill("a/b")), true);
  assert.deepEqual(filterRepos(CHOSEN, "ACME web"), ["acme/web"]);
  assert.deepEqual(filterRepos(CHOSEN, "  "), CHOSEN);
  assert.deepEqual(filterRepos(CHOSEN, "nothing"), []);
});

test("a refusal shows where it belongs: the name, the list of repositories, or the foot", () => {
  for (const code of ["name-empty", "name-too-long", "name-taken"]) assert.equal(refusalPlace(code), "name");
  for (const code of ["no-source", "source-not-chosen"]) assert.equal(refusalPlace(code), "sources");
  for (const code of ["not-found", "storage", "reorder-missing", "anything-else"]) assert.equal(refusalPlace(code), "foot");
});

test("a refusal is read from the engine's error, and anything else lands at the foot", () => {
  assert.deepEqual(parseRefusal({ code: "name-taken", message: "There is already one." }), {
    code: "name-taken",
    message: "There is already one.",
  });
  assert.deepEqual(parseRefusal("The window lost the engine."), { code: "", message: "The window lost the engine." });
  assert.deepEqual(parseRefusal(new Error("boom")), { code: "", message: "boom" });
  assert.deepEqual(parseRefusal({ code: 3 }), { code: "", message: "[object Object]" });
});

test("a mode or a removal on what is not there or not narrowed changes nothing", () => {
  const draft = toggleRepo(startDraft(null, CHOSEN), "acme/web");
  // Not a checked repository.
  assert.equal(setMode(draft, "acme/docs", "labels"), draft);
  // Already in that mode.
  assert.equal(setMode(draft, "acme/web", "all"), draft);
  // No labels to remove from "All issues", or from a repository that is not in the draft.
  assert.equal(removeLabel(draft, "acme/web", "ui"), draft);
  assert.equal(removeLabel(draft, "acme/docs", "ui"), draft);
});

test("a source spelled differently from Sources checks the line and survives Save, in the spelling of Sources", () => {
  const draft = startDraft(held({ repo: "Acme/API", label: null }, { repo: "ACME/web", label: "ui" }), CHOSEN);
  assert.deepEqual(draft.unchosen, []);
  assert.deepEqual(draft.picks, { "acme/api": null, "acme/web": ["ui"] });
  assert.deepEqual(draftSources(draft), [
    { repo: "acme/api", label: null },
    { repo: "acme/web", label: "ui" },
  ]);
  assert.equal(isDirty(draft, draft), false);
  // The same repository spelled two ways is still one line.
  const twice = startDraft(held({ repo: "Acme/API", label: "a" }, { repo: "acme/api", label: "b" }), CHOSEN);
  assert.deepEqual(twice.picks, { "acme/api": ["a", "b"] });
});

test("a project a sync removed is told apart from any other refusal, and only while editing one", () => {
  const gone = { code: "not-found", message: "No project pp_1." };
  assert.equal(deletedElsewhere(gone, true), true);
  assert.equal(deletedElsewhere(gone, false), false, "a new project cannot be gone");
  assert.equal(deletedElsewhere({ code: "storage", message: "Disk full." }, true), false);
  assert.equal(deletedElsewhere(null, true), false);
  assert.equal(DELETED_ELSEWHERE, "This project was deleted on another computer.");
});
