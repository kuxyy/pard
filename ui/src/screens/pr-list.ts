import type { PrGroupView } from "../ipc/bindings.ts";
import { prKey, type PullRequest } from "../store/store.ts";

/** Who wrote a pull request, as the list filters it: you first, then a known agent, then others. */
export type AuthorClass = "viewer" | "agent" | "other";

/** The list's filters: author class, repository, label and free text. `null` means any. */
export interface PrFilters {
  author: AuthorClass | null;
  repo: string | null;
  label: string | null;
  text: string;
}

export const NO_PR_FILTERS: PrFilters = { author: null, repo: null, label: null, text: "" };

/** A list group: one of the engine's groups for an open PR, or the merged and closed PRs. */
export type PrListGroup = PrGroupView | "Merged" | "Closed";

/**
 * The groups in the order the list shows them: what needs the viewer first, the finished PRs
 * last. Each open PR is in the one group the engine assigned it, by its first-match order; the
 * list never regroups. Merged and closed PRs go by their state.
 */
export const GROUP_ORDER: readonly PrListGroup[] = [
  "ReadyToMerge",
  "ChecksFailed",
  "ChangesRequested",
  "Conflicts",
  "NeedsReview",
  "Blocked",
  "ChecksRunning",
  "Checking",
  "Draft",
  "Merged",
  "Closed",
];

export const GROUP_TITLES: Readonly<Record<PrListGroup, string>> = {
  ReadyToMerge: "Ready to merge",
  ChecksFailed: "Checks failed",
  ChangesRequested: "Changes requested",
  Conflicts: "Conflicts",
  NeedsReview: "Needs review",
  Blocked: "Blocked",
  ChecksRunning: "Checks running",
  Checking: "Checking",
  Draft: "Draft",
  Merged: "Merged",
  Closed: "Closed",
};

/** Whether a group starts expanded: the open PRs' groups do, the merged and closed ones don't. */
export function expandedByDefault(group: PrListGroup): boolean {
  return group !== "Merged" && group !== "Closed";
}

/** The group a PR is listed in: its state when merged or closed, else the engine's group. */
export function listGroup(pr: Pick<PullRequest, "state" | "group">): PrListGroup | null {
  if (pr.state === "merged") return "Merged";
  if (pr.state === "closed") return "Closed";
  return pr.group;
}

/** The PR state an icon draws: open, draft, merged or closed. */
export function prIconState(pr: Pick<PullRequest, "state" | "is_draft">): "open" | "draft" | "merged" | "closed" {
  if (pr.state === "merged") return "merged";
  if (pr.state === "closed") return "closed";
  return pr.is_draft ? "draft" : "open";
}

/**
 * The author's class. The viewer wins even when an agent shares the account; then a login in
 * `agents` or a GitHub App (bot) account counts as an agent.
 */
export function authorClass(pr: PullRequest, viewer: string | null, agents: readonly string[]): AuthorClass {
  const login = pr.author.login.toLowerCase();
  if (viewer !== null && login === viewer.toLowerCase()) return "viewer";
  if (pr.author.is_bot || agents.some((a) => a.toLowerCase() === login)) return "agent";
  return "other";
}

/** Whether `pr` passes the filters. */
export function matchesPrFilters(
  pr: PullRequest,
  filters: PrFilters,
  viewer: string | null,
  agents: readonly string[],
): boolean {
  if (filters.author !== null && authorClass(pr, viewer, agents) !== filters.author) return false;
  if (filters.repo !== null && pr.repo !== filters.repo) return false;
  if (filters.label !== null && !pr.labels.some((l) => l.name.toLowerCase() === filters.label?.toLowerCase())) {
    return false;
  }
  const words = filters.text.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const haystack = `${prKey(pr)} ${pr.title} ${pr.author.login}`.toLowerCase();
  return words.every((w) => haystack.includes(w));
}

export interface PrGroupRows {
  group: PrListGroup;
  title: string;
  prs: PullRequest[];
}

/**
 * The pull requests that pass the filters, in `GROUP_ORDER`, most recently updated first in each
 * group. Empty groups are left out. Merged and closed PRs are in the `Merged` and `Closed` groups.
 */
export function groupPullRequests(
  prs: Iterable<PullRequest>,
  filters: PrFilters,
  viewer: string | null,
  agents: readonly string[],
): PrGroupRows[] {
  const byGroup = new Map<PrListGroup, PullRequest[]>();
  for (const pr of prs) {
    const group = listGroup(pr);
    if (group === null || !matchesPrFilters(pr, filters, viewer, agents)) continue;
    const rows = byGroup.get(group);
    if (rows) rows.push(pr);
    else byGroup.set(group, [pr]);
  }
  const newer = (a: PullRequest, b: PullRequest) =>
    a.updated_at === b.updated_at ? b.number - a.number : a.updated_at < b.updated_at ? 1 : -1;
  return GROUP_ORDER.flatMap((group) => {
    const rows = byGroup.get(group);
    return rows ? [{ group, title: GROUP_TITLES[group], prs: rows.sort(newer) }] : [];
  });
}

/** The keys of every shown row, in the order `J`/`K` walk them: a collapsed group shows none. */
export function rowOrder(
  groups: readonly PrGroupRows[],
  expanded: (group: PrListGroup) => boolean = () => true,
): string[] {
  return groups.flatMap((g) => (expanded(g.group) ? g.prs.map(prKey) : []));
}

/** The repositories and labels the open pull requests use, for the filter menus. */
export function filterChoices(prs: Iterable<PullRequest>): { repos: string[]; labels: string[] } {
  const repos = new Set<string>();
  const labels = new Set<string>();
  for (const pr of prs) {
    if (pr.state !== "open") continue;
    repos.add(pr.repo);
    for (const l of pr.labels) labels.add(l.name);
  }
  const sorted = (s: Set<string>) => [...s].sort((a, b) => a.localeCompare(b));
  return { repos: sorted(repos), labels: sorted(labels) };
}

/** Tone of a rollup or a single check, for its icon and color token (`check/*`). */
export type CheckTone = "success" | "failure" | "running" | "skipped" | "queued" | "none";

/** The light rollup the list reads, as a tone and a few words. */
export function checkSummary(pr: Pick<PullRequest, "check_rollup">): { tone: CheckTone; text: string } {
  switch (pr.check_rollup) {
    case "success":
      return { tone: "success", text: "Checks passed" };
    case "failure":
    case "error":
      return { tone: "failure", text: "Checks failed" };
    case "pending":
      return { tone: "running", text: "Checks running" };
    case "expected":
      return { tone: "queued", text: "Checks expected" };
    default:
      return { tone: "none", text: "No checks" };
  }
}

/** The review decision and who is still asked, in a few words. */
export function reviewSummary(pr: Pick<PullRequest, "review_decision" | "requested_reviewers">): string {
  const waiting = pr.requested_reviewers.length;
  const asked = waiting === 0 ? "" : `${waiting} requested`;
  switch (pr.review_decision) {
    case "approved":
      return waiting === 0 ? "Approved" : `Approved, ${asked}`;
    case "changes_requested":
      return waiting === 0 ? "Changes requested" : `Changes requested, ${asked}`;
    case "review_required":
      return waiting === 0 ? "Review required" : `Review required, ${asked}`;
    default:
      return waiting === 0 ? "No reviews" : asked;
  }
}

/** The bot and agent logins seen as authors: what the engine is told are known agents. */
export function agentLogins(prs: Iterable<PullRequest>, extra: readonly string[] = []): string[] {
  const found = new Set(extra.map((a) => a.toLowerCase()));
  for (const pr of prs) if (pr.author.is_bot) found.add(pr.author.login.toLowerCase());
  return [...found].sort();
}

/** A PR's changed files in total: how many, and the lines added and removed. */
export function diffStats(files: readonly { additions: number; deletions: number }[]): {
  files: number;
  additions: number;
  deletions: number;
} {
  let additions = 0;
  let deletions = 0;
  for (const f of files) {
    additions += f.additions;
    deletions += f.deletions;
  }
  return { files: files.length, additions, deletions };
}
