// The sources picker's list, apart from React: what the search shows and what Save sends.

import type { AvailableView, SourcesView } from "../ipc/bindings.ts";

/** One row of the picker. `key` is unique across both sections. */
export interface SourceItem {
  key: string;
  kind: "repo" | "project";
  /** The value kept in `SourcesView`: `owner/name` for a repository, the node id for a Project. */
  value: string;
  label: string;
  /** Shown quietly next to the label: owner, private, archived, closed. */
  notes: string[];
}

export function repoKey(fullName: string): string {
  return `repo:${fullName}`;
}

export function projectKey(id: string): string {
  return `project:${id}`;
}

/** Every row, repositories first, in the order the engine gave them. */
export function sourceItems(available: AvailableView): SourceItem[] {
  const repos = available.repos.map((r): SourceItem => ({
    key: repoKey(r.full_name),
    kind: "repo",
    value: r.full_name,
    label: r.full_name,
    notes: [...(r.private ? ["private"] : []), ...(r.archived ? ["archived"] : [])],
  }));
  const projects = available.projects.map((p): SourceItem => ({
    key: projectKey(p.id),
    kind: "project",
    value: p.id,
    label: p.title,
    notes: [p.owner, ...(p.closed ? ["closed"] : [])],
  }));
  return [...repos, ...projects];
}

/** The rows whose label or owner contains every word of `query`, ignoring case. */
export function filterItems(items: SourceItem[], query: string): SourceItem[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return items;
  return items.filter((item) => {
    const text = [item.label, ...item.notes].join(" ").toLowerCase();
    return words.every((w) => text.includes(w));
  });
}

/** The keys already chosen, so they start checked. */
export function chosenKeys(sources: SourcesView): Set<string> {
  return new Set([...sources.repos.map(repoKey), ...sources.projects.map(projectKey)]);
}

/**
 * What Save sends. A chosen source the engine no longer offers (access lost, list cut at 1,000)
 * stays chosen: the picker only removes what the user unchecks.
 */
export function toSourcesView(chosen: ReadonlySet<string>): SourcesView {
  const repos: string[] = [];
  const projects: string[] = [];
  for (const key of chosen) {
    if (key.startsWith("repo:")) repos.push(key.slice("repo:".length));
    else if (key.startsWith("project:")) projects.push(key.slice("project:".length));
  }
  return { repos, projects };
}

export function isEmpty(sources: SourcesView): boolean {
  return sources.repos.length === 0 && sources.projects.length === 0;
}
