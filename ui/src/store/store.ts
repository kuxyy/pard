import type { Entity, IssueView, ProjectItemView_Serialize, SnapshotView_Serialize } from "../ipc/bindings.ts";

export type ProjectItem = ProjectItemView_Serialize;
export type Snapshot = SnapshotView_Serialize;

/**
 * The workspace entities in memory (ADR-0006): loaded once from the engine's `snapshot`, then
 * patched with what `fetch` returns for each `changed { entity, ids }`. Never changed in place:
 * every patch returns a new store, so React sees the change. Screens read it only through the
 * selectors below.
 */
export interface Store {
  /** By `node_id`, in the order the engine gave them (repository, then number). */
  readonly issues: ReadonlyMap<string, IssueView>;
  /** By `node_id`. */
  readonly items: ReadonlyMap<string, ProjectItem>;
}

export const EMPTY_STORE: Store = { issues: new Map(), items: new Map() };

/** A store with exactly what the snapshot holds. */
export function loadStore(snapshot: Snapshot): Store {
  return {
    issues: new Map(snapshot.issues.map((i) => [i.node_id, i])),
    items: new Map(snapshot.project_items.map((p) => [p.node_id, p])),
  };
}

/**
 * Applies the answer of `fetch(entity, ids)`: every id the answer holds is inserted or replaced,
 * and every id it left out is dropped (the engine leaves out what is no longer in the chosen
 * sources). `Issues` and `Links` name issues; `ProjectItems` names Project items.
 */
export function applyFetched(store: Store, entity: Entity, ids: readonly string[], fetched: Snapshot): Store {
  if (entity === "ProjectItems") {
    return { ...store, items: patch(store.items, ids, fetched.project_items) };
  }
  return { ...store, issues: patch(store.issues, ids, fetched.issues) };
}

function patch<T extends { node_id: string }>(
  current: ReadonlyMap<string, T>,
  ids: readonly string[],
  found: readonly T[],
): ReadonlyMap<string, T> {
  const next = new Map(current);
  const kept = new Set<string>();
  for (const entity of found) {
    next.set(entity.node_id, entity);
    kept.add(entity.node_id);
  }
  for (const id of ids) {
    if (!kept.has(id)) next.delete(id);
  }
  return next;
}

/** Every issue, in repository and number order for what the snapshot loaded; new ones at the end. */
export function allIssues(store: Store): IssueView[] {
  return [...store.issues.values()];
}

/** An issue by `node_id`, the id events carry. */
export function issueById(store: Store, nodeId: string): IssueView | undefined {
  return store.issues.get(nodeId);
}

/** How people name an issue: `owner/name#12`. */
export function issueKey(issue: Pick<IssueView, "repo" | "number">): string {
  return `${issue.repo}#${issue.number}`;
}

/** An issue by its key, `owner/name#12`. */
export function issueByKey(store: Store, key: string): IssueView | undefined {
  return index(byKey, store.issues, (issues) => new Map([...issues.values()].map((i) => [issueKey(i), i]))).get(key);
}

/** The issue's items, one per chosen Project it is in, with Status, Priority and the rest. */
export function itemsOfIssue(store: Store, nodeId: string): readonly ProjectItem[] {
  return index(byIssue, store.items, groupByIssue).get(nodeId) ?? [];
}

// Indexes are built on first use and kept while the map they index is the same object: a patch
// makes a new map, so they never go stale.
const byKey = new WeakMap<ReadonlyMap<string, IssueView>, Map<string, IssueView>>();
const byIssue = new WeakMap<ReadonlyMap<string, ProjectItem>, Map<string, ProjectItem[]>>();

function index<K extends object, V>(cache: WeakMap<K, V>, source: K, build: (source: K) => V): V {
  let built = cache.get(source);
  if (built === undefined) {
    built = build(source);
    cache.set(source, built);
  }
  return built;
}

function groupByIssue(items: ReadonlyMap<string, ProjectItem>): Map<string, ProjectItem[]> {
  const groups = new Map<string, ProjectItem[]>();
  for (const item of items.values()) {
    if (item.content_id === null) continue;
    const group = groups.get(item.content_id);
    if (group) group.push(item);
    else groups.set(item.content_id, [item]);
  }
  return groups;
}
