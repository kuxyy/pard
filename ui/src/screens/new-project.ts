// Creating pard's default Project from the sources picker (ADR-0011 decision 2), apart from React.

import type { SourcesView } from "../ipc/bindings.ts";
import type { Project } from "../store/store.ts";
import type { RepoChoice } from "./repo-projects.ts";
import { projectKey } from "./sources-list.ts";

/** The prefix of every id pard gives something GitHub has not made yet (ADR-0005). */
const TEMPORARY = "new-";

/** Whether `id` names a Project created in pard that GitHub has not confirmed yet. */
export function isNewProject(id: string): boolean {
  return id.startsWith(TEMPORARY);
}

/** A temporary id for a new Project, unique enough for one user's clicks. */
export function newProjectId(now: number = Date.now(), random: number = Math.random()): string {
  return `${TEMPORARY}project-${now.toString(36)}-${Math.floor(random * 36 ** 4).toString(36)}`;
}

/** The repositories checked in the picker, `owner/name`, in the order the picker lists them. */
export function checkedRepos(chosen: ReadonlySet<string>): string[] {
  return [...chosen].filter((k) => k.startsWith("repo:")).map((k) => k.slice("repo:".length));
}

/** The sources after creating `id`: the new Project chosen too, under its temporary id. */
export function withNewProject(sources: SourcesView, id: string, title: string): SourcesView {
  return { ...sources, projects: [...sources.projects.filter((p) => p.id !== id), { id, title }] };
}

/** `sources` with the Project created as `temporaryId` under GitHub's `nodeId`. */
export function withCreatedProject(sources: SourcesView, temporaryId: string, nodeId: string): SourcesView {
  if (!sources.projects.some((p) => p.id === temporaryId)) return sources;
  return {
    ...sources,
    projects: sources.projects
      .filter((p) => p.id !== nodeId)
      .map((p) => (p.id === temporaryId ? { ...p, id: nodeId } : p)),
  };
}

/** What the sources picker holds under Projects' ids. */
export interface PickedProjects {
  /** The checked keys (`sources-list.ts`). */
  chosen: ReadonlySet<string>;
  /** The titles of the Projects a Save created, by id. */
  made: ReadonlyMap<string, string>;
  choices: ReadonlyMap<string, RepoChoice>;
}

/**
 * `picked` with every Project GitHub confirmed (`renames`: temporary id to GitHub's) under its
 * real id, so saving again keeps it rather than the temporary one.
 */
export function renamePicked(picked: PickedProjects, renames: ReadonlyMap<string, string>): PickedProjects {
  const id = (value: string) => renames.get(value) ?? value;
  const keys = new Map([...renames].map(([from, to]) => [projectKey(from), projectKey(to)]));
  return {
    chosen: new Set([...picked.chosen].map((key) => keys.get(key) ?? key)),
    made: new Map([...picked.made].map(([project, title]) => [id(project), title])),
    choices: new Map(
      [...picked.choices].map(([repo, choice]) => [
        repo,
        choice.target === undefined ? choice : { ...choice, target: id(choice.target) },
      ]),
    ),
  };
}

/** A Project created in pard, followed from the click to GitHub's answer. */
export interface CreatedProject {
  /** The id it has now: the temporary one, then GitHub's. */
  id: string;
  title: string;
  /** The Project's page on github.com, once GitHub confirmed it. */
  url: string | null;
}

/** What the hint under the list says about a Project created in pard. */
export type ProjectHint =
  | { kind: "creating"; title: string }
  | { kind: "retrying"; title: string; error: string }
  | { kind: "refused"; title: string; reason: string }
  | { kind: "created"; title: string };

/** The hint for `created`, from GitHub's answer and the Project's write state in the store. */
export function projectHint(created: CreatedProject, project: Project | undefined): ProjectHint {
  const title = created.title;
  if (created.url !== null) return { kind: "created", title };
  const write = project?.write;
  if (write?.state === "Rejected") return { kind: "refused", title, reason: write.reason };
  if (write?.state === "Retrying") return { kind: "retrying", title, error: write.error };
  return { kind: "creating", title };
}

/**
 * A Project's Workflows page, where GitHub's auto-add is turned on (ADR-0011 decision 8): linked
 * from the Project's settings in the sources picker, never a step.
 */
export function workflowsUrl(projectUrl: string): string {
  return `${projectUrl.replace(/\/+$/, "")}/workflows`;
}
