import { test } from "node:test";
import assert from "node:assert/strict";

import { loadStore } from "../store/store.ts";
import { comment, issue, item, project } from "../test/fixtures.ts";
import { buildRows, listIssues } from "./issue-list.ts";
import { detailAction, initial, issueDetail, labelColor, longDate, stepOpen } from "./issue-detail.ts";

/** Chosen Projects as `SourcesView.projects` holds them, with no title. */
const chosen = (...ids: string[]) => ids.map((id) => ({ id, title: "" }));

const keys = { key: "", ctrlKey: false, metaKey: false, altKey: false };

test("the detail takes Status and Priority from the first chosen Project and lists the other fields", () => {
  const store = loadStore({ pull_requests: [],
    issues: [issue(1, { labels: [{ name: "bug", color: "d73a4a" }] })],
    project_items: [
      item(1, "PVT_b", { Status: "Done", Estimate: "3" }),
      item(1, "PVT_a", { status: "In progress", Priority: "P0", Iteration: "Cycle 4", Notes: " " }),
    ],
    projects: [],
    comments: [],
  });
  const detail = issueDetail(store, "kuxyy/pard#1", chosen("PVT_a", "PVT_b"));
  assert.ok(detail);
  assert.equal(detail.status, "In progress");
  assert.equal(detail.priority, "P0");
  assert.equal(detail.statusTone, "in-progress");
  assert.equal(detail.priorityLevel, "urgent");
  assert.equal(detail.cycle, null, "no cycle until the Project's fields are read");
  assert.deepEqual(detail.projects, [
    // The first Project's Status and Priority are on top, blank values are left out.
    { projectId: "PVT_a", title: "Project 1", fields: [{ name: "Iteration", value: "Cycle 4" }] },
    // Another Project keeps its Status: it differs from the one on top.
    {
      projectId: "PVT_b",
      title: "Project 2",
      fields: [
        { name: "Estimate", value: "3" },
        { name: "Status", value: "Done" },
      ],
    },
  ]);
});

test("the detail reads the first Project's mapped fields and names each Project by its title", () => {
  const portuguese = project("PVT_pt", "teste marco 0", {
    status: [["Revisão", "InProgress"]],
    priorityName: "Prioridade",
    priority: [["Alta", "High"]],
    cycleName: "Ciclo",
    cycles: ["Ciclo 1"],
  });
  const store = loadStore({ pull_requests: [],
    issues: [issue(1)],
    project_items: [
      item(1, "PVT_pt", { Status: "Revisão", Prioridade: "Alta", Ciclo: "Ciclo 1", Estimativa: "3" }),
      item(1, "PVT_ds", { Status: "Done", Priority: "P2" }),
      item(1, "PVT_untitled", { Status: "Todo" }),
    ],
    projects: [portuguese],
    comments: [],
  });
  const sources = [
    { id: "PVT_pt", title: "Old title" },
    { id: "PVT_ds", title: "Design System" },
    { id: "PVT_untitled", title: "" },
  ];
  const detail = issueDetail(store, "kuxyy/pard#1", sources);
  assert.ok(detail);
  assert.deepEqual(
    [detail.status, detail.statusTone, detail.priority, detail.priorityLevel, detail.cycle],
    ["Revisão", "in-progress", "Alta", "high", "Ciclo 1"],
  );
  assert.deepEqual(detail.projects, [
    // The store's title wins; the mapped fields shown on top are left out.
    { projectId: "PVT_pt", title: "teste marco 0", fields: [{ name: "Estimativa", value: "3" }] },
    // Not in the store yet: the title it was chosen with.
    {
      projectId: "PVT_ds",
      title: "Design System",
      fields: [
        { name: "Priority", value: "P2" },
        { name: "Status", value: "Done" },
      ],
    },
    // No title anywhere: its place.
    { projectId: "PVT_untitled", title: "Project 3", fields: [{ name: "Status", value: "Todo" }] },
  ]);
});

test("an issue from a repository not chosen, in a chosen Project, has its full detail", () => {
  const store = loadStore({ pull_requests: [],
    issues: [
      issue(5, {
        node_id: "I_other_5",
        repo: "acme/elsewhere",
        body: "From another repository.",
        labels: [{ name: "infra", color: "0e8a16" }],
        assignees: [{ login: "octocat", avatar_url: "" }],
      }),
    ],
    project_items: [{ ...item(5, "PVT_a", { Status: "Todo", Priority: "P1" }), content_id: "I_other_5" }],
    projects: [project("PVT_a", "Roadmap", { status: [["Todo", "Todo"]], priority: [["P1", "High"]] })],
    comments: [],
  });
  const rows = buildRows(listIssues(store, ["PVT_a"]));
  assert.deepEqual(
    rows.map((r) => (r.kind === "group" ? r.name : r.item.key)),
    ["Todo", "acme/elsewhere#5"],
  );
  const detail = issueDetail(store, "acme/elsewhere#5", [{ id: "PVT_a", title: "Roadmap" }]);
  assert.ok(detail);
  assert.deepEqual([detail.status, detail.priority, detail.priorityLevel], ["Todo", "P1", "high"]);
  assert.equal(detail.issue.body, "From another repository.");
  assert.deepEqual(detail.issue.assignees, [{ login: "octocat", avatar_url: "" }]);
  assert.deepEqual(detail.projects, [{ projectId: "PVT_a", title: "Roadmap", fields: [] }]);
});

test("a label's dot takes its GitHub color only when it is six hex digits", () => {
  // eslint-disable-next-line pard/no-literal-colors-ts -- a label's GitHub color is data under test, not a theme color
  assert.equal(labelColor("d73a4a"), "#d73a4a");
  // eslint-disable-next-line pard/no-literal-colors-ts -- as above
  assert.equal(labelColor("0E8A16"), "#0E8A16");
  assert.equal(labelColor(""), null);
  assert.equal(labelColor("red"), null);
  assert.equal(labelColor("d73a4a;background:url(x)"), null);
  // eslint-disable-next-line pard/no-literal-colors-ts -- as above
  assert.equal(labelColor("#d73a4a"), null);
});

test("an assignee without an avatar shows the first letter of the login", () => {
  assert.equal(initial("octocat"), "O");
  assert.equal(initial(" kuxyy"), "K");
  assert.equal(initial(""), "?");
});

test("the detail names linked issues the store holds and marks the others", () => {
  const store = loadStore({ pull_requests: [],
    issues: [
      issue(1, { sub_issues: ["I_2", "I_9"], blocked_by: ["I_3"] }),
      issue(2, { title: "Child" }),
      issue(3, { title: "Blocker", state: "Closed" }),
    ],
    project_items: [],
    projects: [],
    comments: [],
  });
  const detail = issueDetail(store, "kuxyy/pard#1", []);
  assert.ok(detail);
  assert.equal(detail.status, null);
  assert.deepEqual(detail.projects, []);
  assert.deepEqual(detail.subIssues, [
    { nodeId: "I_2", key: "kuxyy/pard#2", title: "Child", state: "Open" },
    { nodeId: "I_9", key: null, title: null, state: null },
  ]);
  assert.deepEqual(detail.blockedBy, [{ nodeId: "I_3", key: "kuxyy/pard#3", title: "Blocker", state: "Closed" }]);
});

test("an issue the store no longer holds has no detail", () => {
  assert.equal(issueDetail(loadStore({ issues: [issue(1)], project_items: [], projects: [], comments: [], pull_requests: [] }), "kuxyy/pard#2", []), null);
});

test("J/K in the detail walk the list order, stop at the ends and do nothing outside the list", () => {
  const store = loadStore({ pull_requests: [],
    issues: [issue(1), issue(2), issue(3)],
    project_items: [item(1, "PVT_a", { Status: "Todo" }), item(2, "PVT_a", { Status: "Done" })],
    projects: [],
    comments: [],
  });
  // Todo: #1; Done: #2; No status: #3.
  const rows = buildRows(listIssues(store, ["PVT_a"]));
  assert.equal(stepOpen(rows, "kuxyy/pard#1", 1), "kuxyy/pard#2");
  assert.equal(stepOpen(rows, "kuxyy/pard#2", 1), "kuxyy/pard#3");
  assert.equal(stepOpen(rows, "kuxyy/pard#2", -1), "kuxyy/pard#1");
  assert.equal(stepOpen(rows, "kuxyy/pard#3", 1), null);
  assert.equal(stepOpen(rows, "kuxyy/pard#1", -1), null);
  assert.equal(stepOpen(rows, "kuxyy/pard#7", 1), null);
});

test("the detail's keys: Esc goes back, J/K step, nothing while typing or with a modifier", () => {
  assert.equal(detailAction({ ...keys, key: "Escape" }, false), "back");
  assert.equal(detailAction({ ...keys, key: "j" }, false), "next");
  assert.equal(detailAction({ ...keys, key: "J" }, false), "next");
  assert.equal(detailAction({ ...keys, key: "k" }, false), "previous");
  assert.equal(detailAction({ ...keys, key: "s" }, false), "status");
  assert.equal(detailAction({ ...keys, key: "P" }, false), "priority");
  assert.equal(detailAction({ ...keys, key: "l" }, false), "labels");
  assert.equal(detailAction({ ...keys, key: "A" }, false), "assignees");
  assert.equal(detailAction({ ...keys, key: "l" }, true), null);
  assert.equal(detailAction({ ...keys, key: "a" }, true), null);
  assert.equal(detailAction({ ...keys, key: "s" }, true), null);
  // Arrows scroll the description.
  assert.equal(detailAction({ ...keys, key: "ArrowDown" }, false), null);
  assert.equal(detailAction({ ...keys, key: "j" }, true), null);
  assert.equal(detailAction({ ...keys, key: "Escape" }, true), null);
  assert.equal(detailAction({ ...keys, key: "j", ctrlKey: true }, false), null);
  // R (reply) goes to the comment box; typing an r in a field is just a letter.
  assert.equal(detailAction({ ...keys, key: "r" }, false), "comment");
  assert.equal(detailAction({ ...keys, key: "R" }, false), "comment");
  assert.equal(detailAction({ ...keys, key: "r" }, true), null);
  // Enter and Delete act on a new issue GitHub refused; never while typing.
  assert.equal(detailAction({ ...keys, key: "Enter" }, false), "reopen");
  assert.equal(detailAction({ ...keys, key: "Delete" }, false), "discard");
  assert.equal(detailAction({ ...keys, key: "Delete" }, true), null);
});

test("the detail's date has the year", () => {
  assert.equal(longDate("2026-12-09T15:00:00Z", "UTC"), "Dec 9, 2026");
  assert.equal(longDate("not a date"), "");
});

test("the detail lists its issue's comments oldest first, and none of another issue's", () => {
  const store = loadStore({ pull_requests: [],
    issues: [issue(1), issue(2)],
    project_items: [],
    projects: [],
    comments: [comment(2, 1, 30), comment(1, 1, 10), comment(3, 2, 5)],
  });
  assert.deepEqual(
    issueDetail(store, "kuxyy/pard#1", [])?.comments.map((c) => c.node_id),
    ["IC_1", "IC_2"],
  );
  assert.deepEqual(issueDetail(store, "kuxyy/pard#2", [])?.comments.map((c) => c.node_id), ["IC_3"]);
  assert.deepEqual(issueDetail(loadStore({ issues: [issue(1)], project_items: [], projects: [], comments: [], pull_requests: [] }), "kuxyy/pard#1", [])?.comments, []);
});

test("E edits, C creates and Shift+C closes or reopens, whatever Caps Lock says", () => {
  const press = (key: string, shiftKey = false) => ({ ...keys, key, shiftKey });
  assert.equal(detailAction(press("e"), false), "edit");
  assert.equal(detailAction(press("c"), false), "create");
  assert.equal(detailAction(press("C", true), false), "toggle-state");
  assert.equal(detailAction(press("C"), false), "create", "Caps Lock alone");
  assert.equal(detailAction(press("c", true), false), "toggle-state", "Shift with Caps Lock");
  assert.equal(detailAction(press("C", true), true), null, "never while typing");
});
