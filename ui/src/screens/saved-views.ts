// Pure logic for saved views: mapping between saved view filters and list Filters, matching
// issue counts, summaries for the Views screen, and optimistic store updates.

import { filterIssues, listIssues, NO_FILTERS, NO_MILESTONE, NO_PRIORITY, type Filters } from "./issue-list.ts";
import { ALL_ISSUES, scopeIssues, type Scope } from "./scope.ts";
import type { PardProject } from "./project-sources.ts";
import type { Store } from "../store/store.ts";

export type ViewLayout = "List" | "Board" | "Timeline" | "Split";

/** The ways to look at issues (`ViewSwitcher`), as a view keeps them. */
export type LayoutView = "list" | "board" | "timeline" | "split";

const LAYOUTS: Readonly<Record<LayoutView, ViewLayout>> = {
  list: "List",
  board: "Board",
  timeline: "Timeline",
  split: "Split",
};

/** The layout a view keeps for the way issues are looked at now. */
export function layoutOf(view: LayoutView): ViewLayout {
  return LAYOUTS[view];
}

/** The way a view opens its issues. */
export function viewOfLayout(layout: ViewLayout): LayoutView {
  return layout === "Board" ? "board" : layout === "Timeline" ? "timeline" : layout === "Split" ? "split" : "list";
}

export interface ViewFilters {
  text: string;
  status: string | null;
  label: string | null;
  priority: string | null;
  milestone: string | null;
  repo: string | null;
}

export interface SavedView {
  id: string;
  name: string;
  /** A Keyline icon name (`layers` when the view has none of its own). */
  icon: string;
  /** A hue name, or `null` for none. */
  color: string | null;
  project_id: string | null;
  pinned: boolean;
  layout: ViewLayout;
  filters: ViewFilters;
}

export const EMPTY_VIEW_FILTERS: ViewFilters = {
  text: "",
  status: null,
  label: null,
  priority: null,
  milestone: null,
  repo: null,
};

export const VIEW_NAME_MAX = 80;

/** Converts a saved view's filters into the issue list's `Filters`. */
export function filtersFromView(view: Pick<SavedView, "filters">): Filters {
  return {
    text: view.filters.text,
    status: view.filters.status,
    label: view.filters.label,
    priority: view.filters.priority,
    milestone: view.filters.milestone,
    repo: view.filters.repo,
  };
}

/** Converts the issue list's `Filters` into the persisted `ViewFilters` shape. */
export function viewFiltersFromList(filters: Filters): ViewFilters {
  return {
    text: filters.text.trim(),
    status: filters.status ?? null,
    label: filters.label,
    priority: filters.priority,
    milestone: filters.milestone,
    repo: filters.repo,
  };
}

/** The Scope a saved view opens in: its project if it still exists, else All issues. */
export function viewScope(view: Pick<SavedView, "project_id">, projects: readonly { id: string }[]): Scope {
  if (view.project_id !== null && projects.some((p) => p.id === view.project_id)) {
    return { kind: "project", id: view.project_id };
  }
  return ALL_ISSUES;
}

/** Whether any filter field is active. */
export function hasActiveFilters(filters: Filters): boolean {
  return (
    filters.text.trim() !== "" ||
    (filters.status ?? null) !== null ||
    filters.label !== null ||
    filters.priority !== null ||
    filters.milestone !== null ||
    filters.repo !== null
  );
}

/** Whether the current list filters or layout differ from an open saved view. */
export function viewDiffers(view: SavedView, filters: Filters, current: LayoutView): boolean {
  if (view.layout !== layoutOf(current)) return true;
  const f = viewFiltersFromList(filters);
  return (
    f.text !== view.filters.text.trim() ||
    f.status !== view.filters.status ||
    f.label !== view.filters.label ||
    f.priority !== view.filters.priority ||
    f.milestone !== view.filters.milestone ||
    f.repo !== view.filters.repo
  );
}

/** Pinned views belonging to one project, in their saved order. */
export function pinnedViewsForProject(views: readonly SavedView[], projectId: string): SavedView[] {
  return views.filter((v) => v.pinned && v.project_id === projectId);
}

/** Pinned global views (All issues), in their saved order. */
export function pinnedGlobalViews(views: readonly SavedView[]): SavedView[] {
  return views.filter((v) => v.pinned && v.project_id === null);
}

/** How many issues currently match a saved view's scope and filters. */
export function viewMatchCount(
  view: Pick<SavedView, "project_id" | "filters">,
  store: Store,
  projects: readonly PardProject[],
  repos: readonly string[],
): number {
  const scope = viewScope(view, projects);
  const all = listIssues(store);
  const allowed = new Set(scopeIssues([...store.issues.values()], scope, projects, repos).map((i) => i.node_id));
  const inScope = all.filter((item) => allowed.has(item.issue.node_id));
  return filterIssues(inScope, filtersFromView(view)).length;
}

/** Short human-readable summary parts of a saved view's filters and layout. */
export function summarizeView(view: Pick<SavedView, "layout" | "filters">): string[] {
  const parts: string[] = [];
  if (view.layout !== "List") parts.push(view.layout);
  if (view.filters.status !== null) parts.push(`Status: ${view.filters.status}`);
  if (view.filters.priority !== null) {
    parts.push(view.filters.priority === NO_PRIORITY ? "No priority" : `Priority: ${view.filters.priority}`);
  }
  if (view.filters.label !== null) parts.push(`Label: ${view.filters.label}`);
  if (view.filters.milestone !== null) {
    parts.push(view.filters.milestone === NO_MILESTONE ? "No milestone" : `Milestone: ${view.filters.milestone}`);
  }
  if (view.filters.repo !== null) parts.push(`Repo: ${view.filters.repo}`);
  if (view.filters.text.trim() !== "") parts.push(`Title: "${view.filters.text.trim()}"`);
  if (parts.length === 0) parts.push("All issues");
  return parts;
}

/** Groups saved views for the Views screen: one group per project with views, then All issues. */
export interface ViewGroup {
  id: string;
  label: string;
  project: PardProject | null;
  views: SavedView[];
}

export function groupViewsByScope(
  views: readonly SavedView[],
  projects: readonly PardProject[],
): ViewGroup[] {
  const groups: ViewGroup[] = [];
  for (const project of projects) {
    const owned = views.filter((v) => v.project_id === project.id);
    if (owned.length > 0) {
      groups.push({ id: `project:${project.id}`, label: project.name, project, views: owned });
    }
  }
  const projectIds = new Set(projects.map((p) => p.id));
  const global = views.filter((v) => v.project_id === null || !projectIds.has(v.project_id));
  if (global.length > 0) {
    groups.push({ id: "all", label: "All issues", project: null, views: global });
  }
  return groups;
}

/** Optimistic store helpers. */
export function withSavedView(views: readonly SavedView[], saved: SavedView): SavedView[] {
  return views.some((v) => v.id === saved.id)
    ? views.map((v) => (v.id === saved.id ? saved : v))
    : [...views, saved];
}

export function withSavedViewPinned(views: readonly SavedView[], id: string, pinned: boolean): SavedView[] {
  return views.map((v) => (v.id === id ? { ...v, pinned } : v));
}

export function withoutSavedView(views: readonly SavedView[], id: string): SavedView[] {
  return views.filter((v) => v.id !== id);
}

/** Stable sidebar entry id for a saved view. */
export function viewEntryKey(id: string): `view:${string}` {
  return `view:${id}`;
}

/** Empty default filters when clearing a view. */
export function defaultListFilters(): Filters {
  return { ...NO_FILTERS };
}
