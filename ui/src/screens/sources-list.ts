// The sources picker's list, apart from React: what the search shows and what Save sends.

import type { AvailableView, ProjectMappingView_Serialize, SourcesView } from "../ipc/bindings.ts";
import type { Project } from "../store/store.ts";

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

/**
 * Every row, repositories first, in the order the engine gave them. A Project created in pard
 * that GitHub has not confirmed (`new-…`, in `initial`) is listed last among the Projects, noted
 * "being created", so it can be seen and unchecked.
 */
export function sourceItems(available: AvailableView, initial?: SourcesView): SourceItem[] {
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
  const creating = (initial?.projects ?? [])
    .filter((p) => p.id.startsWith("new-") && !available.projects.some((a) => a.id === p.id))
    .map((p): SourceItem => ({
      key: projectKey(p.id),
      kind: "project",
      value: p.id,
      label: p.title,
      notes: ["being created"],
    }));
  return [...repos, ...projects, ...creating];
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
  return new Set([...sources.repos.map(repoKey), ...sources.projects.map((p) => projectKey(p.id))]);
}

/**
 * Each Project's title by id: the one it was chosen with, replaced by the one the engine offers
 * now. A chosen Project the engine no longer offers keeps the title it was chosen with.
 */
export function projectTitles(initial: SourcesView, available: AvailableView | null): Map<string, string> {
  const titles = new Map(initial.projects.map((p) => [p.id, p.title]));
  for (const p of available?.projects ?? []) titles.set(p.id, p.title);
  return titles;
}

/**
 * What Save sends, with each Project's title from `titles` (empty when unknown). A chosen source
 * the engine no longer offers (access lost, list cut at 1,000) stays chosen: the picker only
 * removes what the user unchecks.
 */
export function toSourcesView(chosen: ReadonlySet<string>, titles: ReadonlyMap<string, string> = new Map()): SourcesView {
  const repos: string[] = [];
  const projects: SourcesView["projects"] = [];
  for (const key of chosen) {
    if (key.startsWith("repo:")) repos.push(key.slice("repo:".length));
    else if (key.startsWith("project:")) {
      const id = key.slice("project:".length);
      projects.push({ id, title: titles.get(id) ?? "" });
    }
  }
  return { repos, projects };
}

/** The roles a Project's fields play (ADR-0011). */
export type MappingRole = "status" | "priority" | "cycle" | "estimate";

/** One role of the mapping line under a chosen Project: `Priority: Prioridade`. */
export interface RoleMapping {
  role: MappingRole;
  label: string;
  /** The field playing it; `null` when none does. */
  fieldId: string | null;
  fieldName: string | null;
  /**
   * The fields that can play it: single selects for status and priority, iterations for cycle,
   * numbers for estimate.
   */
  choices: { id: string; name: string }[];
  /**
   * Whether pard can add the field (ADR-0011 decision 4): none plays the role, the fields were
   * read and none has the role's name. Never for status, which every Project has.
   */
  canAdd: boolean;
}

const ROLES: readonly { role: MappingRole; label: string; type: "SingleSelect" | "Iteration" | "Number" }[] = [
  { role: "status", label: "Status", type: "SingleSelect" },
  { role: "priority", label: "Priority", type: "SingleSelect" },
  { role: "cycle", label: "Cycle", type: "Iteration" },
  { role: "estimate", label: "Estimate", type: "Number" },
];

const FIELD_ID = {
  status: "status_field_id",
  priority: "priority_field_id",
  cycle: "cycle_field_id",
  estimate: "estimate_field_id",
} as const;
const FIELD_NAME = {
  status: "status_field_name",
  priority: "priority_field_name",
  cycle: "cycle_field_name",
  estimate: "estimate_field_name",
} as const;

/** A role whose field pard can add. */
export type AddableRole = Exclude<MappingRole, "status">;

/** The field pard adds for a role, as the engine's command names it. */
export const ADDED_FIELD = { priority: "Priority", cycle: "Cycle", estimate: "Estimate" } as const;

/** The mapping line of a Project whose fields are loaded, with `mapping` (the Project's own by default). */
export function roleMappings(project: Project, mapping: ProjectMappingView_Serialize = project.mapping): RoleMapping[] {
  return ROLES.map(({ role, label, type }) => {
    const fieldId = mapping[FIELD_ID[role]];
    const byId = project.fields.find((f) => f.id === fieldId)?.name;
    const fieldName =
      fieldId === null ? null : (byId ?? (fieldId === project.mapping[FIELD_ID[role]] ? project[FIELD_NAME[role]] : null));
    const choices = project.fields.filter((f) => f.data_type === type).map((f) => ({ id: f.id, name: f.name }));
    const nameTaken = project.fields.some((f) => f.name.toLowerCase() === label.toLowerCase());
    const canAdd = role !== "status" && fieldId === null && project.fields_loaded && !nameTaken;
    return { role, label, fieldId, fieldName, choices, canAdd };
  });
}

/** `mapping` with `role` played by `fieldId` (`null` clears it). */
export function withRole(
  mapping: ProjectMappingView_Serialize,
  role: MappingRole,
  fieldId: string | null,
): ProjectMappingView_Serialize {
  return { ...mapping, [FIELD_ID[role]]: fieldId };
}

export function isEmpty(sources: SourcesView): boolean {
  return sources.repos.length === 0 && sources.projects.length === 0;
}

/**
 * What the auto-add toggle of `project` does, for its tooltip. pard adds only from linked
 * repositories that are also chosen (`chosenRepos`, `owner/name`), so the tooltip says when none is.
 */
export function autoAddTitle(project: Project, on: boolean, chosenRepos: readonly string[]): string {
  const linked = project.repositories;
  const chosen = linked.filter((r) => chosenRepos.includes(r));
  const what = (repos: readonly string[]) => {
    const [only] = repos;
    const which = repos.length === 1 && only !== undefined ? only : "its linked repositories";
    return `the open issues of ${which}, and new ones as they come`;
  };
  if (!on) return `Off: pard adds nothing to this Project. Click to add ${what(chosen.length > 0 ? chosen : linked)}.`;
  if (linked.length === 0) return "pard adds nothing yet: this Project has no linked repository. Click to turn it off.";
  if (chosen.length === 0) {
    return (
      `pard adds nothing yet: none of this Project's linked repositories (${linked.join(", ")}) is chosen. ` +
      "Choose one to add its open issues. Click to turn it off."
    );
  }
  return `pard adds ${what(chosen)}, to this Project. Click to turn it off.`;
}
