import assert from "node:assert/strict";
import test from "node:test";
import {
  DEFAULT_SIDEBAR_PREFS,
  expandProject,
  isModuleHidden,
  isProjectExpanded,
  moreWorkspaceModules,
  toggleModuleHidden,
  toggleMoreExpanded,
  toggleProjectExpanded,
  toggleWorkspaceCollapsed,
  visibleWorkspaceModules,
} from "./sidebar-prefs.ts";

test("default sidebar keeps Workspace open, More collapsed, and secondary modules in More", () => {
  assert.equal(DEFAULT_SIDEBAR_PREFS.workspace_collapsed, false);
  assert.equal(DEFAULT_SIDEBAR_PREFS.more_expanded, false);
  assert.deepEqual(visibleWorkspaceModules(DEFAULT_SIDEBAR_PREFS), ["all", "prs"]);
  assert.deepEqual(moreWorkspaceModules(DEFAULT_SIDEBAR_PREFS), ["actions", "releases", "documents"]);
  assert.equal(isModuleHidden(DEFAULT_SIDEBAR_PREFS, "actions"), true);
  assert.equal(isModuleHidden(DEFAULT_SIDEBAR_PREFS, "prs"), false);
});

test("toggling a module moves it cleanly between Workspace and More in stable order", () => {
  const shownActions = toggleModuleHidden(DEFAULT_SIDEBAR_PREFS, "actions");
  assert.deepEqual(visibleWorkspaceModules(shownActions), ["all", "prs", "actions"]);
  assert.deepEqual(moreWorkspaceModules(shownActions), ["releases", "documents"]);

  const hiddenPrs = toggleModuleHidden(shownActions, "prs");
  assert.deepEqual(visibleWorkspaceModules(hiddenPrs), ["all", "actions"]);
  assert.deepEqual(moreWorkspaceModules(hiddenPrs), ["prs", "releases", "documents"]);
});

test("workspace, More and project expand/collapse toggles return immutable updates", () => {
  const collapsed = toggleWorkspaceCollapsed(DEFAULT_SIDEBAR_PREFS);
  assert.equal(collapsed.workspace_collapsed, true);
  assert.equal(DEFAULT_SIDEBAR_PREFS.workspace_collapsed, false);

  const more = toggleMoreExpanded(collapsed);
  assert.equal(more.more_expanded, true);

  assert.equal(isProjectExpanded(more, "pp_1"), true);
  const pCollapsed = toggleProjectExpanded(more, "pp_1");
  assert.equal(isProjectExpanded(pCollapsed, "pp_1"), false);
  const pExpanded = expandProject(pCollapsed, "pp_1");
  assert.equal(isProjectExpanded(pExpanded, "pp_1"), true);
  // Expanding an already expanded project returns the same reference.
  assert.equal(expandProject(pExpanded, "pp_1"), pExpanded);
});
