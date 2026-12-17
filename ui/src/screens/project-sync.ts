// What the project sync dialog and its sidebar button say (ADR-0013), apart from React: the
// words for every state, the choices, where a refusal shows, and the repositories offered. Pure.

import type { AvailableRepoView, SyncTargetView } from "../ipc/bindings.ts";
import { SYNC_OFF, type ProjectSync } from "../store/store.ts";
import { verboseRelativeTime } from "./relative-time.ts";

export type { ProjectSync };

export { SYNC_OFF };

/** The title of the dialog, and the palette's line. */
export const SYNC_TITLE = "Projects on every computer";
export const SYNC_PALETTE = "Sync projects across computers";
/** The accessible name of the sidebar button. */
export const SYNC_BUTTON = "Sync projects";

export const OFF_INTRO =
  "pard saves them in a private repository on your GitHub. To share them with a team, invite people to that repository.";
export const TURN_OFF_NOTE = "Turning it off keeps the projects here and the file on GitHub.";

/** How the sync looks in the sidebar: the icon, and what its tooltip says. */
export type SyncMood = "off" | "on" | "problem";

export function syncMood(sync: ProjectSync): SyncMood {
  switch (sync.status.state) {
    case "off":
      return "off";
    case "failed":
      return "problem";
    default:
      return "on";
  }
}

/** The button shows while some project exists or the sync is on: otherwise there is nothing to sync. */
export function showSyncButton(projects: number, sync: ProjectSync): boolean {
  return projects > 0 || sync.status.state !== "off";
}

/** What the button's tooltip says: the state in words. */
export function syncTooltip(sync: ProjectSync): string {
  const repo = sync.repo ?? "";
  switch (sync.status.state) {
    case "off":
      return "Projects stay on this computer";
    case "waiting":
      return `Waiting for the first read of ${repo}`;
    case "in_step":
      return `Projects saved in ${repo}`;
    case "failed":
      return sync.status.reason;
  }
}

/** The state line of the dialog while it is on: `problem` is drawn in `danger`. */
export function stateLine(sync: ProjectSync, now: number): { text: string; problem: boolean } | null {
  const { status } = sync;
  switch (status.state) {
    case "off":
      return null;
    case "waiting":
      return { text: "Waiting for the first read", problem: false };
    case "failed":
      return { text: status.reason, problem: true };
    case "in_step": {
      if (status.at === null) return { text: "Up to date", problem: false };
      const ago = verboseRelativeTime(new Date(status.at).toISOString(), now);
      return { text: `Up to date, checked ${ago}`, problem: false };
    }
  }
}

/** The private repositories the account can pick: not public, not archived, by name, ignoring case. */
export function reposOffered(repos: readonly AvailableRepoView[]): string[] {
  return repos
    .filter((r) => r.private && !r.archived)
    .map((r) => r.full_name)
    .sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));
}

/** The choice in the dialog: a new `pard-data`, or one of the account's private repositories. */
export type SyncChoice = { kind: "create" } | { kind: "existing"; repo: string | null };

/** What `enable_project_sync` takes; `null` while "Use one of mine" has no repository picked. */
export function targetOf(choice: SyncChoice): SyncTargetView | null {
  if (choice.kind === "create") return { kind: "create" };
  return choice.repo === null ? null : { kind: "existing", repo: choice.repo };
}

/** The repository `Create` would make, for the line under the choice. */
export function createdName(login: string | null): string {
  return `${login ?? "your-login"}/pard-data`;
}

/** Where a refusal shows: under the repository picker, or above the footer. */
export function syncRefusalPlace(code: string): "pick" | "foot" {
  return code === "public-repository" || code === "not-writable" || code === "not-found" ? "pick" : "foot";
}

/** A refusal belongs to the choice it was made with: the other choice does not show it. */
export function refusalFor(
  refusal: { code: string; message: string; choice: SyncChoice["kind"] } | null,
  choice: SyncChoice["kind"],
  place: "pick" | "foot",
): string | null {
  if (refusal === null || refusal.choice !== choice) return null;
  return syncRefusalPlace(refusal.code) === place ? refusal.message : null;
}

/** More repositories than this get a search box. */
const SEARCH_OVER = 8;

export function showRepoSearch(repos: readonly string[]): boolean {
  return repos.length > SEARCH_OVER;
}

/** The repositories whose name contains every word of `query`, ignoring case; the picked one stays. */
export function matchingRepos(repos: readonly string[], query: string, picked: string | null): string[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return repos.filter((r) => r === picked || words.every((w) => r.toLowerCase().includes(w)));
}

/** The link of a repository on github.com. */
export function repoUrl(repo: string): string {
  return `https://github.com/${repo}`;
}
