import { test } from "node:test";
import assert from "node:assert/strict";

import {
  checkedRepos,
  isNewProject,
  newProjectId,
  projectHint,
  renamePicked,
  withCreatedProject,
  withNewProject,
  workflowsUrl,
} from "./new-project.ts";
import { project } from "../test/fixtures.ts";

test("a new Project's id is temporary and well formed for the engine", () => {
  const id = newProjectId(1_796_774_400_000, 0.5);
  assert.ok(isNewProject(id));
  assert.match(id, /^new-[A-Za-z0-9_-]+$/);
  assert.notEqual(newProjectId(1, 0.1), newProjectId(1, 0.9));
  assert.equal(isNewProject("PVT_1"), false);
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

test("a confirmed Project takes GitHub's id in what the picker holds, so saving again keeps it", () => {
  const picked = {
    chosen: new Set(["repo:kuxyy/pard", "project:new-project-1", "project:PVT_1"]),
    made: new Map([["new-project-1", "pard"]]),
    choices: new Map([
      ["kuxyy/pard", { target: "new-project-1", title: "pard" }],
      ["kuxyy/web", { title: "web" }],
    ]),
  };
  const renamed = renamePicked(picked, new Map([["new-project-1", "PVT_9"]]));
  assert.deepEqual([...renamed.chosen], ["repo:kuxyy/pard", "project:PVT_9", "project:PVT_1"]);
  assert.deepEqual([...renamed.made], [["PVT_9", "pard"]]);
  assert.deepEqual(renamed.choices.get("kuxyy/pard"), { target: "PVT_9", title: "pard" });
  assert.deepEqual(renamed.choices.get("kuxyy/web"), { title: "web" });
});
