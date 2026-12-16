import type { Project, Store } from "../store/store.ts";

// Editing a Project's readme, its overview (ADR-0011 decision 9). Pure.

/** The readme as a textarea holds it: empty for none, with `\n` line ends. */
export function readmeText(project: Pick<Project, "readme">): string {
  return (project.readme ?? "").replaceAll("\r\n", "\n");
}

/**
 * The store as it is once the readme is saved: the Project shows the new text and a pending
 * write, at once, before the engine answers (ADR-0005 point 1).
 */
export function withReadme(store: Store, projectId: string, readme: string): Store {
  const project = store.projects.get(projectId);
  if (project === undefined) return store;
  const projects = new Map(store.projects);
  projects.set(projectId, { ...project, readme: readme === "" ? null : readme, write: { state: "Pending" } });
  return { ...store, projects };
}
