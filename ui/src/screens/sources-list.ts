// The sources picker's list, apart from React: what the search shows, how the repositories are
// grouped and what Save sends. Only repositories are chosen here (ADR-0012 decision 6).

import type { AvailableView, SourcesView } from "../ipc/bindings.ts";
import type { PardProject } from "./project-sources.ts";

/** One row of the picker: a repository. */
export interface SourceItem {
  key: string;
  /** `owner/name`, the value kept in `SourcesView`. */
  value: string;
  label: string;
  /** Shown quietly next to the name: private, archived, not available, the projects holding it. */
  notes: string[];
}

export function repoKey(fullName: string): string {
  return `repo:${fullName}`;
}

/** The owner of `owner/name`. */
export function ownerOf(fullName: string): string {
  const slash = fullName.indexOf("/");
  return slash < 0 ? fullName : fullName.slice(0, slash);
}

/** The name of `owner/name`, without its owner. */
export function nameOf(fullName: string): string {
  return fullName.slice(fullName.indexOf("/") + 1);
}

/**
 * Every repository, in the order the engine gave them. A chosen one the engine no longer offers is
 * listed last, noted "not available", so it can be unchecked. One that pard projects hold says so:
 * "In Backend, Web".
 */
export function sourceItems(
  available: AvailableView,
  initial?: SourcesView,
  projects: readonly PardProject[] = [],
): SourceItem[] {
  const heldBy = (repo: string): string[] => {
    const names = projects
      .filter((project) => project.sources.some((source) => source.repo.toLowerCase() === repo.toLowerCase()))
      .map((project) => project.name);
    return names.length === 0 ? [] : [`In ${names.join(", ")}`];
  };
  const offered = available.repos.map((r): SourceItem => ({
    key: repoKey(r.full_name),
    value: r.full_name,
    label: r.full_name,
    notes: [...(r.private ? ["private"] : []), ...(r.archived ? ["archived"] : []), ...heldBy(r.full_name)],
  }));
  const gone = (initial?.repos ?? [])
    .filter((name) => !available.repos.some((r) => r.full_name === name))
    .map((name): SourceItem => ({
      key: repoKey(name),
      value: name,
      label: name,
      notes: ["not available", ...heldBy(name)],
    }));
  return [...offered, ...gone];
}

/** A group of rows under their owner's name. */
export interface OwnerGroup {
  owner: string;
  items: SourceItem[];
}

/**
 * The rows grouped by owner: the viewer's own first, then the organizations by name. Inside a
 * group the rows keep their order. The keys walk the groups in this order.
 */
export function groupByOwner(items: readonly SourceItem[], viewer: string | null): OwnerGroup[] {
  const groups = new Map<string, SourceItem[]>();
  for (const item of items) {
    const owner = ownerOf(item.value);
    groups.set(owner, [...(groups.get(owner) ?? []), item]);
  }
  const isViewer = (owner: string) => viewer !== null && owner.toLowerCase() === viewer.toLowerCase();
  return [...groups]
    .map(([owner, rows]) => ({ owner, items: rows }))
    .sort((a, b) => Number(isViewer(b.owner)) - Number(isViewer(a.owner)) || a.owner.localeCompare(b.owner));
}

/** The rows whose name, owner or notes contain every word of `query`, ignoring case. */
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
  return new Set(sources.repos.map(repoKey));
}

/**
 * What Save sends. The GitHub Projects the sources already have stay as they are, unseen: the
 * engine still reads them until they are removed. A chosen repository the engine no longer offers
 * stays chosen: the picker only removes what the user unchecks.
 */
export function toSourcesView(chosen: ReadonlySet<string>, kept: SourcesView["projects"] = []): SourcesView {
  const repos = [...chosen].filter((key) => key.startsWith("repo:")).map((key) => key.slice("repo:".length));
  return { repos, projects: [...kept] };
}

/** Nothing to sync yet: no repository chosen. */
export function isEmpty(sources: SourcesView): boolean {
  return sources.repos.length === 0;
}
