import { projectById, type Issue, type Store } from "../store/store.ts";
import { listIssues, type ListIssue } from "./issue-list.ts";

// The scope of navigation (ADR-0011 decision 9): every chosen Project, or one of them. Pure.

export type Scope = { kind: "all" } | { kind: "project"; id: string };

export const ALL_ISSUES: Scope = { kind: "all" };
export const ALL_ISSUES_TITLE = "All issues";

/** A stable text for a scope, for React keys and comparisons. */
export function scopeKey(scope: Scope): string {
  return scope.kind === "all" ? "all" : `project:${scope.id}`;
}

/**
 * The scope on screen: the one picked while its Project is still chosen, else the first chosen
 * Project, else All issues.
 */
export function openScope(picked: Scope | null, projects: readonly { id: string }[]): Scope {
  if (picked !== null && (picked.kind === "all" || projects.some((p) => p.id === picked.id))) return picked;
  const first = projects[0];
  return first === undefined ? ALL_ISSUES : { kind: "project", id: first.id };
}

/** What the sidebar and the palette call a chosen Project. */
export function projectName(store: Store, project: { id: string; title: string }): string {
  return project.title || projectById(store, project.id)?.title || "Untitled Project";
}

/**
 * The store as a Project sees it: only that Project's items, so status, priority, cycle and every
 * edit act on its workflow. The issues all stay: the detail names linked ones outside the scope.
 */
export function workflowStore(store: Store, scope: Scope): Store {
  if (scope.kind === "all") return store;
  const items = new Map([...store.items].filter(([, item]) => item.project_id === scope.id));
  return { ...store, items, workflowProject: scope.id };
}

/**
 * The issues to list from a store, with each one's status, priority and cycle. From a
 * `workflowStore`: the Project's items and every issue, open or closed, of its linked
 * repositories; nothing else.
 */
export function scopedIssues(store: Store, projectOrder: readonly string[]): ListIssue[] {
  const all = listIssues(store, projectOrder);
  if (store.workflowProject === undefined) return all;
  const linked = new Set(projectById(store, store.workflowProject)?.repositories);
  return all.filter((i) => i.projectId !== null || linked.has(i.issue.repo));
}

/** Whether a Project shows `issue`: it holds an item of it, or links its repository. */
export function showsIn(store: Store, projectId: string, issue: Pick<Issue, "node_id" | "repo">): boolean {
  if (projectById(store, projectId)?.repositories.includes(issue.repo)) return true;
  for (const item of store.items.values()) {
    if (item.project_id === projectId && item.content_id === issue.node_id) return true;
  }
  return false;
}

/**
 * The scope to open `issue` in, from outside the list (Inbox, a pull request, a link): the current
 * one when it shows it, else the first chosen Project that does, else All issues.
 */
export function scopeFor(
  store: Store,
  scope: Scope,
  projects: readonly { id: string }[],
  issue: Pick<Issue, "node_id" | "repo">,
): Scope {
  if (scope.kind === "all" || showsIn(store, scope.id, issue)) return scope;
  const home = projects.find((p) => showsIn(store, p.id, issue));
  return home === undefined ? ALL_ISSUES : { kind: "project", id: home.id };
}
