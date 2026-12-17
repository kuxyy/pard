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
  initialPick,
  isRefusedNew,
  priorityChoices,
  projectArgument,
  refusedStart,
  repoChoices,
  startRepos,
  statusChoices,
  targetProject,
  temporaryId,
  withNewIssue,
  withoutNewIssue,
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

test("the status starts on the first option, the priority on none, from the Project's mapping", () => {
  assert.equal(defaultStatus(roadmap), "PVT_a_status_0");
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

test("the status starts on the Project's initial status: pard's while Item added is off, GitHub's while on", () => {
  // Off: pard decides, the initial status chosen in Sources, else the first option.
  assert.equal(defaultStatus({ ...roadmap, initial_status: "PVT_a_status_2" }), "PVT_a_status_2");
  assert.equal(
    defaultStatus({ ...roadmap, initial_status: "PVT_a_gone" }),
    "PVT_a_status_0",
    "an option the Project no longer has: the first option",
  );
  // On: GitHub decides, as pard learned it, whatever was chosen in pard.
  const byGithub = { ...roadmap, initial_status: "PVT_a_status_2", status_set_by_github: true };
  assert.equal(defaultStatus({ ...byGithub, github_status: "PVT_a_status_0" }), "PVT_a_status_0");
  assert.equal(defaultStatus({ ...byGithub, github_status: null }), "PVT_a_status_1", "not learned yet: Todo");
});

test("the form needs a repository and a title, and knows when text would be lost", () => {
  assert.equal(draftProblem({ repo: "kuxyy/pard", title: " " }), "An issue needs a title.");
  assert.equal(draftProblem({ repo: "", title: "x" }), "Choose a repository.");
  assert.equal(draftProblem({ repo: "kuxyy/pard", title: "x" }), null);
  assert.equal(hasTypedText(" ", "\n"), false);
  assert.equal(hasTypedText("", "a body"), true);
});

test("a new issue shows at once with number 0, a temporary key and its item", () => {
  const store = loadStore({ issues: [], project_items: [], projects: [roadmap], comments: [], pull_requests: [] });
  const draft: NewIssueDraft = {
    repo: "kuxyy/pard",
    title: " Crash on start ",
    body: "Steps",
    project: chosenProjects(store, [{ id: "PVT_a", title: "" }])[0] ?? null,
    statusId: "PVT_a_status_1",
    statusPicked: false,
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

test("only a new issue GitHub refused is made again or discarded", () => {
  const refused = { node_id: "new-1", write: { state: "Rejected" as const, reason: "no" } };
  assert.equal(isRefusedNew(refused), true);
  assert.equal(isRefusedNew({ ...refused, write: { state: "Pending" as const } }), false);
  assert.equal(isRefusedNew({ ...refused, node_id: "I_1" }), false, "an issue on GitHub");
});

test("a refused issue opens the form with what it was made with, on its repository", () => {
  const start = refusedStart("new-1", {
    repo: "kuxyy/gone",
    title: "Crash",
    body: "Steps",
    project_id: "PVT_a",
    status_option_id: "PVT_a_status_0",
    priority_option_id: null,
    planning: { status: null, priority: null, effort: null, milestone: null },
    labels: [],
    reason: "Issues are disabled",
  });
  assert.deepEqual(start, {
    replaces: "new-1",
    repo: "kuxyy/gone",
    title: "Crash",
    body: "Steps",
    projectId: "PVT_a",
    statusId: "PVT_a_status_0",
    priorityId: null,
    reason: "Issues are disabled",
  });
  assert.deepEqual(startRepos(["kuxyy/pard"], start), ["kuxyy/gone", "kuxyy/pard"], "no longer chosen");
  assert.deepEqual(startRepos(["kuxyy/gone"], start), ["kuxyy/gone"]);
  assert.deepEqual(startRepos(["kuxyy/pard"], null), ["kuxyy/pard"]);
});

test("a discarded new issue leaves the store with its item", () => {
  const empty = loadStore({ issues: [], project_items: [], projects: [roadmap], comments: [], pull_requests: [] });
  const draft: NewIssueDraft = {
    repo: "kuxyy/pard",
    title: "Crash",
    body: "",
    project: roadmap,
    statusId: null,
    statusPicked: false,
    priorityId: null,
  };
  const store = withoutNewIssue(withNewIssue(empty, "new-1", draft), "new-1");
  assert.equal(store.issues.size, 0);
  assert.equal(store.items.size, 0);
});

test("while GitHub's Item added to project is on, an untouched status is left to GitHub; a picked one is sent", () => {
  const store = loadStore({ issues: [], project_items: [], projects: [roadmap], comments: [], pull_requests: [] });
  const byGithub = { ...roadmap, status_set_by_github: true, github_status: "PVT_a_status_1" };
  const draft: NewIssueDraft = {
    repo: "kuxyy/pard",
    title: "Crash on start",
    body: "",
    project: byGithub,
    statusId: "PVT_a_status_1",
    statusPicked: false,
    priorityId: null,
  };

  assert.equal(projectArgument(draft)?.status_option_id, null, "GitHub decides");
  const shown = withNewIssue(store, "new-1", draft).items.get("new-1:item");
  assert.deepEqual(shown?.fields, {}, "nothing shown that pard does not send");

  assert.equal(projectArgument({ ...draft, statusPicked: true })?.status_option_id, "PVT_a_status_1");
  assert.equal(projectArgument({ ...draft, project: roadmap })?.status_option_id, "PVT_a_status_1", "off: pard sends it");
});

test("the form starts untouched on the Project's default, or on what a refused issue was made with", () => {
  const byGithub = { ...roadmap, status_set_by_github: true, github_status: "PVT_a_status_0" };
  assert.deepEqual(initialPick(byGithub, null), { status: "PVT_a_status_0", priority: null, statusPicked: false });
  const start = {
    replaces: "new-1",
    repo: "kuxyy/pard",
    title: "x",
    body: "",
    projectId: "PVT_a",
    statusId: "PVT_a_status_2",
    priorityId: "PVT_a_priority_0",
    reason: "no",
  };
  assert.deepEqual(initialPick(byGithub, start), { status: "PVT_a_status_2", priority: "PVT_a_priority_0", statusPicked: true });
  assert.deepEqual(
    initialPick(byGithub, { ...start, statusId: null }),
    { status: "PVT_a_status_0", priority: "PVT_a_priority_0", statusPicked: false },
    "left to GitHub then: left to GitHub again",
  );
  assert.deepEqual(
    initialPick(roadmap, { ...start, statusId: null }),
    { status: null, priority: "PVT_a_priority_0", statusPicked: true },
    "No status, picked while pard decides",
  );
  assert.deepEqual(initialPick(roadmap, { ...start, projectId: "PVT_b" }).statusPicked, false, "another Project");
});
