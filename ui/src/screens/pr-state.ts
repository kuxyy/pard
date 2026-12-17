import type { PrGroupView } from "../ipc/bindings.ts";
import type { CheckTone } from "./pr-list.ts";
import { GROUP_TITLES } from "./pr-list.ts";

/**
 * How a state chip draws a pull request's group (docs/design.md › Pull request state). `check`
 * icons are `CheckIcon`s in the tone named; the others are drawn in `icons/PrStateIcons.tsx`.
 * The word always says the state, so the color is only in the icon.
 */
export type PrStateIconKind = "draft" | "check" | "eye" | "comment-plus" | "alert" | "ban";
export type PrStateTone = CheckTone | "muted";

export interface PrStateView {
  label: string;
  icon: PrStateIconKind;
  tone: PrStateTone;
}

/** Keyed by every group, so a new group does not compile until it has a drawing. */
export const PR_STATE: Readonly<Record<PrGroupView, PrStateView>> = {
  ReadyToMerge: { label: GROUP_TITLES.ReadyToMerge, icon: "check", tone: "success" },
  ChecksFailed: { label: GROUP_TITLES.ChecksFailed, icon: "check", tone: "failure" },
  ChangesRequested: { label: GROUP_TITLES.ChangesRequested, icon: "comment-plus", tone: "failure" },
  Conflicts: { label: GROUP_TITLES.Conflicts, icon: "alert", tone: "failure" },
  NeedsReview: { label: GROUP_TITLES.NeedsReview, icon: "eye", tone: "queued" },
  Blocked: { label: GROUP_TITLES.Blocked, icon: "ban", tone: "queued" },
  ChecksRunning: { label: GROUP_TITLES.ChecksRunning, icon: "check", tone: "running" },
  Checking: { label: GROUP_TITLES.Checking, icon: "check", tone: "queued" },
  Draft: { label: GROUP_TITLES.Draft, icon: "draft", tone: "muted" },
};

/** Which of several open pull requests an issue shows: the one that needs attention most. */
export const ATTENTION_ORDER: readonly PrGroupView[] = [
  "ChecksFailed",
  "ChangesRequested",
  "Conflicts",
  "NeedsReview",
  "Blocked",
  "ChecksRunning",
  "Checking",
  "ReadyToMerge",
  "Draft",
];

/** A pull request that closes an issue, as far as its state chip needs it. */
export interface LinkedPrState {
  /** `owner/name#12`. */
  key: string;
  number: number;
  title: string;
  state: "open" | "draft" | "merged" | "closed";
  /** The engine's group; `null` once merged or closed. */
  group: PrGroupView | null;
}

export interface PrStateSummary {
  /** The pull request the chip shows and opens. */
  lead: LinkedPrState & { group: PrGroupView };
  view: PrStateView;
  /** How many other open pull requests the issue has. */
  more: number;
  /** One line per open pull request, `#12 Title: Checks failed`. */
  lines: string[];
  /** What a row or card adds to its accessible description. */
  description: string;
  /** Whether a click opens the pull request on its checks. */
  opensOnChecks: boolean;
}

/** The chip of an issue's open pull requests, or `null` when it has none open. */
export function summarizePrState(prs: readonly LinkedPrState[]): PrStateSummary | null {
  const open = prs.filter((p): p is LinkedPrState & { group: PrGroupView } => p.state !== "merged" && p.state !== "closed" && p.group !== null);
  const ranked = [...open].sort(
    (a, b) => ATTENTION_ORDER.indexOf(a.group) - ATTENTION_ORDER.indexOf(b.group) || a.number - b.number,
  );
  const lead = ranked[0];
  if (lead === undefined) return null;
  const more = open.length - 1;
  const view = PR_STATE[lead.group];
  return {
    lead,
    view,
    more,
    lines: open.map((p) => `#${p.number} ${p.title}: ${PR_STATE[p.group].label}`),
    description: `Pull request state: ${view.label}${more > 0 ? `, ${more} more pull request${more > 1 ? "s" : ""}` : ""}`,
    opensOnChecks: lead.group === "ChecksFailed",
  };
}
