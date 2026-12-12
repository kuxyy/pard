import type {
  CommentView_Serialize,
  Entity,
  IssueView_Serialize,
  ProjectItemView_Serialize,
  ProjectView_Serialize,
  PullRequestSummaryView_Serialize,
  SnapshotView_Serialize,
} from "../ipc/bindings.ts";

/** An issue, as the engine sends it. */
export type Issue = IssueView_Serialize;
export type ProjectItem = ProjectItemView_Serialize;
/** A chosen Project: its fields, the mapping of status, priority and cycle, and their options. */
export type Project = ProjectView_Serialize;
export type Snapshot = SnapshotView_Serialize;
/** A comment on an issue; its issue is `repo` and `issue_number`. */
export type Comment = CommentView_Serialize;
/** A pull request summary: open ones carry their group; closed and merged ones stay by id. */
export type PullRequest = PullRequestSummaryView_Serialize;

/**
 * The workspace entities in memory (ADR-0006): loaded once from the engine's `snapshot`, then
 * patched with what `fetch` returns for each `changed { entity, ids }`. Never changed in place:
 * every patch returns a new store, so React sees the change. Screens read it only through the
 * selectors below.
 */
export interface Store {
  /** By `node_id`, in the order the engine gave them (repository, then number). */
  readonly issues: ReadonlyMap<string, Issue>;
  /** By `node_id`. */
  readonly items: ReadonlyMap<string, ProjectItem>;
  /** By `id`, in source order. */
  readonly projects: ReadonlyMap<string, Project>;
  /** By `node_id`; read them by issue with `commentsOfIssue`. */
  readonly comments: ReadonlyMap<string, Comment>;
  /** By `node_id`, most recently updated first for what the snapshot loaded. */
  readonly pullRequests: ReadonlyMap<string, PullRequest>;
}

export const EMPTY_STORE: Store = {
  issues: new Map(),
  items: new Map(),
  projects: new Map(),
  comments: new Map(),
  pullRequests: new Map(),
};

/** A store with exactly what the snapshot holds. */
export function loadStore(snapshot: Snapshot): Store {
  return {
    issues: new Map(snapshot.issues.map((i) => [i.node_id, i])),
    items: new Map(snapshot.project_items.map((p) => [p.node_id, p])),
    projects: new Map(snapshot.projects.map((p) => [p.id, p])),
    comments: new Map(snapshot.comments.map((c) => [c.node_id, c])),
    pullRequests: new Map(snapshot.pull_requests.map((p) => [p.node_id, p])),
  };
}

/**
 * Applies the answer of `fetch(entity, ids)`: every id the answer holds is inserted or replaced,
 * and every id it left out is dropped (the engine leaves out what is no longer in the chosen
 * sources). `Issues` and `Links` name issues; `ProjectItems` names Project items; `Projects`
 * names Projects, by `id`; `Comments` names comments.
 */
export function applyFetched(store: Store, entity: Entity, ids: readonly string[], fetched: Snapshot): Store {
  switch (entity) {
    case "ProjectItems":
      return { ...store, items: patch(store.items, ids, fetched.project_items, (p) => p.node_id) };
    case "Projects":
      return { ...store, projects: patch(store.projects, ids, fetched.projects, (p) => p.id) };
    case "Issues":
    case "Links":
      return { ...store, issues: patch(store.issues, ids, fetched.issues, (i) => i.node_id) };
    case "Comments":
      return { ...store, comments: patch(store.comments, ids, fetched.comments, (c) => c.node_id) };
    case "PullRequests":
      return {
        ...store,
        pullRequests: patch(store.pullRequests, ids, fetched.pull_requests, (p) => p.node_id),
      };
  }
}

function patch<T>(
  current: ReadonlyMap<string, T>,
  ids: readonly string[],
  found: readonly T[],
  keyOf: (entity: T) => string,
): ReadonlyMap<string, T> {
  const next = new Map(current);
  const kept = new Set<string>();
  for (const entity of found) {
    next.set(keyOf(entity), entity);
    kept.add(keyOf(entity));
  }
  for (const id of ids) {
    if (!kept.has(id)) next.delete(id);
  }
  return next;
}

/** Every issue, in repository and number order for what the snapshot loaded; new ones at the end. */
export function allIssues(store: Store): Issue[] {
  return [...store.issues.values()];
}

/** How people name a pull request: `owner/name#12`. */
export function prKey(pr: Pick<PullRequest, "repo" | "number">): string {
  return `${pr.repo}#${pr.number}`;
}

/** A pull request by its key, `owner/name#12`. */
export function prByKey(store: Store, key: string): PullRequest | undefined {
  return index(byPrKey, store.pullRequests, (prs) => new Map([...prs.values()].map((p) => [prKey(p), p]))).get(key);
}

/**
 * The pull requests that close the issue `nodeId` (`Closes #12` and the like), each as its
 * current summary: open first, then by number.
 */
export function pullRequestsOfIssue(store: Store, nodeId: string): readonly PullRequest[] {
  return index(byClosedIssue, store.pullRequests, groupByClosedIssue).get(nodeId) ?? [];
}

/** Every chosen Project, in source order for what the snapshot loaded; new ones at the end. */
export function allProjects(store: Store): Project[] {
  return [...store.projects.values()];
}

/** A Project by `id`; `undefined` until the engine sent it. */
export function projectById(store: Store, id: string): Project | undefined {
  return store.projects.get(id);
}

/** An issue by `node_id`, the id events carry. */
export function issueById(store: Store, nodeId: string): Issue | undefined {
  return store.issues.get(nodeId);
}

/** How people name an issue: `owner/name#12`; `owner/name#new-…` until GitHub gives it a number. */
export function issueKey(issue: Pick<Issue, "repo" | "number" | "node_id">): string {
  return issue.number === 0 ? `${issue.repo}#${issue.node_id}` : `${issue.repo}#${issue.number}`;
}

/** The prefix of the `node_id` the UI gives an issue it creates, until GitHub answers. */
export const NEW_ISSUE_PREFIX = "new-";

/** Whether the issue was created in pard and GitHub has not given it its number yet. */
export function isNew(issue: Pick<Issue, "node_id">): boolean {
  return issue.node_id.startsWith(NEW_ISSUE_PREFIX);
}

/**
 * Where a key the UI holds (the open issue, the focused row) points now: itself while the store
 * has it; for a new issue GitHub confirmed (`renamed`: temporary id → GitHub's `node_id`), its
 * new key once the store has it, and itself until then; `undefined` when the issue is gone.
 */
export function followKey(store: Store, key: string, renamed: ReadonlyMap<string, string>): string | undefined {
  if (issueByKey(store, key) !== undefined) return key;
  const temporary = key.slice(key.indexOf("#") + 1);
  if (!temporary.startsWith(NEW_ISSUE_PREFIX)) return undefined;
  const nodeId = renamed.get(temporary);
  if (nodeId === undefined) return undefined;
  const created = issueById(store, nodeId);
  return created === undefined ? key : issueKey(created);
}

/** An issue by its key, `owner/name#12`. */
export function issueByKey(store: Store, key: string): Issue | undefined {
  return index(byKey, store.issues, (issues) => new Map([...issues.values()].map((i) => [issueKey(i), i]))).get(key);
}

/** The issue's items, one per chosen Project it is in, with Status, Priority and the rest. */
export function itemsOfIssue(store: Store, nodeId: string): readonly ProjectItem[] {
  return index(byIssue, store.items, groupByIssue).get(nodeId) ?? [];
}

/**
 * The comments on the issue `key` (`owner/name#12`), oldest first. A comment names its issue by
 * repository and number, so it is found whether or not the issue arrived first.
 */
export function commentsOfIssue(store: Store, key: string): readonly Comment[] {
  // Only the open issue's comments are asked for, once per change: one pass over the map costs
  // less than grouping every issue's comments again after each comment written or read.
  const perIssue = index(byIssueKey, store.comments, () => new Map<string, Comment[]>());
  let found = perIssue.get(key);
  if (found === undefined) {
    found = issueComments(store.comments, key);
    perIssue.set(key, found);
  }
  return found;
}

// Indexes are built on first use and kept while the map they index is the same object: a patch
// makes a new map, so they never go stale.
const byKey = new WeakMap<ReadonlyMap<string, Issue>, Map<string, Issue>>();
const byIssue = new WeakMap<ReadonlyMap<string, ProjectItem>, Map<string, ProjectItem[]>>();
const byPrKey = new WeakMap<ReadonlyMap<string, PullRequest>, Map<string, PullRequest>>();
const byClosedIssue = new WeakMap<ReadonlyMap<string, PullRequest>, Map<string, PullRequest[]>>();
// By issue key, filled as issues are asked for.
const byIssueKey = new WeakMap<ReadonlyMap<string, Comment>, Map<string, Comment[]>>();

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

function groupByClosedIssue(prs: ReadonlyMap<string, PullRequest>): Map<string, PullRequest[]> {
  const groups = new Map<string, PullRequest[]>();
  for (const pr of prs.values()) {
    for (const issueId of pr.closing_issue_ids) {
      const group = groups.get(issueId);
      if (group) group.push(pr);
      else groups.set(issueId, [pr]);
    }
  }
  const order = (a: PullRequest, b: PullRequest) =>
    a.state === b.state ? a.number - b.number : a.state === "open" ? -1 : b.state === "open" ? 1 : 0;
  for (const group of groups.values()) group.sort(order);
  return groups;
}

/** The comments on the issue `key`, oldest first (by `created_at`, then id). */
function issueComments(comments: ReadonlyMap<string, Comment>, key: string): Comment[] {
  const hash = key.lastIndexOf("#");
  const repo = key.slice(0, hash);
  const number = Number(key.slice(hash + 1));
  const found: Comment[] = [];
  for (const comment of comments.values()) {
    if (comment.issue_number === number && comment.repo === repo) found.push(comment);
  }
  // ISO 8601 UTC text sorts as time. A patch adds new comments at the end of the map.
  const older = (a: Comment, b: Comment) =>
    a.created_at === b.created_at ? a.node_id.localeCompare(b.node_id) : a.created_at < b.created_at ? -1 : 1;
  return found.sort(older);
}
