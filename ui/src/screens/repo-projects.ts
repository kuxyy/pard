// Which Project each chosen repository belongs to (ADR-0011 decision 2), apart from React: what
// the sources picker shows under a repository, and what Save creates and links.

import type { ProjectView_Serialize, SourcesView } from "../ipc/bindings.ts";

/** A `<Select>` value: a Project of its own for this repository. Never a Project id. */
export const NEW_PROJECT = "new-project";

const JOIN = "join:";

/** The `<Select>` value for the new Project another repository asked for. */
export function joinTarget(repo: string): string {
  return `${JOIN}${repo}`;
}

/** What the user picked for one repository; a field left out was not touched. */
export interface RepoChoice {
  /** `NEW_PROJECT`, `joinTarget(repo)` or the id of a chosen Project. */
  target?: string;
  /** The new Project's title. */
  title?: string;
}

/** A chosen Project as the planning needs it. */
export interface ChosenProject {
  id: string;
  title: string;
  /** The linked repositories known so far: read, or listed by the picker. */
  repositories: readonly string[];
  /** A read still to come may bring more. */
  pending: boolean;
}

/** How many linked repositories the picker lists per Project (`repositories(first: 20)`). */
const PICKER_LINKS = 20;

export type RepoProject =
  /** Already linked to chosen Projects: nothing to do. */
  | { repo: string; state: "linked"; projects: { id: string; title: string }[] }
  /**
   * Chosen before every repository had a Project (`older`) or being chosen now. `checking`: a
   * saved Project not read yet may be the one this older choice is linked to.
   */
  | { repo: string; state: "choose"; older: boolean; checking: boolean; target: string | null; title: string };

/** The repository's name, the title offered for a Project of its own. */
export function repoName(fullName: string): string {
  return fullName.slice(fullName.indexOf("/") + 1);
}

/**
 * The chosen Projects with their linked repositories: what the store read, plus what the picker
 * lists (`offered`, by id). A Project stops being `pending` once read, once the picker listed all
 * its links, or once a read of its items failed (`failures`, as `syncStatus` words them).
 */
export function chosenProjects(
  projects: SourcesView["projects"],
  read: ReadonlyMap<string, Pick<ProjectView_Serialize, "title" | "repositories" | "fields_loaded">>,
  { offered, failures = [] }: { offered?: ReadonlyMap<string, readonly string[]>; failures?: Iterable<string> } = {},
): ChosenProject[] {
  const failed = [...failures];
  return projects.map(({ id, title: chosen }) => {
    const project = read.get(id);
    const title = project?.title || chosen;
    const stored = project?.repositories ?? [];
    const listed = offered?.get(id);
    // Links made in pard show before the first read, so they count at once.
    const settled =
      project?.fields_loaded === true ||
      stored.length > 0 ||
      (listed !== undefined && listed.length < PICKER_LINKS) ||
      // The engine names a Project by its title, or by its id while that is unknown.
      failed.some((f) => f.startsWith(`items of Project ${title || id}: `));
    return {
      id,
      title: title || "Untitled Project",
      repositories: [...new Set([...stored, ...(listed ?? [])])],
      pending: !settled,
    };
  });
}

/**
 * Where each of the checked `repos` stands, given the checked `projects` and what was `saved`
 * before. A repository a checked Project links needs nothing; else one being chosen now starts
 * on a new Project, and one chosen before has no choice until the user makes one. A pick that is gone (a Project no longer
 * checked, a new Project its repository gave up) counts as no choice.
 */
export function repoProjects(
  repos: readonly string[],
  saved: SourcesView,
  projects: readonly ChosenProject[],
  choices: ReadonlyMap<string, RepoChoice>,
): RepoProject[] {
  const pending = projects.some((p) => p.pending && saved.projects.some((s) => s.id === p.id));
  const rows = repos.map((repo): RepoProject => {
    const linked = projects.filter((p) => p.repositories.includes(repo));
    if (linked.length > 0) {
      return { repo, state: "linked", projects: linked.map(({ id, title }) => ({ id, title })) };
    }
    const older = saved.repos.includes(repo);
    const choice = choices.get(repo);
    const target = choice?.target ?? (older ? null : NEW_PROJECT);
    const checking = older && pending && target === null;
    return { repo, state: "choose", older, checking, target, title: choice?.title ?? repoName(repo) };
  });
  const offered = new Set([
    NEW_PROJECT,
    ...projects.map((p) => p.id),
    ...rows.filter(asksForNew).map((r) => joinTarget(r.repo)),
  ]);
  return rows.map((row) =>
    row.state === "choose" && row.target !== null && !offered.has(row.target) ? { ...row, target: null } : row,
  );
}

type Choosing = Extract<RepoProject, { state: "choose" }>;

function asksForNew(row: RepoProject): row is Choosing {
  return row.state === "choose" && row.target === NEW_PROJECT;
}

/** The choices of the row of `repo`: its own new Project, the other new ones, the checked ones. */
export function targetOptions(
  repo: string,
  rows: readonly RepoProject[],
  projects: readonly ChosenProject[],
): { value: string; label: string }[] {
  return [
    { value: NEW_PROJECT, label: "New Project" },
    ...rows
      .filter(asksForNew)
      .filter((r) => r.repo !== repo)
      .map((r) => ({
        value: joinTarget(r.repo),
        label: `New Project “${r.title.trim() || repoName(r.repo)}” (of ${r.repo})`,
      })),
    ...projects.map((p) => ({ value: p.id, label: p.title })),
  ];
}

export interface ProjectPlan {
  /** New Projects, each with the repositories that picked it, its own first. */
  create: { title: string; repos: string[] }[];
  link: { projectId: string; repo: string }[];
  /** Why Save is not allowed; `null` when it is. */
  blocked: string | null;
}

/** What Save creates and links for `rows`, as `repoProjects` made them. */
export function projectPlan(rows: readonly RepoProject[]): ProjectPlan {
  const plan: ProjectPlan = { create: [], link: [], blocked: null };
  const missing: string[] = [];
  const untitled: string[] = [];
  const created = new Map<string, ProjectPlan["create"][number]>();
  for (const row of rows.filter(asksForNew)) {
    const title = row.title.trim();
    if (title === "") untitled.push(row.repo);
    const project = { title, repos: [row.repo] };
    created.set(joinTarget(row.repo), project);
    plan.create.push(project);
  }
  for (const row of rows) {
    if (row.state !== "choose" || row.target === NEW_PROJECT) continue;
    if (row.target === null) {
      missing.push(row.repo);
      continue;
    }
    const joined = created.get(row.target);
    if (joined) joined.repos.push(row.repo);
    else plan.link.push({ projectId: row.target, repo: row.repo });
  }
  if (missing.length > 0) plan.blocked = `Choose a Project for ${missing.join(", ")}.`;
  else if (untitled.length > 0) plan.blocked = `Give the new Project of ${untitled.join(", ")} a title.`;
  return plan;
}

/**
 * The saved repositories linked to no chosen Project. Empty while a chosen Project is pending:
 * any of them could be linked to it, so nothing is known to be missing yet.
 */
export function unlinkedRepos(repos: readonly string[], projects: readonly ChosenProject[]): string[] {
  if (projects.some((p) => p.pending)) return [];
  return repos.filter((repo) => !projects.some((p) => p.repositories.includes(repo)));
}
