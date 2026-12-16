import { test } from "node:test";
import assert from "node:assert/strict";

import {
  chosenProjects,
  joinTarget,
  NEW_PROJECT,
  projectPlan,
  repoProjects,
  targetOptions,
  unlinkedRepos,
  type ChosenProject,
  type RepoChoice,
} from "./repo-projects.ts";

const PARD = "kuxyy/pard";
const WEB = "kuxyy/web";
const NOTHING = { repos: [], projects: [] };
const roadmap: ChosenProject = { id: "PVT_1", title: "Roadmap", repositories: [] };

const plan = (
  repos: string[],
  choices: [string, RepoChoice][] = [],
  projects: ChosenProject[] = [],
  saved: Parameters<typeof repoProjects>[1] = NOTHING,
) => projectPlan(repoProjects(repos, saved, projects, new Map(choices)));

test("a repository being chosen gets a new Project of its own, named after it", () => {
  assert.deepEqual(plan([PARD, WEB]), {
    create: [
      { title: "pard", repos: [PARD] },
      { title: "web", repos: [WEB] },
    ],
    link: [],
    blocked: null,
  });
  assert.deepEqual(plan([PARD], [[PARD, { title: "  Work  " }]]).create, [{ title: "Work", repos: [PARD] }]);
});

test("a repository goes into another's new Project, or links to a chosen one", () => {
  assert.deepEqual(plan([PARD, WEB], [[WEB, { target: joinTarget(PARD) }]]), {
    create: [{ title: "pard", repos: [PARD, WEB] }],
    link: [],
    blocked: null,
  });
  assert.deepEqual(plan([PARD], [[PARD, { target: "PVT_1" }]], [roadmap]), {
    create: [],
    link: [{ projectId: "PVT_1", repo: PARD }],
    blocked: null,
  });
});

test("a repository linked to a chosen Project needs nothing", () => {
  const linked = { ...roadmap, repositories: [PARD] };
  const [row] = repoProjects([PARD], NOTHING, [linked], new Map());
  assert.deepEqual(row, { repo: PARD, state: "linked", projects: [{ id: "PVT_1", title: "Roadmap" }] });
  assert.deepEqual(plan([PARD], [], [linked]), { create: [], link: [], blocked: null });
});

test("Save waits while a repository has no Project or a new one has no title", () => {
  const saved = { repos: [PARD], projects: [] };
  assert.equal(plan([PARD], [], [], saved).blocked, "Choose a Project for kuxyy/pard.");
  assert.equal(plan([PARD], [[PARD, { target: NEW_PROJECT }]], [], saved).blocked, null);
  assert.equal(plan([PARD], [[PARD, { title: " " }]]).blocked, "Give the new Project of kuxyy/pard a title.");
  // Its Project was unchecked, or the other repository gave its new Project up.
  assert.equal(plan([PARD], [[PARD, { target: "PVT_1" }]]).blocked, "Choose a Project for kuxyy/pard.");
  assert.equal(
    plan([PARD, WEB], [[PARD, { target: "PVT_1" }], [WEB, { target: joinTarget(PARD) }]], [roadmap]).blocked,
    "Choose a Project for kuxyy/web.",
  );
});

test("an older repository waits for the saved Projects to be read before asking", () => {
  const saved = { repos: [PARD], projects: [{ id: "PVT_1", title: "Roadmap" }] };
  const unread = { ...roadmap, repositories: null };
  assert.equal(repoProjects([PARD], saved, [unread], new Map())[0]?.state, "checking");
  assert.equal(plan([PARD], [], [unread], saved).blocked, null);
  // A Project checked just now is not one the older choice could be linked to.
  assert.equal(repoProjects([PARD], { repos: [PARD], projects: [] }, [unread], new Map())[0]?.state, "choose");
  assert.deepEqual(unlinkedRepos([PARD], [unread]), []);
  assert.deepEqual(unlinkedRepos([PARD, WEB], [{ ...roadmap, repositories: [WEB] }]), [PARD]);
  assert.deepEqual(unlinkedRepos([PARD], []), [PARD]);
});

test("the choices offered are a new Project, the other new ones and the checked ones", () => {
  const rows = repoProjects([PARD, WEB], NOTHING, [roadmap], new Map());
  assert.deepEqual(targetOptions(WEB, rows, [roadmap]), [
    { value: NEW_PROJECT, label: "New Project" },
    { value: joinTarget(PARD), label: "New Project “pard” (of kuxyy/pard)" },
    { value: "PVT_1", label: "Roadmap" },
  ]);
});

test("a chosen Project's links are unknown until it is read", () => {
  const sources = [{ id: "PVT_1", title: "Roadmap" }];
  assert.equal(chosenProjects(sources, new Map())[0]?.repositories, null);
  const read = (repositories: string[], fields_loaded: boolean) =>
    chosenProjects(sources, new Map([["PVT_1", { title: "", repositories, fields_loaded }]]))[0];
  assert.equal(read([], false)?.repositories, null);
  assert.deepEqual(read([], true), { id: "PVT_1", title: "Roadmap", repositories: [] });
  assert.deepEqual(read([PARD], false)?.repositories, [PARD]);
});
