import assert from "node:assert/strict";
import test from "node:test";
import {
  EMPTY_VIEW_FILTERS,
  filtersFromView,
  groupViewsByScope,
  hasActiveFilters,
  layoutOf,
  pinnedGlobalViews,
  pinnedViewsForProject,
  summarizeView,
  viewDiffers,
  viewFiltersFromList,
  viewOfLayout,
  viewScope,
  withoutSavedView,
  withSavedView,
  withSavedViewPinned,
  type SavedView,
} from "./saved-views.ts";
import { NO_FILTERS, NO_PRIORITY } from "./issue-list.ts";
import type { PardProject } from "./project-sources.ts";

const PROJECTS: PardProject[] = [
  { id: "pp_api", name: "Backend", icon: "Rocket", color: null, sources: [{ repo: "acme/api", label: null }] },
  { id: "pp_web", name: "Web", icon: "Globe", color: null, sources: [{ repo: "acme/web", label: null }] },
];

const VIEW_A: SavedView = {
  id: "sv_1",
  name: "Urgent bugs",
  icon: "layers",
  color: null,
  project_id: "pp_api",
  pinned: true,
  layout: "Board",
  filters: { ...EMPTY_VIEW_FILTERS, label: "bug", priority: "P0", status: "In progress" },
};

const VIEW_B: SavedView = {
  id: "sv_2",
  name: "Backlog triage",
  icon: "layers",
  color: null,
  project_id: "pp_api",
  pinned: false,
  layout: "List",
  filters: { ...EMPTY_VIEW_FILTERS, priority: NO_PRIORITY },
};

const VIEW_GLOBAL: SavedView = {
  id: "sv_3",
  name: "My release",
  icon: "layers",
  color: null,
  project_id: null,
  pinned: true,
  layout: "List",
  filters: { ...EMPTY_VIEW_FILTERS, milestone: "v1.0" },
};

test("pinned views partition by project and global without mixing", () => {
  const all = [VIEW_A, VIEW_B, VIEW_GLOBAL];
  assert.deepEqual(
    pinnedViewsForProject(all, "pp_api").map((v) => v.id),
    ["sv_1"],
  );
  assert.deepEqual(
    pinnedViewsForProject(all, "pp_web").map((v) => v.id),
    [],
  );
  assert.deepEqual(
    pinnedGlobalViews(all).map((v) => v.id),
    ["sv_3"],
  );
});

test("groupViewsByScope orders by project order and puts global views last", () => {
  const groups = groupViewsByScope([VIEW_GLOBAL, VIEW_B, VIEW_A], PROJECTS);
  assert.deepEqual(
    groups.map((g) => [g.id, g.views.map((v) => v.id)]),
    [
      ["project:pp_api", ["sv_2", "sv_1"]],
      ["all", ["sv_3"]],
    ],
  );
});

test("filters round-trip and detect diffs cleanly", () => {
  const listFilters = filtersFromView(VIEW_A);
  assert.equal(hasActiveFilters(NO_FILTERS), false);
  assert.equal(hasActiveFilters(listFilters), true);
  assert.equal(viewDiffers(VIEW_A, listFilters, "board"), false);
  assert.equal(viewDiffers(VIEW_A, listFilters, "list"), true);
  assert.equal(viewDiffers(VIEW_A, listFilters, "timeline"), true);
  assert.equal(viewDiffers(VIEW_A, { ...listFilters, label: "docs" }, "board"), true);
  assert.equal(viewDiffers({ ...VIEW_A, layout: "Split" }, listFilters, "split"), false);
  assert.deepEqual(viewFiltersFromList(listFilters), VIEW_A.filters);
});

test("each of the four ways to look at issues is a layout a view keeps, and back", () => {
  for (const view of ["list", "board", "timeline", "split"] as const) {
    assert.equal(viewOfLayout(layoutOf(view)), view);
  }
  assert.equal(layoutOf("timeline"), "Timeline");
});

test("summarizeView produces concise readable filter parts", () => {
  assert.deepEqual(summarizeView({ layout: "Timeline", filters: EMPTY_VIEW_FILTERS }), ["Timeline"]);
  assert.deepEqual(summarizeView(VIEW_A), ["Board", "Status: In progress", "Priority: P0", "Label: bug"]);
  assert.deepEqual(summarizeView(VIEW_B), ["No priority"]);
  assert.deepEqual(summarizeView({ layout: "List", filters: EMPTY_VIEW_FILTERS }), ["All issues"]);
});

test("viewScope falls back to All issues if a view's project is gone", () => {
  assert.deepEqual(viewScope(VIEW_A, PROJECTS), { kind: "project", id: "pp_api" });
  assert.deepEqual(viewScope({ project_id: "pp_gone" }, PROJECTS), { kind: "all" });
  assert.deepEqual(viewScope(VIEW_GLOBAL, PROJECTS), { kind: "all" });
});

test("optimistic view helpers update, pin and remove immutably", () => {
  const added = withSavedView([VIEW_A], VIEW_B);
  assert.equal(added.length, 2);
  const pinned = withSavedViewPinned(added, "sv_2", true);
  assert.equal(pinned[1]?.pinned, true);
  assert.equal(added[1]?.pinned, false);
  const removed = withoutSavedView(pinned, "sv_1");
  assert.deepEqual(
    removed.map((v) => v.id),
    ["sv_2"],
  );
});
