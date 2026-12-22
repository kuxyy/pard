import { test } from "node:test";
import assert from "node:assert/strict";

import {
  dropOrder,
  focusAfterDelete,
  movedProject,
  projectMenu,
  unfiledOpenCount,
  withOrder,
  withoutProject,
  withProject,
} from "./sidebar-projects.ts";
import type { PardProject } from "./project-sources.ts";
import { isItem } from "./context-menu.ts";
import { issue } from "../test/fixtures.ts";

const p = (id: string): PardProject => ({ id, name: id, icon: "Cube", color: null, sources: [{ repo: "acme/api", label: null }] });
const IDS = ["a", "b", "c"];

test("a project moves one place up or down, and not past either end", () => {
  assert.deepEqual(movedProject(IDS, "b", "up"), ["b", "a", "c"]);
  assert.deepEqual(movedProject(IDS, "b", "down"), ["a", "c", "b"]);
  assert.equal(movedProject(IDS, "a", "up"), null);
  assert.equal(movedProject(IDS, "c", "down"), null);
  assert.equal(movedProject(IDS, "zzz", "down"), null);
});

test("dropping inserts before the project it lands on, or at the end", () => {
  assert.deepEqual(dropOrder(IDS, "c", "a"), ["c", "a", "b"]);
  assert.deepEqual(dropOrder(IDS, "a", "c"), ["b", "a", "c"]);
  assert.deepEqual(dropOrder(IDS, "a", null), ["b", "c", "a"]);
});

test("dropping where it already is changes nothing", () => {
  assert.equal(dropOrder(IDS, "b", "b"), null);
  assert.equal(dropOrder(IDS, "b", "c"), null);
  assert.equal(dropOrder(IDS, "c", null), null);
  assert.equal(dropOrder(IDS, "zzz", "a"), null);
  // Landing before a project that is not in the list (deleted meanwhile) moves nothing either.
  assert.equal(dropOrder(IDS, "a", "gone"), null);
});

test("the store shows a new order at once, and keeps a project the order forgot at the end", () => {
  const list = [p("a"), p("b"), p("c")];
  assert.deepEqual(withOrder(list, ["c", "a", "b"]).map((x) => x.id), ["c", "a", "b"]);
  assert.deepEqual(withOrder(list, ["c", "gone", "a"]).map((x) => x.id), ["c", "a", "b"]);
  assert.deepEqual(withoutProject(list, "b").map((x) => x.id), ["a", "c"]);
});

test("a saved project replaces the one with its id, or joins at the end", () => {
  const list = [p("a"), p("b")];
  const renamed = { ...p("b"), name: "Renamed" };
  assert.deepEqual(withProject(list, renamed), [p("a"), renamed]);
  assert.deepEqual(withProject(list, p("c")).map((x) => x.id), ["a", "b", "c"]);
});

test("after a delete the focus goes to the project that takes its place, then the one before, then All issues", () => {
  assert.equal(focusAfterDelete(IDS, "a"), "b");
  assert.equal(focusAfterDelete(IDS, "b"), "c");
  assert.equal(focusAfterDelete(IDS, "c"), "b");
  assert.equal(focusAfterDelete(["a"], "a"), null);
});

test("the menu offers Edit, Move up, Move down and Delete, without a move that goes nowhere", () => {
  const labels = (id: string) =>
    projectMenu(IDS, id, { edit: () => {}, move: () => {}, remove: () => {} }).filter(isItem).map((e) => e.label);
  assert.deepEqual(labels("b"), ["Edit", "Move up", "Move down", "Delete"]);
  assert.deepEqual(labels("a"), ["Edit", "Move down", "Delete"]);
  assert.deepEqual(labels("c"), ["Edit", "Move up", "Delete"]);
  assert.deepEqual(projectMenu(["a"], "a", { edit: () => {}, move: () => {}, remove: () => {} }).filter(isItem).map((e) => e.label), ["Edit", "Delete"]);
});

test("each menu item runs its own action", () => {
  const ran: string[] = [];
  const menu = projectMenu(IDS, "b", {
    edit: () => ran.push("edit"),
    move: (by) => ran.push(by),
    remove: () => ran.push("remove"),
  }).filter(isItem);
  for (const item of menu) item.run?.();
  assert.deepEqual(ran, ["edit", "up", "down", "remove"]);
});

test("Not in a project counts the open unfiled issues only", () => {
  const issues = [
    issue(1, { repo: "acme/api" }),
    issue(2, { repo: "acme/web" }),
    issue(3, { repo: "acme/web", state: "Closed" }),
    issue(4, { repo: "other/x" }),
  ];
  assert.equal(unfiledOpenCount(issues, [p("a")], ["acme/api", "acme/web"]), 1);
  assert.equal(unfiledOpenCount(issues, [], ["acme/api", "acme/web"]), 0, "with no project nothing is unfiled");
});
