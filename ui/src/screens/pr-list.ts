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

/**
 * The groups in the order the list shows them (docs/prd.md › Screens). Each open PR is in the
 * one group the engine assigned it, by its first-match order; the list never regroups.
 */
export const GROUP_ORDER: readonly PrGroupView[] = [
  "Draft",
  "WaitingForReview",
  "ChangesRequested",
  "Approved",
  "FailingChecks",
  "ReadyToMerge",
];

export const GROUP_TITLES: Readonly<Record<PrGroupView, string>> = {
  Draft: "Draft",
  WaitingForReview: "Waiting for review",
  ChangesRequested: "Changes requested",
  Approved: "Approved",
  FailingChecks: "Failing checks",
  ReadyToMerge: "Ready to merge",
};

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
  group: PrGroupView;
  title: string;
  prs: PullRequest[];
}

/**
 * The open pull requests that pass the filters, in `GROUP_ORDER`, most recently updated first in
 * each group. Empty groups are left out. Closed and merged PRs are in no group.
 */
export function groupPullRequests(
  prs: Iterable<PullRequest>,
  filters: PrFilters,
  viewer: string | null,
  agents: readonly string[],
): PrGroupRows[] {
  const byGroup = new Map<PrGroupView, PullRequest[]>();
  for (const pr of prs) {
    if (pr.group === null || !matchesPrFilters(pr, filters, viewer, agents)) continue;
    const rows = byGroup.get(pr.group);
    if (rows) rows.push(pr);
    else byGroup.set(pr.group, [pr]);
  }
  const newer = (a: PullRequest, b: PullRequest) =>
    a.updated_at === b.updated_at ? b.number - a.number : a.updated_at < b.updated_at ? 1 : -1;
  return GROUP_ORDER.flatMap((group) => {
    const rows = byGroup.get(group);
    return rows ? [{ group, title: GROUP_TITLES[group], prs: rows.sort(newer) }] : [];
  });
}

/** The keys of every row, in the order `J`/`K` walk them. */
export function rowOrder(groups: readonly PrGroupRows[]): string[] {
  return groups.flatMap((g) => g.prs.map(prKey));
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
