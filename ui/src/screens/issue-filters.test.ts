import assert from "node:assert/strict";
import test from "node:test";
import { activeFilterCount, fieldName, filterChips, NO_MENU_FILTERS } from "./issue-filters.ts";
import { NO_FILTERS, NO_MILESTONE, NO_PRIORITY, type Filters } from "./issue-list.ts";

test("no filter on shows no chip, and the title text is never one", () => {
  assert.deepEqual(filterChips(NO_FILTERS), []);
  assert.deepEqual(filterChips({ ...NO_FILTERS, text: "crash" }), []);
  assert.equal(activeFilterCount({ ...NO_FILTERS, text: "crash" }), 0);
});

test("each filter on is one chip, in the menu's order, saying what it keeps", () => {
  const filters = {
    ...NO_FILTERS,
    repo: "acme/api",
    milestone: "v1.0",
    label: "bug",
    priority: "P0",
    status: "In progress",
  };
  assert.deepEqual(filterChips(filters), [
    { field: "status", text: "Status: In progress" },
    { field: "label", text: "Label: bug" },
    { field: "priority", text: "Priority: P0" },
    { field: "milestone", text: "Milestone: v1.0" },
    { field: "repo", text: "Repository: acme/api" },
  ]);
  assert.equal(activeFilterCount(filters), 5);
  assert.deepEqual(filterChips({ ...filters, ...NO_MENU_FILTERS }), []);
});

test("no priority and no milestone read as such, and an old status-less filter counts nothing", () => {
  assert.deepEqual(filterChips({ ...NO_FILTERS, priority: NO_PRIORITY, milestone: NO_MILESTONE }), [
    { field: "priority", text: "No priority" },
    { field: "milestone", text: "No milestone" },
  ]);
  const withoutStatus: Filters = { text: "", label: "bug", priority: null, milestone: null, repo: null };
  assert.equal(activeFilterCount(withoutStatus), 1);
});

test("the repository field is named as people say it", () => {
  assert.equal(fieldName("repo"), "repository");
  assert.equal(fieldName("label"), "label");
});
