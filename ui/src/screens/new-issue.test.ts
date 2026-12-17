import { test } from "node:test";
import assert from "node:assert/strict";

import { issueByKey } from "../store/store.ts";
import { issue, milestone, planningStore, repoPlanning } from "../test/fixtures.ts";
import {
  defaultRepo,
  draftOf,
  draftProblem,
  hasTypedText,
  isRefusedNew,
  keepPicks,
  knownLabels,
  leavesProject,
  newIssueRepos,
  NO_PICKS,
  refusedStart,
  repoOffer,
  mergeLabels,
  startLabels,
  startRepos,
  temporaryId,
  withNewIssue,
  withoutNewIssue,
  type NewIssueDraft,
} from "./new-issue.ts";
import type { PardProject } from "./project-sources.ts";

const pard = { id: "pp_1", name: "Pard bugs", icon: "Cube", sources: [{ repo: "kuxyy/pard", label: "bug" }, { repo: "kuxyy/site", label: null }] } as PardProject;

test("the repositories are the scope's own first, then the chosen ones, once each", () => {
  assert.deepEqual(newIssueRepos(["kuxyy/site"], ["kuxyy/pard", "kuxyy/site"]), ["kuxyy/site", "kuxyy/pard"]);
  assert.deepEqual(newIssueRepos([], ["kuxyy/pard"]), ["kuxyy/pard"]);
});

test("the form starts on the scope's only repository, else the last one used, else the first", () => {
  const choices = ["kuxyy/site", "kuxyy/pard"];
  assert.equal(defaultRepo(choices, ["kuxyy/pard"], "kuxyy/site"), "kuxyy/pard");
  assert.equal(defaultRepo(choices, ["kuxyy/pard", "kuxyy/site"], "kuxyy/pard"), "kuxyy/pard");
  assert.equal(defaultRepo(choices, [], "kuxyy/pard"), "kuxyy/pard");
  assert.equal(defaultRepo(choices, ["kuxyy/gone"], "kuxyy/gone"), "kuxyy/site", "a repository no longer chosen is skipped");
  assert.equal(defaultRepo([], [], null), null);
});

test("a repository offers each part of the planning only when it has it, with Backlog as the default status", () => {
  const store = planningStore(
    [],
    [repoPlanning("kuxyy/pard"), repoPlanning("acme/bare", { statuses: [], priority: null, effort: null })],
    [milestone("kuxyy/pard", 1, "v1", "2026-12-20"), milestone("kuxyy/pard", 2, "Old", null, "closed")],
  );
  const offer = repoOffer(store, "kuxyy/pard");
  assert.deepEqual(offer.statuses, ["Backlog", "Todo", "In progress", "In review", "Done", "Not planned"]);
  assert.equal(offer.defaultStatus, "Backlog");
  assert.deepEqual(offer.priorities, ["Urgent", "High", "Medium", "Low"]);
  assert.deepEqual(offer.estimates, ["S", "M", "L"]);
  assert.deepEqual(offer.milestones, [{ title: "v1", due: "2026-12-20" }]);
  assert.deepEqual(repoOffer(store, "acme/bare"), { statuses: [], defaultStatus: null, priorities: [], estimates: [], milestones: [] });
  assert.equal(repoOffer(store, "unread/repo").defaultStatus, null, "nothing is offered before its options are read");
  // A repository whose first Backlog-category status is not named Backlog.
  const renamed = planningStore([], [repoPlanning("a/b", { statuses: [["Icebox", "Backlog"], ["Doing", "Started"]] })]);
  assert.equal(repoOffer(renamed, "a/b").defaultStatus, "Icebox");
});

test("another repository keeps each pick whose name exists there, in its spelling, and drops the others", () => {
  const store = planningStore(
    [],
    [repoPlanning("acme/web", { statuses: [["Backlog", "Backlog"], ["in progress", "Started"]], priority: ["High"], effort: ["S", "XL"] })],
    [milestone("acme/web", 1, "v2")],
  );
  const picks = { status: "In progress", priority: "Urgent", effort: "XL", milestone: "V2", labels: ["bug", "docs", "Feature"] };
  assert.deepEqual(keepPicks(picks, repoOffer(store, "acme/web"), ["BUG", "feature", "ui"]), {
    status: "in progress",
    priority: null,
    effort: "XL",
    milestone: "v2",
    labels: ["BUG", "feature"],
  });
  assert.deepEqual(keepPicks(NO_PICKS, repoOffer(store, "acme/web"), []), NO_PICKS);
});

test("inside a pard project the label of its source starts picked, and none when the whole repository is a source", () => {
  assert.deepEqual(startLabels(pard, "kuxyy/pard"), ["bug"]);
  assert.deepEqual(startLabels(pard, "kuxyy/site"), []);
  assert.deepEqual(startLabels(null, "kuxyy/pard"), []);
});

test("a label picked twice in another case goes out once", () => {
  assert.deepEqual(mergeLabels(["bug"], ["Bug", "ui"]), ["bug", "ui"]);
  assert.deepEqual(mergeLabels([], ["ui"]), ["ui"]);
});

test("removing the label that keeps the issue in the project says so, and only then", () => {
  assert.equal(leavesProject(pard, "kuxyy/pard", ["bug"]), null);
  assert.equal(leavesProject(pard, "kuxyy/pard", ["BUG", "ui"]), null, "ignoring case");
  assert.equal(leavesProject(pard, "kuxyy/pard", ["ui"]), "Without “bug” this issue will not show in Pard bugs.");
  assert.equal(leavesProject(pard, "kuxyy/pard", []), "Without “bug” this issue will not show in Pard bugs.");
  assert.equal(leavesProject(pard, "kuxyy/site", []), null, "the whole repository is a source");
  assert.equal(leavesProject(null, "kuxyy/pard", []), null);
  const elsewhere = { ...pard, sources: [{ repo: "acme/api", label: null }] } as PardProject;
  assert.equal(leavesProject(elsewhere, "kuxyy/pard", []), "Without its repository this issue will not show in Pard bugs.");
});

test("the form needs a repository and a title, and knows when text would be lost", () => {
  assert.equal(draftProblem({ repo: "kuxyy/pard", title: " " }), "An issue needs a title.");
  assert.equal(draftProblem({ repo: "", title: "x" }), "Choose a repository.");
  assert.equal(draftProblem({ repo: "kuxyy/pard", title: "x" }), null);
  assert.equal(hasTypedText(" ", "\n"), false);
  assert.equal(hasTypedText("", "a body"), true);
});

test("the draft carries only the picks, so a status is sent only when it was picked", () => {
  assert.deepEqual(draftOf("kuxyy/pard", "T", "B", NO_PICKS), {
    repo: "kuxyy/pard",
    title: "T",
    body: "B",
    planning: { status: null, priority: null, effort: null, milestone: null },
    labels: [],
  });
  assert.deepEqual(draftOf("kuxyy/pard", "T", "B", { status: "Backlog", priority: "High", effort: "M", milestone: "v1", labels: ["bug"] }), {
    repo: "kuxyy/pard",
    title: "T",
    body: "B",
    planning: { status: "Backlog", priority: "High", effort: "M", milestone: "v1" },
    labels: ["bug"],
  });
});

test("a new issue shows at once with number 0, a temporary key and every pick", () => {
  const store = planningStore(
    [issue(5, { labels: [{ name: "bug", color: "d73a4a" }] })],
    [repoPlanning("kuxyy/pard")],
    [milestone("kuxyy/pard", 7, "v1")],
  );
  const draft: NewIssueDraft = {
    repo: "kuxyy/pard",
    title: " Crash on start ",
    body: "Steps",
    planning: { status: "In progress", priority: "High", effort: "M", milestone: "v1" },
    labels: ["bug", "docs"],
  };
  const id = temporaryId(() => "1");
  assert.equal(id, "new-1");
  const created = withNewIssue(store, id, draft);
  const shown = issueByKey(created, "kuxyy/pard#new-1");
  assert.equal(shown?.number, 0);
  assert.equal(shown?.title, "Crash on start");
  assert.equal(shown?.state, "Open");
  assert.deepEqual(shown?.write, { state: "Pending" });
  assert.deepEqual(shown?.planning, {
    status: { name: "In progress", category: "Started" },
    priority: "High",
    effort: "M",
    milestone: { number: 7, title: "v1" },
  });
  assert.deepEqual(shown?.labels, [{ name: "bug", color: "d73a4a" }, { name: "docs", color: "" }]);
  assert.equal(store.issues.has(id), false, "the store it came from is untouched");

  // Nothing picked: no status until GitHub's answer brings Backlog, and an unknown milestone shows its title.
  const bare = withNewIssue(store, "new-2", { ...draft, planning: { status: null, priority: null, effort: null, milestone: "v9" }, labels: [] });
  assert.deepEqual(issueByKey(bare, "kuxyy/pard#new-2")?.planning, { status: null, priority: null, effort: null, milestone: { number: 0, title: "v9" } });
  // Done picked: the issue is closed from the start.
  const done = withNewIssue(store, "new-3", { ...draft, planning: { status: "Done" } });
  assert.equal(issueByKey(done, "kuxyy/pard#new-3")?.state, "Closed");
});

test("only a new issue GitHub refused is made again or discarded", () => {
  const refused = { node_id: "new-1", write: { state: "Rejected" as const, reason: "no" } };
  assert.equal(isRefusedNew(refused), true);
  assert.equal(isRefusedNew({ ...refused, write: { state: "Pending" as const } }), false);
  assert.equal(isRefusedNew({ ...refused, node_id: "I_1" }), false, "an issue on GitHub");
});

test("a refused issue opens the form with everything it was made with, on its repository", () => {
  const start = refusedStart("new-1", {
    repo: "kuxyy/gone",
    title: "Crash",
    body: "Steps",
    project_id: null,
    status_option_id: null,
    priority_option_id: null,
    planning: { status: "Todo", priority: "High", effort: "M", milestone: "v1" },
    labels: ["bug"],
    reason: "Issues are disabled",
  });
  assert.deepEqual(start, {
    replaces: "new-1",
    repo: "kuxyy/gone",
    title: "Crash",
    body: "Steps",
    picks: { status: "Todo", priority: "High", effort: "M", milestone: "v1", labels: ["bug"] },
    reason: "Issues are disabled",
  });
  assert.deepEqual(startRepos(["kuxyy/pard"], start), ["kuxyy/gone", "kuxyy/pard"], "no longer chosen");
  assert.deepEqual(startRepos(["kuxyy/gone"], start), ["kuxyy/gone"]);
  assert.deepEqual(startRepos(["kuxyy/pard"], null), ["kuxyy/pard"]);
  // A refused issue sent with nothing picked starts with nothing picked.
  const bare = refusedStart("new-2", { ...{ repo: "a/b", title: "t", body: "", project_id: null, status_option_id: null, priority_option_id: null, reason: "x" }, planning: { status: null, priority: null, effort: null, milestone: null }, labels: [] });
  assert.deepEqual(bare.picks, NO_PICKS);
});

test("a discarded new issue leaves the store", () => {
  const empty = planningStore([], [repoPlanning("kuxyy/pard")]);
  const draft: NewIssueDraft = { repo: "kuxyy/pard", title: "Crash", body: "", planning: {}, labels: [] };
  const store = withoutNewIssue(withNewIssue(empty, "new-1", draft), "new-1");
  assert.equal(store.issues.size, 0);
});

test("the labels a repository offers are those its issues already carry and the ones read, by name", () => {
  const store = planningStore(
    [
      issue(1, { labels: [{ name: "bug", color: "d73a4a" }, { name: "ui", color: "" }] }),
      issue(2, { repo: "acme/web", node_id: "I_w2", labels: [{ name: "web", color: "" }] }),
    ],
    [],
  );
  assert.deepEqual(knownLabels(store, "kuxyy/pard", ["docs", "BUG"]), ["BUG", "docs", "ui"]);
  assert.deepEqual(knownLabels(store, "ACME/WEB", []), ["web"], "ignoring case");
});
