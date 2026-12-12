import type { AssigneeView, LabelView } from "../ipc/bindings.ts";
import type { Issue, Store } from "../store/store.ts";

export type Membership = "labels" | "assignees";
export type RepositoryOptions = Pick<Issue, Membership>;
type Value = LabelView | AssigneeView;

export interface MembershipChoice {
  name: string;
  id: string;
  value: Value;
  remove: boolean;
  changes: Map<string, Value>;
}

function name(value: Value): string {
  return "login" in value ? value.login : value.name;
}

/** Restrict a bulk edit to values supported by every repository in the selection.
 * Keep each repository's own spelling, avatar and label color. */
export function membershipChoices(
  field: Membership, issues: Issue[], available: ReadonlyMap<string, RepositoryOptions>,
): MembershipChoice[] {
  const byRepo = new Map<string, Map<string, Value>>();
  const present = new Map<string, Set<string>>();
  for (const issue of issues) {
    let options = byRepo.get(issue.repo);
    if (!options) {
      options = new Map();
      for (const value of available.get(issue.repo)?.[field] ?? []) options.set(name(value).toLowerCase(), value);
      byRepo.set(issue.repo, options);
    }
    const ids = new Set<string>();
    for (const value of issue[field]) {
      const id = name(value).toLowerCase();
      ids.add(id);
      if (!options.has(id)) options.set(id, value);
    }
    present.set(issue.node_id, ids);
  }
  const first = byRepo.values().next().value;
  if (!first) return [];
  const choices: MembershipChoice[] = [];
  for (const [id, value] of first) {
    if (![...byRepo.values()].every((options) => options.has(id))) continue;
    const remove = issues.every((issue) => present.get(issue.node_id)?.has(id));
    const changes = new Map<string, Value>();
    for (const issue of issues) {
      const local = byRepo.get(issue.repo)?.get(id);
      if (local && present.get(issue.node_id)?.has(id) === remove) changes.set(issue.node_id, local);
    }
    choices.push({ name: name(value), id, value, remove, changes });
  }
  return choices.sort((a, b) => a.name.localeCompare(b.name));
}

/** Replaying an optimistic edit against a fresh snapshot must never duplicate a value. */
export function withMembership(store: Store, choice: MembershipChoice): Store {
  const issues = new Map(store.issues);
  for (const [key, value] of choice.changes) {
    const issue = issues.get(key);
    if (!issue) continue;
    function changed<T extends Value>(values: T[], entry: T): T[] {
      const rest = values.filter((v) => name(v).toLowerCase() !== choice.id);
      return choice.remove ? rest : [...rest, entry];
    }
    const update = "login" in value
      ? { assignees: changed(issue.assignees, value) }
      : { labels: changed(issue.labels, value) };
    issues.set(key, { ...issue, ...update, write: { state: "Pending" } });
  }
  return { ...store, issues };
}
