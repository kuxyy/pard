import { test } from "node:test";
import assert from "node:assert/strict";

import { chosenKeys, filterItems, groupByOwner, isEmpty, nameOf, ownerOf, sourceItems, toSourcesView } from "./sources-list.ts";
import type { PardProject } from "./project-sources.ts";

const available = {
  repos: [
    { full_name: "acme/web", private: false, archived: false },
    { full_name: "kuxyy/pard", private: false, archived: false },
    { full_name: "kuxyy/old-site", private: true, archived: true },
    { full_name: "acme/api", private: false, archived: false },
  ],
  projects: [{ id: "PVT_1", title: "Roadmap", owner: "kuxyy", closed: true, repositories: [] }],
};
const held = (name: string, ...repos: string[]): PardProject => ({
  id: name,
  name,
  icon: "Cube",
  sources: repos.map((repo) => ({ repo, label: null })),
});

test("rows are repositories only, noting private and archived; GitHub Projects are not offered", () => {
  assert.deepEqual(
    sourceItems(available).map((i) => [i.key, i.notes]),
    [
      ["repo:acme/web", []],
      ["repo:kuxyy/pard", []],
      ["repo:kuxyy/old-site", ["private", "archived"]],
      ["repo:acme/api", []],
    ],
  );
});

test("a repository some pard project holds names those projects in its note", () => {
  const items = sourceItems(available, undefined, [held("Backend", "acme/api"), held("Web", "acme/web", "ACME/API")]);
  const note = (repo: string) => items.find((i) => i.value === repo)?.notes;
  assert.deepEqual(note("acme/api"), ["In Backend, Web"]);
  assert.deepEqual(note("acme/web"), ["In Web"]);
  assert.deepEqual(note("kuxyy/pard"), []);
});

test("a chosen repository the engine no longer offers is listed last, noted, with its projects", () => {
  const items = sourceItems(available, { repos: ["gone/repo", "acme/api"], projects: [] }, [held("Old", "gone/repo")]);
  assert.deepEqual(items.at(-1), { key: "repo:gone/repo", value: "gone/repo", label: "gone/repo", notes: ["not available", "In Old"] });
});

test("rows group by owner: the viewer's own first, then the organizations by name", () => {
  const groups = groupByOwner(sourceItems(available), "kuxyy");
  assert.deepEqual(groups.map((g) => g.owner), ["kuxyy", "acme"]);
  assert.deepEqual(groups[0]?.items.map((i) => i.value), ["kuxyy/pard", "kuxyy/old-site"]);
  assert.deepEqual(groups[1]?.items.map((i) => i.value), ["acme/web", "acme/api"], "rows keep the engine's order inside a group");
  assert.deepEqual(groupByOwner(sourceItems(available), "KUXYY").map((g) => g.owner), ["kuxyy", "acme"]);
});

test("without a known viewer the owners are by name", () => {
  assert.deepEqual(groupByOwner(sourceItems(available), null).map((g) => g.owner), ["acme", "kuxyy"]);
  assert.deepEqual(groupByOwner([], "kuxyy"), []);
});

test("an owner and a name come from owner/name", () => {
  assert.equal(ownerOf("acme/api"), "acme");
  assert.equal(nameOf("acme/api"), "api");
  assert.equal(ownerOf("alone"), "alone");
  assert.equal(nameOf("alone"), "alone");
});

test("the search keeps rows that contain every word, ignoring case, notes included", () => {
  const items = sourceItems(available, undefined, [held("Backend", "acme/api")]);
  assert.deepEqual(filterItems(items, "OLD kuxyy").map((i) => i.key), ["repo:kuxyy/old-site"]);
  assert.deepEqual(filterItems(items, "backend").map((i) => i.key), ["repo:acme/api"]);
  assert.equal(filterItems(items, "  ").length, 4);
});

test("save sends the chosen repositories and keeps the GitHub Projects the sources already had", () => {
  const initial = { repos: ["gone/repo"], projects: [{ id: "PVT_1", title: "Roadmap" }] };
  const chosen = chosenKeys(initial);
  chosen.add("repo:kuxyy/pard");
  assert.deepEqual(toSourcesView(chosen, initial.projects), {
    repos: ["gone/repo", "kuxyy/pard"],
    projects: [{ id: "PVT_1", title: "Roadmap" }],
  });
  assert.deepEqual(toSourcesView(new Set(["repo:a/b"])), { repos: ["a/b"], projects: [] });
});

test("unchecking a repository removes it, and nothing chosen is empty even with Projects kept", () => {
  const chosen = chosenKeys({ repos: ["a/b", "c/d"], projects: [] });
  chosen.delete("repo:a/b");
  assert.deepEqual(toSourcesView(chosen).repos, ["c/d"]);
  assert.equal(isEmpty({ repos: [], projects: [{ id: "PVT_1", title: "Roadmap" }] }), true);
  assert.equal(isEmpty({ repos: ["a/b"], projects: [] }), false);
});
