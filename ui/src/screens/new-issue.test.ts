import { test } from "node:test";
import assert from "node:assert/strict";

import { issueByKey, loadStore } from "../store/store.ts";
import { project } from "../test/fixtures.ts";
import {
  chosenProjects,
  defaultRepo,
  defaultStatus,
  draftProblem,
  hasTypedText,
  priorityChoices,
  projectArgument,
  repoChoices,
  statusChoices,
  targetProject,
  temporaryId,
  withNewIssue,
  type NewIssueDraft,
} from "./new-issue.ts";

const roadmap = project("PVT_a", "Roadmap", {
  status: [
    ["Backlog", "Backlog"],
    ["Todo", "Todo"],
    ["Done", "Done"],
  ],
  priority: [
    ["P0", "Urgent"],
    ["P1", "High"],
  ],
  repositories: ["kuxyy/pard"],
});
const docs = project("PVT_b", "Docs", { repositories: ["kuxyy/site", "kuxyy/pard"] });

test("the repositories are the chosen ones, then those the chosen Projects link, once each", () => {
  assert.deepEqual(repoChoices(["kuxyy/pard"], [roadmap, docs]), ["kuxyy/pard", "kuxyy/site"]);
});

test("the form starts on the first Project's only repository, else the last one used", () => {
  const choices = ["kuxyy/site", "kuxyy/pard"];
  assert.equal(defaultRepo(choices, [roadmap, docs], "kuxyy/site"), "kuxyy/pard");
  assert.equal(defaultRepo(choices, [docs, roadmap], "kuxyy/site"), "kuxyy/site", "Docs links two");
  assert.equal(defaultRepo(choices, [docs], "kuxyy/gone"), "kuxyy/site", "a repository no longer chosen is skipped");
  assert.equal(defaultRepo([], [], null), null);
});

test("a new issue goes into the first chosen Project that links its repository", () => {
  assert.equal(targetProject("kuxyy/pard", [docs, roadmap])?.id, "PVT_b");
  assert.equal(targetProject("kuxyy/site", [roadmap, docs])?.id, "PVT_b");
  assert.equal(targetProject("kuxyy/other", [roadmap, docs]), null);
});

test("the status starts on Todo, the priority on none, from the Project's mapping", () => {
  assert.equal(defaultStatus(roadmap), "PVT_a_status_1");
  assert.deepEqual(
    statusChoices(roadmap).map((c) => c.name),
    ["Backlog", "Todo", "Done", "No status"],
  );
  assert.deepEqual(
    priorityChoices(roadmap).map((c) => c.name),
    ["No priority", "P0", "P1"],
  );
  assert.equal(defaultStatus(docs), null, "a Project with no status options");
});

test("the form needs a repository and a title, and knows when text would be lost", () => {
  assert.equal(draftProblem({ repo: "kuxyy/pard", title: " " }), "An issue needs a title.");
  assert.equal(draftProblem({ repo: "", title: "x" }), "Choose a repository.");
  assert.equal(draftProblem({ repo: "kuxyy/pard", title: "x" }), null);
  assert.equal(hasTypedText(" ", "\n"), false);
  assert.equal(hasTypedText("", "a body"), true);
});

test("a new issue shows at once with number 0, a temporary key and its item", () => {
  const store = loadStore({ issues: [], project_items: [], projects: [roadmap], comments: [] });
  const draft: NewIssueDraft = {
    repo: "kuxyy/pard",
    title: " Crash on start ",
    body: "Steps",
    project: chosenProjects(store, [{ id: "PVT_a", title: "" }])[0] ?? null,
    statusId: "PVT_a_status_1",
    priorityId: "PVT_a_priority_1",
  };
  const id = temporaryId(() => "1");
  assert.equal(id, "new-1");

  const created = withNewIssue(store, id, draft);

  const shown = issueByKey(created, "kuxyy/pard#new-1");
  assert.equal(shown?.number, 0);
  assert.equal(shown?.title, "Crash on start");
  assert.deepEqual(shown?.write, { state: "Pending" });
  const item = created.items.get("new-1:item");
  assert.deepEqual(item?.fields, { Status: "Todo", Priority: "P1" });
  assert.equal(item?.content_id, "new-1");
  assert.deepEqual(projectArgument(draft), {
    project_id: "PVT_a",
    status_option_id: "PVT_a_status_1",
    priority_option_id: "PVT_a_priority_1",
  });

  const alone = withNewIssue(store, "new-2", { ...draft, project: null });
  assert.equal(alone.items.size, 0);
  assert.equal(projectArgument({ ...draft, project: null }), null);
});
