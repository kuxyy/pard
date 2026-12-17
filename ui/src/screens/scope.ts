import type { Issue } from "../store/store.ts";
import { inSource, isUnfiled, projectIssues, unfiledIssues, type PardProject } from "./project-sources.ts";

// The scope of navigation (ADR-0013 decision 5): every issue, one pard project's, or the ones no
// project holds. Pure; matching an issue to a project is project-sources.ts's.

export type Scope = { kind: "all" } | { kind: "project"; id: string } | { kind: "unfiled" };

export const ALL_ISSUES: Scope = { kind: "all" };
export const UNFILED: Scope = { kind: "unfiled" };
export const ALL_ISSUES_TITLE = "All issues";
export const UNFILED_TITLE = "Not in a project";

/** A stable text for a scope, for React keys and comparisons. */
export function scopeKey(scope: Scope): string {
  return scope.kind === "project" ? `project:${scope.id}` : scope.kind;
}

/**
 * The scope on screen: the one picked while it still exists, else the first project, else All
 * issues. A deleted project falls back to All issues, never to a neighbour; Not in a project
 * exists while some project does.
 */
export function openScope(picked: Scope | null, projects: readonly { id: string }[]): Scope {
  if (picked === null) {
    const first = projects[0];
    return first === undefined ? ALL_ISSUES : { kind: "project", id: first.id };
  }
  if (picked.kind === "project") return projects.some((p) => p.id === picked.id) ? picked : ALL_ISSUES;
  if (picked.kind === "unfiled") return projects.length > 0 ? picked : ALL_ISSUES;
  return picked;
}

/** What the title row and the palette call a scope. */
export function scopeTitle(scope: Scope, projects: readonly PardProject[]): string {
  if (scope.kind === "unfiled") return UNFILED_TITLE;
  if (scope.kind === "project") return projects.find((p) => p.id === scope.id)?.name ?? ALL_ISSUES_TITLE;
  return ALL_ISSUES_TITLE;
}

/** The issues a scope lists, in the order given. */
export function scopeIssues(
  issues: readonly Issue[],
  scope: Scope,
  projects: readonly PardProject[],
  repos: readonly string[],
): Issue[] {
  if (scope.kind === "unfiled") return unfiledIssues(issues, projects, repos);
  const project = scope.kind === "project" ? projects.find((p) => p.id === scope.id) : undefined;
  return project === undefined ? [...issues] : projectIssues(issues, project);
}

/** The repositories a scope draws from: a project's sources, else every chosen repository. */
export function scopeRepos(scope: Scope, projects: readonly PardProject[], repos: readonly string[]): string[] {
  const project = scope.kind === "project" ? projects.find((p) => p.id === scope.id) : undefined;
  if (project === undefined) return [...repos];
  return [...new Set(project.sources.map((source) => source.repo))];
}

/**
 * The scope to open `issue` in, from outside the list (Inbox, a pull request, a link): the open
 * one when it holds the issue, else the first project that does, else Not in a project, else All
 * issues.
 */
export function scopeFor(
  scope: Scope,
  projects: readonly PardProject[],
  repos: readonly string[],
  issue: Pick<Issue, "node_id" | "repo" | "labels">,
): Scope {
  const holds = (project: PardProject) => project.sources.some((source) => inSource(issue, source));
  if (scope.kind === "all") return scope;
  if (scope.kind === "project") {
    const open = projects.find((p) => p.id === scope.id);
    if (open !== undefined && holds(open)) return scope;
  }
  const home = projects.find(holds);
  if (home !== undefined) return { kind: "project", id: home.id };

  return isUnfiled(issue, projects, repos) ? UNFILED : ALL_ISSUES;
}

/** What the list says when the scope holds no issue. */
export function emptyScopeText(scope: Scope): string {
  if (scope.kind === "all") return "The chosen repositories have no issues yet.";
  return scope.kind === "unfiled" ? "Every issue is in a project." : "No issue in this project yet.";
}
