// Which issues a pard project holds (ADR-0013). The only place that matches an issue to a
// source: the sidebar, the list, the board and "Not in a project" all go through here.
// Repositories and labels compare ignoring case, as GitHub does.

import type { PardProjectSourceView_Serialize } from "../ipc/bindings.ts";
import type { Issue, PardProject } from "../store/store.ts";

export type { PardProject };
export type ProjectSource = PardProjectSourceView_Serialize;

const same = (a: string, b: string): boolean => a.toLowerCase() === b.toLowerCase();

/** Whether `source` holds `issue`: its repository, narrowed to its label when it has one. */
export function inSource(issue: Pick<Issue, "repo" | "labels">, source: ProjectSource): boolean {
  if (!same(issue.repo, source.repo)) return false;
  const wanted = source.label;
  return wanted === null || issue.labels.some((l) => same(l.name, wanted));
}

/** The issues a project holds, in the order given. An issue may be in several projects. */
export function projectIssues(issues: readonly Issue[], project: PardProject): Issue[] {
  return issues.filter((issue) => project.sources.some((source) => inSource(issue, source)));
}

/** Whether `issue` is in a chosen repository and no project holds it. */
export function isUnfiled(
  issue: Pick<Issue, "repo" | "labels">,
  projects: readonly PardProject[],
  repos: readonly string[],
): boolean {
  return (
    projects.length > 0 &&
    repos.some((repo) => same(repo, issue.repo)) &&
    !projects.some((project) => project.sources.some((source) => inSource(issue, source)))
  );
}

/**
 * The issues of the chosen repositories that no project holds. With no project at all nothing is
 * unfiled: "Not in a project" only means something once projects exist.
 */
export function unfiledIssues(issues: readonly Issue[], projects: readonly PardProject[], repos: readonly string[]): Issue[] {
  return issues.filter((issue) => isUnfiled(issue, projects, repos));
}

/**
 * The labels a new issue in `repo` gets inside `project`, so it shows up there: the label of the
 * source when the repository only enters by label (the first one when several do), and none when
 * the whole repository is a source or the project does not hold the repository.
 */
export function labelsForNewIssue(project: PardProject, repo: string): string[] {
  const sources = project.sources.filter((source) => same(source.repo, repo));
  if (sources.some((source) => source.label === null)) return [];
  const first = sources[0]?.label;
  return first === undefined || first === null ? [] : [first];
}
