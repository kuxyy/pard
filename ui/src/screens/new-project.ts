// Creating pard's default Project from the sources picker (ADR-0013 decision 2), apart from React.

import type { InitialReadView, SourcesView } from "../ipc/bindings.ts";
import type { Project, Store } from "../store/store.ts";

/** The prefix of every id pard gives something GitHub has not made yet (ADR-0016). */
const TEMPORARY = "new-";

/** Whether `id` names a Project created in pard that GitHub has not confirmed yet. */
export function isNewProject(id: string): boolean {
  return id.startsWith(TEMPORARY);
}

/** A temporary id for a new Project, unique enough for one user's clicks. */
export function newProjectId(now: number = Date.now(), random: number = Math.random()): string {
  return `${TEMPORARY}project-${now.toString(36)}-${Math.floor(random * 36 ** 4).toString(36)}`;
}

/**
 * The title offered for the new Project: the repository's name for one repository; for several,
 * their owner when they share one, else the first one's name. Always editable.
 */
export function defaultProjectTitle(repos: readonly string[]): string {
  const [first] = repos;
  if (first === undefined) return "";
  const [owner = "", name = first] = first.split("/");
  if (repos.length === 1) return name;
  return repos.every((r) => r.split("/")[0] === owner) ? owner : name;
}

/**
 * Whether "Create a Project" comes checked before the user touches it: only on the first setup
 * (nothing was chosen when the picker opened), unless the engine remembers repositories saved
 * without a Project (`createChecked` false; `null` while it has not answered), and never while a
 * Project is checked in the list.
 */
export function createByDefault(
  initial: SourcesView,
  chosen: ReadonlySet<string>,
  createChecked: boolean | null,
): boolean {
  const firstSetup = initial.repos.length === 0 && initial.projects.length === 0;
  return firstSetup && createChecked !== false && ![...chosen].some((k) => k.startsWith("project:"));
}

/** The repositories checked in the picker, `owner/name`, in the order the picker lists them. */
export function checkedRepos(chosen: ReadonlySet<string>): string[] {
  return [...chosen].filter((k) => k.startsWith("repo:")).map((k) => k.slice("repo:".length));
}

/**
 * How many open issues of `repos` the new Project would get now: `null` while some repository
 * was never fully read (newly checked, or its first read still running), so the count would be
 * wrong. The engine adds those issues anyway once the read ends.
 */
export function openIssueCount(
  store: Store,
  repos: readonly string[],
  initial: SourcesView,
  reads: readonly InitialReadView[],
): number | null {
  const read = repos.every(
    (r) => initial.repos.includes(r) && !reads.some((x) => x.what === `issues of ${r}` && x.phase !== "Done"),
  );
  if (!read) return null;
  let count = 0;
  for (const issue of store.issues.values()) {
    if (issue.state === "Open" && repos.includes(issue.repo) && !issue.node_id.startsWith(TEMPORARY)) count++;
  }
  return count;
}

/** The checkbox's words: with the count once every repository was read. */
export function addIssuesLabel(count: number | null, repos: number): string {
  const these = repos === 1 ? "this repository" : "these repositories";
  if (count === null) return `Add the open issues of ${these}`;
  return `Add the ${count} open ${count === 1 ? "issue" : "issues"} of ${these}`;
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
 * A Project's Workflows page, where GitHub's auto-add is turned on (ADR-0013 decision 8): linked
 * from the Project's settings in the sources picker, never a step.
 */
export function workflowsUrl(projectUrl: string): string {
  return `${projectUrl.replace(/\/+$/, "")}/workflows`;
}
