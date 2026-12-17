// The draft behind the project editor (ADR-0013), apart from React: what is checked, what Save
// sends, what leaving would lose, and where an engine refusal is shown. Pure.

import type { PardProjectDraftView_Serialize, ProjectIconView } from "../ipc/bindings.ts";
import type { Issue } from "../store/store.ts";
import { projectIssues, type PardProject, type ProjectSource } from "./project-sources.ts";

/** The longest name the engine accepts. */
export const NAME_MAX = 80;

/** More repositories than this get a search box. */
const SEARCH_OVER = 8;

/**
 * What the user is making. A repository is checked when `picks` names it: `null` holds all of its
 * issues, a list holds only the issues with one of those labels (empty until one is added).
 */
export interface Draft {
  name: string;
  icon: ProjectIconView;
  /** One line per repository, in order: the chosen ones, then those only the project still holds. */
  repos: readonly string[];
  /** The lines of `repos` that Sources no longer has: they can only be removed. */
  unchosen: readonly string[];
  picks: Readonly<Record<string, readonly string[] | null>>;
}

const same = (a: string, b: string): boolean => a.toLowerCase() === b.toLowerCase();

/** The draft to start from: empty for a new project, what `project` holds for an edit. */
export function startDraft(project: PardProject | null, chosen: readonly string[]): Draft {
  if (project === null) return { name: "", icon: "Cube", repos: chosen, unchosen: [], picks: {} };
  const picks: Record<string, readonly string[] | null> = {};
  for (const source of project.sources) {
    // A chosen repository takes the spelling of Sources, which is what its line shows.
    const repo = chosen.find((c) => same(c, source.repo)) ?? source.repo;
    const before = picks[repo];
    if (source.label === null || before === null) picks[repo] = null;
    else picks[repo] = [...(before ?? []), source.label];
  }
  const unchosen = Object.keys(picks).filter((repo) => !chosen.some((c) => same(c, repo)));
  return { name: project.name, icon: project.icon, repos: [...chosen, ...unchosen], unchosen, picks };
}

export function setName(draft: Draft, name: string): Draft {
  return { ...draft, name: name.slice(0, NAME_MAX) };
}

export function setIcon(draft: Draft, icon: ProjectIconView): Draft {
  return { ...draft, icon };
}

/** Checks a repository (all of it), or unchecks it. An unchosen one only leaves, with its line. */
export function toggleRepo(draft: Draft, repo: string): Draft {
  const { [repo]: before, ...rest } = draft.picks;
  if (draft.unchosen.includes(repo)) {
    return {
      ...draft,
      repos: draft.repos.filter((r) => r !== repo),
      unchosen: draft.unchosen.filter((r) => r !== repo),
      picks: rest,
    };
  }
  return { ...draft, picks: before === undefined ? { ...draft.picks, [repo]: null } : rest };
}

/** "All issues" or "Only some labels" for a checked repository; the other mode drops the labels. */
export function setMode(draft: Draft, repo: string, mode: "all" | "labels"): Draft {
  if (!(repo in draft.picks)) return draft;
  const now = draft.picks[repo] === null ? "all" : "labels";
  if (now === mode) return draft;
  return { ...draft, picks: { ...draft.picks, [repo]: mode === "all" ? null : [] } };
}

/** Adds a label to a narrowed repository, once whatever its case; a blank one is ignored. */
export function addLabel(draft: Draft, repo: string, label: string): Draft {
  const name = label.trim();
  const labels = draft.picks[repo];
  if (name === "" || labels === null || labels === undefined || labels.some((l) => same(l, name))) return draft;
  return { ...draft, picks: { ...draft.picks, [repo]: [...labels, name] } };
}

export function removeLabel(draft: Draft, repo: string, label: string): Draft {
  const labels = draft.picks[repo];
  if (labels === null || labels === undefined) return draft;
  return { ...draft, picks: { ...draft.picks, [repo]: labels.filter((l) => !same(l, label)) } };
}

/** What the draft holds, as sources, in the order of its lines. */
export function draftSources(draft: Draft): ProjectSource[] {
  return draft.repos.flatMap((repo): ProjectSource[] => {
    const labels = draft.picks[repo];
    if (labels === undefined) return [];
    return labels === null ? [{ repo, label: null }] : labels.map((label) => ({ repo, label }));
  });
}

/** The checked repositories narrowed to labels with none yet: Save cannot send them. */
export function labelsMissing(draft: Draft): string[] {
  return draft.repos.filter((repo) => draft.picks[repo]?.length === 0);
}

/** What `save_pard_project` takes; `id` is `null` for a new project. */
export function draftView(draft: Draft, id: string | null): PardProjectDraftView_Serialize {
  return { id, name: draft.name.trim(), icon: draft.icon, sources: draftSources(draft) };
}

function shape(draft: Draft): string {
  const picks = draft.repos.flatMap((repo) => (draft.picks[repo] === undefined ? [] : [[repo, draft.picks[repo]]]));
  return JSON.stringify([draft.name, draft.icon, draft.repos, picks]);
}

/** Whether leaving would lose something: the draft differs from where it `start`ed. */
export function isDirty(draft: Draft, start: Draft): boolean {
  return shape(draft) !== shape(start);
}

/** How many issues the project would hold as it stands in the draft. */
export function draftCount(issues: readonly Issue[], draft: Draft): number {
  return projectIssues(issues, { id: "", name: draft.name, icon: draft.icon, sources: draftSources(draft) }).length;
}

export function showSearch(repos: readonly string[]): boolean {
  return repos.length > SEARCH_OVER;
}

/** The repositories whose name contains every word of `query`, ignoring case. */
export function filterRepos(repos: readonly string[], query: string): string[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return repos.filter((repo) => words.every((word) => repo.toLowerCase().includes(word)));
}

/** Where a refusal shows: under the name, under the repositories, or at the foot. */
export function refusalPlace(code: string): "name" | "sources" | "foot" {
  if (code === "name-empty" || code === "name-too-long" || code === "name-taken") return "name";
  if (code === "no-source" || code === "source-not-chosen") return "sources";
  return "foot";
}

/** Save refused because the edited project is gone: a sync removed it while the editor was open. */
export function deletedElsewhere(refusal: Refusal | null, editing: boolean): boolean {
  return editing && refusal !== null && refusal.code === "not-found";
}

/** What a refusal says: in place of the engine's words when the project was deleted elsewhere. */
export const DELETED_ELSEWHERE = "This project was deleted on another computer.";

export interface Refusal {
  code: string;
  message: string;
}

/** The engine's refusal (`code`, `message`), or a failure without a code, which shows at the foot. */
export function parseRefusal(error: unknown): Refusal {
  if (typeof error === "object" && error !== null && "code" in error && "message" in error) {
    const { code, message } = error;
    if (typeof code === "string" && typeof message === "string") return { code, message };
  }
  return { code: "", message: error instanceof Error ? error.message : String(error) };
}
