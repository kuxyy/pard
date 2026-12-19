// The sidebar's Projects section apart from React (ADR-0013): the order and how it moves, the
// context menu, what follows a delete, and the "Not in a project" count. Pure.

import type { Issue } from "../store/store.ts";
import type { MenuEntry } from "./context-menu.ts";
import { unfiledIssues, type PardProject } from "./project-sources.ts";

/** `ids` with `id` one place up or down; `null` when it is at that end (or unknown). */
export function movedProject(ids: readonly string[], id: string, by: "up" | "down"): string[] | null {
  const at = ids.indexOf(id);
  const to = by === "up" ? at - 1 : at + 1;
  if (at < 0 || to < 0 || to >= ids.length) return null;
  const next = [...ids];
  next.splice(at, 1);
  next.splice(to, 0, id);
  return next;
}

/** `ids` with `dragged` put before `before` (`null`: at the end); `null` when nothing moves. */
export function dropOrder(ids: readonly string[], dragged: string, before: string | null): string[] | null {
  if (!ids.includes(dragged) || dragged === before) return null;
  const rest = ids.filter((id) => id !== dragged);
  const at = before === null ? rest.length : rest.indexOf(before);
  if (at < 0) return null;
  const next = [...rest.slice(0, at), dragged, ...rest.slice(at)];
  return next.every((id, i) => id === ids[i]) ? null : next;
}

/** The projects in the order of `ids`; one `ids` leaves out stays at the end. */
export function withOrder(projects: readonly PardProject[], ids: readonly string[]): PardProject[] {
  const rank = (id: string) => {
    const at = ids.indexOf(id);
    return at < 0 ? ids.length : at;
  };
  return [...projects].sort((a, b) => rank(a.id) - rank(b.id));
}

/** The projects with `project` saved: replaced where it was, or added at the end. */
export function withProject(projects: readonly PardProject[], project: PardProject): PardProject[] {
  return projects.some((p) => p.id === project.id)
    ? projects.map((p) => (p.id === project.id ? project : p))
    : [...projects, project];
}

export function withoutProject(projects: readonly PardProject[], id: string): PardProject[] {
  return projects.filter((p) => p.id !== id);
}

/** Where the focus goes once `id` is deleted: the project that takes its place, else the one before; `null` is All issues. */
export function focusAfterDelete(ids: readonly string[], id: string): string | null {
  const at = ids.indexOf(id);
  return ids[at + 1] ?? ids[at - 1] ?? null;
}

export interface ProjectActions {
  newView?: () => void;
  edit: () => void;
  move: (by: "up" | "down") => void;
  remove: () => void;
}

/** A project's context menu: no move that would go nowhere. */
export function projectMenu(ids: readonly string[], id: string, actions: ProjectActions): MenuEntry[] {
  const at = ids.indexOf(id);
  return [
    ...(actions.newView ? [{ label: "New view", run: actions.newView }] : []),
    { label: "Edit", run: actions.edit },
    ...(at > 0 ? [{ label: "Move up", run: () => actions.move("up") }] : []),
    ...(at >= 0 && at < ids.length - 1 ? [{ label: "Move down", run: () => actions.move("down") }] : []),
    { separator: true as const },
    { label: "Delete", run: actions.remove },
  ];
}

export interface PinnedViewActions {
  edit: () => void;
  unpin: () => void;
  remove: () => void;
}

/** Context menu for a pinned view inside the sidebar. */
export function pinnedViewMenu(actions: PinnedViewActions): MenuEntry[] {
  return [
    { label: "Edit view", run: actions.edit },
    { label: "Unpin from sidebar", run: actions.unpin },
    { separator: true as const },
    { label: "Delete view", run: actions.remove },
  ];
}

/** The open issues no project holds: the count beside "Not in a project". */
export function unfiledOpenCount(issues: readonly Issue[], projects: readonly PardProject[], repos: readonly string[]): number {
  return unfiledIssues(issues, projects, repos).filter((issue) => issue.state === "Open").length;
}
