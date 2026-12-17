// The rules of the dialog that copies planning from a GitHub Project (ADR-0012): which kinds are
// on, what is sent to the engine, the words of what the copy would do and of what stays out. All
// pure; `use-project-copy.ts` holds the state and `ProjectCopyDialog.tsx` draws it.

import type {
  CopyChoicesView,
  LeftOutView,
  PlanningCopyPlanView,
  ReasonView,
  StatusCategoryView,
} from "../ipc/bindings.ts";
import { closesIssue, same } from "./planning.ts";
import { plural } from "./sync-info.ts";

export const COPY_TITLE = "Copy from a GitHub Project";
export const PERMISSION_TEXT = "pard needs your permission to read GitHub Projects. It only reads.";
export const NO_PROJECTS = "You have no open GitHub Projects.";
export const LOOKING = "Looking for your Projects…";
export const READING_PROJECT = "Reading the Project…";
export const UNMATCHED_TITLE = "These statuses have no match";
export const LEAVE_OUT = "Leave out";
export const STAYS_AS_IT_IS = "Your GitHub Project stays as it is.";
export const NOTHING_TO_COPY = "nothing to copy";
/** The most lines "What stays out" shows. */
export const MAX_LINES = 8;

export type Kind = "status" | "priority" | "milestone" | "estimate";

export const KINDS: readonly { kind: Kind; label: string }[] = [
  { kind: "status", label: "Status" },
  { kind: "priority", label: "Priority" },
  { kind: "milestone", label: "Milestone" },
  { kind: "estimate", label: "Estimate" },
];

/** What the person decided: the kinds that are on, and where each unmatched status goes. */
export interface Picks {
  kinds: Readonly<Record<Kind, boolean>>;
  /** The native status by the Project option's id; an option missing here is left out. */
  statuses: Readonly<Record<string, string>>;
}

export function initialPicks(): Picks {
  return { kinds: { status: true, priority: true, milestone: true, estimate: true }, statuses: {} };
}

export function toggled(picks: Picks, kind: Kind): Picks {
  return { ...picks, kinds: { ...picks.kinds, [kind]: !picks.kinds[kind] } };
}

/** Sends the option to the native status `native`, or leaves it out (`null`). */
export function pointed(picks: Picks, optionId: string, native: string | null): Picks {
  const rest = Object.fromEntries(Object.entries(picks.statuses).filter(([id]) => id !== optionId));
  return { ...picks, statuses: native === null ? rest : { ...rest, [optionId]: native } };
}

export function choicesOf(picks: Picks): CopyChoicesView {
  return {
    ...picks.kinds,
    status_options: Object.entries(picks.statuses).map(([option_id, native]) => ({ option_id, native })),
  };
}

export interface KindLine {
  kind: Kind;
  label: string;
  /** Issues that change. */
  count: number;
  /** The Project field's name when it is not the kind's own. */
  from: string | null;
  /** `empty`: nothing to copy, shown dim and unchecked; `off`: turned off by the person. */
  state: "on" | "off" | "empty";
}

export function kindLines(plan: PlanningCopyPlanView, picks: Picks): KindLine[] {
  const counts: Record<Kind, number> = {
    status: plan.status,
    priority: plan.priority,
    milestone: plan.milestone,
    estimate: plan.effort,
  };
  return KINDS.map(({ kind, label }) => {
    const field = plan.used[kind] ?? null;
    const count = counts[kind];
    const state = field === null || (picks.kinds[kind] && count === 0) ? "empty" : picks.kinds[kind] ? "on" : "off";
    return { kind, label, count, from: field !== null && !same(field, label) ? field : null, state };
  });
}

/** The primary button's words; `null`: nothing has been read yet. */
export const copyLabel = (issues: number | null): string =>
  issues === null ? "Copy" : issues === 0 ? "Nothing to copy" : `Copy to ${plural(issues, "issue", "issues")}`;

export const doneText = (issues: number): string =>
  `Copying to ${plural(issues, "issue", "issues")}. ${issues === 1 ? "It shows" : "They show"} in the list right away.`;

/** A Project status the repositories have no match for. */
export interface Unmatched {
  id: string;
  name: string;
  count: number;
}

export const statusLabel = (u: Unmatched): string => `“${u.name}”, ${plural(u.count, "issue", "issues")}`;

/**
 * The statuses with no match: the plan lists them only while they have none, so one the person
 * pointed somewhere stays in the list, with the count it had.
 */
export function rememberUnmatched(known: readonly Unmatched[], plan: PlanningCopyPlanView): Unmatched[] {
  const now = new Map<string, Unmatched>();
  for (const { reason, count } of plan.left_out) {
    if (reason.kind === "status_unmatched") now.set(reason.option_id, { id: reason.option_id, name: reason.option, count });
  }
  const kept = known.map((u) => now.get(u.id) ?? u);
  return [...kept, ...[...now.values()].filter((u) => !known.some((k) => k.id === u.id))];
}

/** The native statuses an unmatched one can go to: those that do not close an issue, once each. */
export function statusChoices(repos: readonly { statuses: readonly { name: string; category: StatusCategoryView }[] }[]): string[] {
  const names: string[] = [];
  for (const repo of repos) {
    for (const s of repo.statuses) {
      if (!closesIssue(s.category) && !names.some((n) => same(n, s.name))) names.push(s.name);
    }
  }
  return names;
}

export interface StayLine {
  text: string;
  count: number;
}

export interface StayOut {
  lines: StayLine[];
  /** Lines beyond the limit. */
  more: number;
  total: number;
  /** A repository that is not chosen is among the lines: Sources is where to choose it. */
  opensSources: boolean;
}

/** The line a reason belongs to: reasons that read the same share one. */
function lineOf(reason: ReasonView): string {
  switch (reason.kind) {
    case "not_an_issue":
      return "Pull requests and drafts";
    case "archived":
      return "Archived items";
    case "not_chosen":
      return `Not chosen in Sources: ${reason.repo}`;
    case "not_in_cache":
      return "Issues pard has not read yet";
    case "no_definitions":
      return `${reason.repo} is not ready to plan yet`;
    case "issue_closed":
      return "Closed issues";
    case "already_planned":
      return "Already planned in pard";
    case "status_unmatched":
      return "Statuses with no match";
    case "status_skipped":
      return "Statuses you left out";
    case "would_close":
      return "Done in the Project, still open on GitHub";
    case "priority_unmatched":
      return "Priorities with no match";
    case "no_priority_field":
      return `No Priority field for ${reason.owner}`;
    case "effort_unmatched":
      return "Estimates with no match";
    case "no_effort_field":
      return `No Effort field for ${reason.owner}`;
    case "no_milestone":
      return `No milestone “${reason.title}” in ${reason.repo}`;
    case "number_estimate":
      return "Number estimates are not copied";
  }
}

export function stayOut(leftOut: readonly LeftOutView[]): StayOut {
  const lines = new Map<string, number>();
  let total = 0;
  let opensSources = false;
  for (const { reason, count } of leftOut) {
    const text = lineOf(reason);
    lines.set(text, (lines.get(text) ?? 0) + count);
    total += count;
    opensSources ||= reason.kind === "not_chosen";
  }
  // Biggest first; equal counts keep the order the engine gave.
  const sorted = [...lines].map(([text, count]) => ({ text, count })).sort((a, b) => b.count - a.count);
  return { lines: sorted.slice(0, MAX_LINES), more: Math.max(0, sorted.length - MAX_LINES), total, opensSources };
}
