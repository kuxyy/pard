import { test } from "node:test";
import assert from "node:assert/strict";

import {
  autoAddTitle,
  chosenKeys,
  filterItems,
  projectTitles,
  roleMappings,
  sourceItems,
  toSourcesView,
  withRole,
} from "./sources-list.ts";
import { iterationField, project, selectField, unreadProject } from "../test/fixtures.ts";

const available = {
  repos: [
    { full_name: "kuxyy/pard", private: false, archived: false },
    { full_name: "kuxyy/old-site", private: true, archived: true },
  ],
  projects: [{ id: "PVT_1", title: "Roadmap", owner: "kuxyy", closed: true }],
};

test("rows list repositories first and note private, archived and closed", () => {
  const items = sourceItems(available);
  assert.deepEqual(
    items.map((i) => [i.key, i.notes]),
    [
      ["repo:kuxyy/pard", []],
      ["repo:kuxyy/old-site", ["private", "archived"]],
      ["project:PVT_1", ["kuxyy", "closed"]],
    ],
  );
});

test("the search keeps rows that contain every word, ignoring case", () => {
  const items = sourceItems(available);
  assert.deepEqual(filterItems(items, "OLD kuxyy").map((i) => i.key), ["repo:kuxyy/old-site"]);
  assert.deepEqual(filterItems(items, "road").map((i) => i.key), ["project:PVT_1"]);
  assert.equal(filterItems(items, "  ").length, 3);
});

test("save keeps a chosen source the engine no longer offers", () => {
  const chosen = chosenKeys({ repos: ["gone/repo"], projects: [{ id: "PVT_1", title: "Roadmap" }] });
  chosen.add("repo:kuxyy/pard");
  assert.deepEqual(toSourcesView(chosen), {
    repos: ["gone/repo", "kuxyy/pard"],
    projects: [{ id: "PVT_1", title: "" }],
  });
});

test("save sends each chosen Project with its title, kept when the engine no longer offers it", () => {
  const initial = {
    repos: [],
    projects: [
      { id: "PVT_1", title: "Old roadmap" },
      { id: "PVT_gone", title: "Lost access" },
    ],
  };
  const titles = projectTitles(initial, {
    repos: [],
    projects: [
      { id: "PVT_1", title: "Roadmap", owner: "kuxyy", closed: false },
      { id: "PVT_new", title: "Design System", owner: "kuxyy", closed: false },
    ],
  });
  const chosen = chosenKeys(initial);
  chosen.add("project:PVT_new");
  assert.deepEqual(toSourcesView(chosen, titles).projects, [
    { id: "PVT_1", title: "Roadmap" },
    { id: "PVT_gone", title: "Lost access" },
    { id: "PVT_new", title: "Design System" },
  ]);
  // Before the list loads, the titles chosen before are kept.
  assert.deepEqual(toSourcesView(chosenKeys(initial), projectTitles(initial, null)).projects, initial.projects);
});

test("the mapping line names each role's field and offers the fields that can play it", () => {
  const portuguese = project("PVT_pt", "teste marco 0", {
    status: [["Todo", "Todo"]],
    priorityName: "Prioridade",
    priority: [["Alta", "High"]],
    cycleName: "Ciclo",
    cycles: ["Ciclo 1"],
    extraFields: [selectField("PVT_pt_area", "Área", ["Web"]), iterationField("PVT_pt_sprint", "Sprint", [])],
  });
  const line = (p = portuguese, mapping = p.mapping) =>
    roleMappings(p, mapping).map((r) => `${r.label}: ${r.fieldName ?? "not found"} [${r.choices.map((c) => c.name).join(", ")}]`);
  assert.deepEqual(line(), [
    "Status: Status [Status, Prioridade, Área]",
    "Priority: Prioridade [Status, Prioridade, Área]",
    "Cycle: Ciclo [Ciclo, Sprint]",
    "Estimate: not found []",
  ]);

  // A role no field plays is "not found".
  const missing = project("PVT_x", "No priority", { status: [["Todo", "Todo"]], priorityName: null });
  assert.deepEqual(line(missing), [
    "Status: Status [Status]",
    "Priority: not found [Status]",
    "Cycle: not found []",
    "Estimate: not found []",
  ]);

  // Picking a field, or None, changes only that role.
  const picked = withRole(portuguese.mapping, "priority", "PVT_pt_area");
  assert.deepEqual(picked, {
    status_field_id: "PVT_pt_status",
    priority_field_id: "PVT_pt_area",
    cycle_field_id: "PVT_pt_cycle",
    estimate_field_id: null,
  });
  assert.equal(line(portuguese, picked)[1], "Priority: Área [Status, Prioridade, Área]");
  assert.equal(line(portuguese, withRole(portuguese.mapping, "cycle", null))[2], "Cycle: not found [Ciclo, Sprint]");
});

test("pard offers to add a field only for a role no field plays, once the fields were read", () => {
  const plain = project("PVT_x", "Plain", { status: [["Todo", "Todo"]], priorityName: null });
  const canAdd = (p = plain) =>
    roleMappings(p)
      .filter((r) => r.canAdd)
      .map((r) => r.role);
  assert.deepEqual(canAdd(), ["priority", "cycle", "estimate"]);
  // Mapped roles are not offered; status never is.
  const full = project("PVT_pt", "teste marco 0", { status: [["Todo", "Todo"]], cycleName: "Ciclo", cycles: ["C1"] });
  assert.deepEqual(canAdd(full), ["estimate"]);
  // A field with the role's name that plays nothing: adding another would clash on GitHub.
  const named = project("PVT_y", "Named", {
    status: [["Todo", "Todo"]],
    priorityName: null,
    extraFields: [selectField("PVT_y_est", "estimate", ["S"])],
  });
  assert.deepEqual(canAdd(named), ["priority", "cycle"]);
  // Before the first read nothing is known to be missing.
  assert.deepEqual(canAdd(unreadProject("PVT_z")), []);
});

test("a Project being created in pard is listed last among the Projects, noted as such", () => {
  const initial = { repos: [], projects: [{ id: "new-project-1", title: "pard" }, { id: "PVT_1", title: "Roadmap" }] };
  const items = sourceItems(available, initial);
  assert.deepEqual(
    items.filter((i) => i.kind === "project").map((i) => [i.key, i.label, i.notes]),
    [
      ["project:PVT_1", "Roadmap", ["kuxyy", "closed"]],
      ["project:new-project-1", "pard", ["being created"]],
    ],
  );
});

test("auto-add's tooltip says when none of the Project's linked repositories is chosen", () => {
  const p = project("PVT_1", "Planning", { repositories: ["kuxyy/pard"] });
  assert.equal(
    autoAddTitle(p, true, ["kuxyy/pard"]),
    "pard adds the open issues of kuxyy/pard, and new ones as they come, to this Project. Click to turn it off.",
  );
  assert.equal(
    autoAddTitle(p, true, ["kuxyy/other"]),
    "pard adds nothing yet: none of this Project's linked repositories (kuxyy/pard) is chosen. Choose one to add " +
      "its open issues. Click to turn it off.",
  );
  assert.equal(
    autoAddTitle(project("PVT_2", "Empty", { repositories: [] }), true, ["kuxyy/pard"]),
    "pard adds nothing yet: this Project has no linked repository. Click to turn it off.",
  );
  assert.equal(
    autoAddTitle(p, false, []),
    "Off: pard adds nothing to this Project. Click to add the open issues of kuxyy/pard, and new ones as they come.",
  );
});
