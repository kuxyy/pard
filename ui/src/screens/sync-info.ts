// What the sidebar's sync info says (the popover of its `i` button).

import type { SyncStatus } from "../ipc/bindings.ts";

export function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

export interface SyncInfoState {
  repos: number;
  projects: number;
  loaded: boolean;
  issues: number;
  last: SyncStatus | null;
  changedIds: number;
  /** The first read of the sources runs: its progress stands in for the last read. */
  reading: boolean;
}

/** One line each; the problems are listed apart, in `danger`. */
export function syncInfoLines(state: SyncInfoState): string[] {
  const lines = [
    `Syncing ${plural(state.repos, "repository", "repositories")} and ${plural(state.projects, "project", "projects")}.`,
    state.loaded ? `${plural(state.issues, "issue", "issues")} loaded.` : "Loading issues…",
  ];
  if (state.reading) return lines;
  const { last } = state;
  lines.push(
    last === null
      ? "Waiting for the first read."
      : `Last read: ${plural(last.rest_requests, "REST request", "REST requests")}, ${plural(last.graphql_points, "GraphQL point", "GraphQL points")}.`,
    `${plural(state.changedIds, "id changed", "ids changed")} since start.`,
  );
  return lines;
}
