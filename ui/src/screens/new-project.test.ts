import { test } from "node:test";
import assert from "node:assert/strict";

import {
  checkedRepos,
  createByDefault,
  defaultProjectTitle,
  isNewProject,
  newProjectId,
  projectHint,
  withCreatedProject,
  withNewProject,
  workflowsUrl,
} from "./new-project.ts";
import { project } from "../test/fixtures.ts";

test("the title offered is the repository's name, or the owner the repositories share", () => {
  assert.equal(defaultProjectTitle(["kuxyy/pard"]), "pard");
  assert.equal(defaultProjectTitle(["kuxyy/pard", "kuxyy/web"]), "kuxyy");
  assert.equal(defaultProjectTitle(["kuxyy/pard", "acme/web"]), "pard");
  assert.equal(defaultProjectTitle([]), "");
});

test("a new Project's id is temporary and well formed for the engine", () => {
  const id = newProjectId(1_796_774_400_000, 0.5);
  assert.ok(isNewProject(id));
  assert.match(id, /^new-[A-Za-z0-9_-]+$/);
  assert.notEqual(newProjectId(1, 0.1), newProjectId(1, 0.9));
  assert.equal(isNewProject("PVT_1"), false);
});

test("Create a Project comes checked only on the first setup, until declined once", () => {
  const empty = { repos: [], projects: [] };
  const pard = new Set(["repo:kuxyy/pard"]);
  assert.equal(createByDefault(empty, pard, null), true, "first setup, engine not answered yet");
  assert.equal(createByDefault(empty, pard, true), true);
  assert.equal(createByDefault(empty, pard, false), false, "saved without a Project before");
  assert.equal(createByDefault({ repos: ["kuxyy/pard"], projects: [] }, pard, true), false, "not the first setup");
  assert.equal(createByDefault(empty, new Set([...pard, "project:PVT_1"]), true), false, "a Project is checked");
});

test("the checked repositories come from the picker's keys, in order", () => {
  assert.deepEqual(checkedRepos(new Set(["repo:kuxyy/pard", "project:PVT_1", "repo:kuxyy/web"])), [
    "kuxyy/pard",
    "kuxyy/web",
  ]);
});

test("the new Project is chosen at once, then takes GitHub's id", () => {
  const sources = { repos: ["kuxyy/pard"], projects: [{ id: "PVT_1", title: "Roadmap" }] };
  const added = withNewProject(sources, "new-project-1", "pard");
  assert.deepEqual(added.projects, [
    { id: "PVT_1", title: "Roadmap" },
    { id: "new-project-1", title: "pard" },
  ]);
  assert.deepEqual(withCreatedProject(added, "new-project-1", "PVT_9").projects, [
    { id: "PVT_1", title: "Roadmap" },
    { id: "PVT_9", title: "pard" },
  ]);
  assert.equal(withCreatedProject(sources, "new-project-1", "PVT_9"), sources, "unchanged when not there");
});

test("the hint follows the create: creating, retrying, refused, then created", () => {
  const created = { id: "new-project-1", title: "pard", url: null };
  const shown = (write: ReturnType<typeof project>["write"]) => ({ ...project("new-project-1", "pard"), write });
  assert.deepEqual(projectHint(created, undefined), { kind: "creating", title: "pard" });
  assert.deepEqual(projectHint(created, shown({ state: "Pending" })), { kind: "creating", title: "pard" });
  assert.deepEqual(projectHint(created, shown({ state: "Retrying", error: "offline" })), {
    kind: "retrying",
    title: "pard",
    error: "offline",
  });
  assert.deepEqual(projectHint(created, shown({ state: "Rejected", reason: "no permission" })), {
    kind: "refused",
    title: "pard",
    reason: "no permission",
  });
  const done = { id: "PVT_9", title: "pard", url: "https://github.com/users/kuxyy/projects/12" };
  assert.deepEqual(projectHint(done, undefined), { kind: "created", title: "pard" });
  assert.equal(workflowsUrl("https://github.com/orgs/acme/projects/3/"), "https://github.com/orgs/acme/projects/3/workflows");
});
