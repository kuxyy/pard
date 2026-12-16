import type { ProjectGithubView } from "../ipc/bindings.ts";
import { pressed, type KeyPress } from "../shortcuts/registry.ts";

// A Project's tabs (ADR-0011 decision 9): Overview, Issues, then its GitHub views. Pure.

export type TabId = "overview" | "issues" | `view:${string}`;

export interface ProjectTab {
  id: TabId;
  label: string;
  /** The GitHub view the tab shows; `null` for Overview and Issues. */
  view: ProjectGithubView | null;
}

/** The tabs of a Project, its views in GitHub's order. */
export function projectTabs(views: readonly ProjectGithubView[]): ProjectTab[] {
  return [
    { id: "overview", label: "Overview", view: null },
    { id: "issues", label: "Issues", view: null },
    ...views.map((view): ProjectTab => ({ id: `view:${view.id}`, label: view.name, view })),
  ];
}

/** The tab on screen: the one picked while it is still there, else Issues. */
export function openTab(picked: TabId, tabs: readonly ProjectTab[]): TabId {
  return tabs.some((t) => t.id === picked) ? picked : "issues";
}

/**
 * The tab a key moves to from `current` in the tab row: the arrows wrap around, `Home` and `End`
 * go to the ends. `null` for any other key.
 */
export function tabStep(e: KeyPress, tabs: readonly ProjectTab[], current: TabId): TabId | null {
  const at = tabs.findIndex((t) => t.id === current);
  const to = pressed(e, "tabs.next")
    ? at + 1
    : pressed(e, "tabs.previous")
      ? at - 1
      : pressed(e, "tabs.first")
        ? 0
        : pressed(e, "tabs.last")
          ? tabs.length - 1
          : null;
  return to === null ? null : (tabs[(to + tabs.length) % tabs.length]?.id ?? null);
}
