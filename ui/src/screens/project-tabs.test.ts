import assert from "node:assert/strict";
import { test } from "node:test";
import type { ProjectGithubView } from "../ipc/bindings.ts";
import { openTab, projectTabs, tabStep } from "./project-tabs.ts";

const view = (id: string, name: string): ProjectGithubView => ({
  id,
  number: 1,
  name,
  layout: "Table",
  filter: "",
  group_by: [],
  vertical_group_by: [],
  sort_by: [],
});

const TABS = projectTabs([view("V2", "Board"), view("V1", "Bugs")]);
const key = (name: string) => ({ key: name, ctrlKey: false, metaKey: false, altKey: false });

test("Overview, Issues, then the views in GitHub's order", () => {
  assert.deepEqual(
    TABS.map((t) => t.label),
    ["Overview", "Issues", "Board", "Bugs"],
  );
  assert.deepEqual(
    projectTabs([]).map((t) => t.id),
    ["overview", "issues"],
  );
});

test("a view that is gone falls back to Issues", () => {
  assert.equal(openTab("view:V1", TABS), "view:V1");
  assert.equal(openTab("view:V9", TABS), "issues");
  assert.equal(openTab("overview", TABS), "overview");
});

test("the arrows wrap around, Home and End go to the ends", () => {
  assert.equal(tabStep(key("ArrowRight"), TABS, "issues"), "view:V2");
  assert.equal(tabStep(key("ArrowLeft"), TABS, "overview"), "view:V1");
  assert.equal(tabStep(key("ArrowRight"), TABS, "view:V1"), "overview");
  assert.equal(tabStep(key("Home"), TABS, "view:V1"), "overview");
  assert.equal(tabStep(key("End"), TABS, "overview"), "view:V1");
  assert.equal(tabStep(key("j"), TABS, "issues"), null);
  assert.equal(tabStep({ ...key("ArrowRight"), ctrlKey: true }, TABS, "issues"), null);
});
