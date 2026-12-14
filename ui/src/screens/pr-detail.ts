import type {
  CheckContextView_Serialize,
  PrReviewView_Serialize,
  RetryCheckTargetView,
  ReviewEventView,
} from "../ipc/bindings.ts";
import type { PullRequest } from "../store/store.ts";
import type { CheckTone } from "./pr-list.ts";

export type Check = CheckContextView_Serialize;
export type Review = PrReviewView_Serialize;

const FAILED = new Set(["failure", "error", "timed_out", "startup_failure", "action_required"]);

/** Whether a check failed: the conclusions GitHub gives a failed run or status. */
export function isFailedCheck(check: Pick<Check, "conclusion">): boolean {
  return FAILED.has(check.conclusion.toLowerCase());
}

/** A check's tone, for its icon and `check/*` color. */
export function checkTone(check: Pick<Check, "status" | "conclusion">): CheckTone {
  const conclusion = check.conclusion.toLowerCase();
  if (FAILED.has(conclusion)) return "failure";
  if (conclusion === "success" || conclusion === "neutral") return "success";
  if (conclusion === "skipped" || conclusion === "cancelled" || conclusion === "stale") return "skipped";
  const status = check.status.toLowerCase();
  if (status === "queued" || status === "waiting" || status === "requested" || status === "pending" || status === "expected") {
    return "queued";
  }
  if (status === "in_progress") return "running";
  return conclusion === "" ? "running" : "skipped";
}

/** Failed checks first, then running, queued, passed and skipped; by name within each. */
export function sortChecks(checks: readonly Check[]): Check[] {
  const rank: Record<CheckTone, number> = { failure: 0, running: 1, queued: 2, success: 3, skipped: 4, none: 5 };
  return [...checks].sort((a, b) => rank[checkTone(a)] - rank[checkTone(b)] || a.name.localeCompare(b.name));
}

/**
 * What the check says about its failed step. An external status has no steps; an Actions job
 * may name them, name none, still be looked up, or fail to be looked up: each reads differently.
 */
export function failedStepText(check: Check): { steps: string[]; note: string | null } {
  if (!isFailedCheck(check)) return { steps: [], note: null };
  const info = check.step_info;
  switch (info.kind) {
    case "Available":
      return info.failed_steps.length > 0
        ? { steps: info.failed_steps.map((s) => s.name), note: null }
        : { steps: [], note: "The job reported no failed step." };
    case "MissingSteps":
      return { steps: [], note: "The job reported no failed step." };
    case "Pending":
      return { steps: [], note: "Looking up the failed step…" };
    case "Failed":
      return { steps: [], note: `Could not read the job's steps: ${info.error}` };
    case "NotApplicableExternal":
      return {
        steps: [],
        note: check.details_url === null ? `Reported by ${check.provider}.` : `Reported by ${check.provider}; see its page.`,
      };
  }
}

/** What re-running a failed check asks GitHub for, or `null` when it cannot be re-run here. */
export function retryTarget(check: Check): RetryCheckTargetView | null {
  if (!isFailedCheck(check)) return null;
  const capability = check.retry_capability;
  switch (capability.kind) {
    case "ActionsRun":
      return { kind: "ActionsRun", run_id: capability.run_id };
    case "CheckSuite":
      return { kind: "CheckSuite", check_suite_id: capability.check_suite_id };
    case "Unsupported":
      return null;
  }
}

/**
 * The failed checks that can be re-run, one per run or suite: jobs of the same run share one
 * retry, which re-runs all of that run's failed jobs.
 */
export function retryTargets(checks: readonly Check[]): RetryCheckTargetView[] {
  const seen = new Set<string>();
  const out: RetryCheckTargetView[] = [];
  for (const check of checks) {
    const target = retryTarget(check);
    if (target === null) continue;
    const id = target.kind === "ActionsRun" ? `run:${target.run_id}` : `suite:${target.check_suite_id}`;
    if (seen.has(id)) continue;
    seen.add(id);
    out.push(target);
  }
  return out;
}

/** Why the viewer cannot send this review, or `null` when it can go. */
export function reviewProblem(
  pr: Pick<PullRequest, "state" | "author">,
  viewer: string | null,
  event: ReviewEventView,
  body: string,
): string | null {
  if (pr.state !== "open") return "Only open pull requests can be reviewed.";
  if (viewer !== null && pr.author.login.toLowerCase() === viewer.toLowerCase()) {
    return event === "Approve"
      ? "You cannot approve your own pull request."
      : "You cannot request changes on your own pull request.";
  }
  if (event === "RequestChanges" && body.trim() === "") return "Say what to change.";
  return null;
}

/** Why the PR cannot be merged from here, or `null`. GitHub has the last word on the rest. */
export function mergeProblem(pr: PullRequest): string | null {
  if (pr.state === "merged") return "Already merged.";
  if (pr.state !== "open") return "The pull request is closed.";
  if (pr.is_draft) return "Mark it ready for review first.";
  if (pr.merge_eligibility === "conflicting") return "The branch has conflicts.";
  if (pr.write !== null && pr.write.state === "Pending") return "A change to it is being sent.";
  return null;
}

/** Why the source branch cannot be deleted from here, or `null`. */
export function deleteBranchProblem(pr: PullRequest): string | null {
  if (pr.state !== "merged") return "Delete the branch once the pull request is merged.";
  if (pr.head_branch_deleted) return "The branch was deleted.";
  if (pr.is_head_default_branch) return "The source is the default branch.";
  if (pr.head_ref_id === null || pr.head_repo === null) return "The source branch is unknown.";
  return null;
}

/** The source branch in a few words, for the detail's Branch column. GitHub decides the rest. */
export function branchStatusText(
  pr: Pick<PullRequest, "state" | "merge_eligibility" | "head_branch_deleted">,
): string {
  if (pr.state !== "open") return pr.head_branch_deleted ? "Branch deleted" : pr.state === "merged" ? "Merged" : "Closed";
  switch (pr.merge_eligibility) {
    case "mergeable":
      return "No conflicts";
    case "conflicting":
      return "Has conflicts";
    default:
      return "Checking for conflicts";
  }
}

/** The merge method's name, for the merge button. */
export function mergeMethodText(pr: Pick<PullRequest, "default_merge_method">): string {
  switch (pr.default_merge_method) {
    case "Squash":
      return "Squash and merge";
    case "Rebase":
      return "Rebase and merge";
    case "Merge":
      return "Merge";
  }
}

/** The viewer's review GitHub refused, newest first, so its text can be sent again. */
export function refusedReview(reviews: readonly Review[], viewer: string | null): Review | undefined {
  return [...reviews]
    .reverse()
    .find((r) => r.write?.state === "Rejected" && (viewer === null || r.author.login.toLowerCase() === viewer.toLowerCase()));
}

/** A review's state in words. */
export function reviewStateText(state: string): string {
  switch (state) {
    case "approved":
      return "Approved";
    case "changes_requested":
      return "Requested changes";
    case "commented":
      return "Commented";
    case "dismissed":
      return "Dismissed";
    default:
      return "Pending";
  }
}

/** An issue a PR closes, as the detail names it: `#12` and its title, or why it has none. */
export interface ClosingIssue {
  id: string;
  /** `owner/name#12`, for the button's label. */
  key: string;
  /** `#12`, or `owner/name#12` from another repository; the words when it is not read. */
  label: string;
  /** `null` when the issue is not in the chosen sources: there is nothing to open. */
  title: string | null;
}

/**
 * The issues a PR closes, named from the store by `node_id`. GitHub's ids mean nothing to a
 * person, so one outside the chosen sources reads as such instead of showing its id.
 */
export function closingIssues(
  pr: Pick<PullRequest, "repo" | "closing_issue_ids">,
  issueById: (id: string) => { repo: string; number: number; title: string } | undefined,
): ClosingIssue[] {
  return pr.closing_issue_ids.map((id) => {
    const issue = issueById(id);
    if (issue === undefined) return { id, key: id, label: "an issue outside your sources", title: null };
    const key = `${issue.repo}#${issue.number}`;
    return { id, key, label: issue.repo === pr.repo ? `#${issue.number}` : key, title: issue.title };
  });
}

/** The first 7 characters of a commit, as GitHub shows them. */
export function shortOid(oid: string): string {
  return oid.slice(0, 7);
}

/**
 * A comment or review sent from the detail, followed by its `local_id` until GitHub takes or
 * refuses it. Sending only queues it: the text stays recoverable until the outcome is known.
 */
export interface SentWrite {
  localId: string;
  body: string;
  /** The detail showed it queued under its `local_id`. */
  seen: boolean;
  /** The viewer's items already in the detail when it was sent: an older one is never its answer. */
  known: readonly string[];
  /** The PR's refusal when it was sent, so an older refusal is not taken for this one's. */
  refusalBefore: string | null;
}

/** A comment or review of the detail, as `sentOutcome` reads it. */
export interface WriteItem {
  node_id: string;
  body: string;
  /** Written by the viewer. */
  own: boolean;
  write: { state: string } | null;
}

export type SentOutcome = "waiting" | "confirmed" | "refused";

/** Starts following a write sent with `localId`, against the detail on screen. */
export function sentWrite(localId: string, body: string, items: readonly WriteItem[], refusal: string | null): SentWrite {
  return { localId, body, seen: false, known: items.filter((i) => i.own).map((i) => i.node_id), refusalBefore: refusal };
}

/**
 * Where a sent write stands in a newer detail. Queued, it shows under its `local_id`; GitHub's
 * answer replaces it with GitHub's own item, and a refusal drops it and sets the PR's refusal.
 * When the detail cannot tell (the same refusal as before, no new item), it counts as refused,
 * so the text is kept rather than lost.
 */
export function sentOutcome(
  sent: SentWrite,
  items: readonly WriteItem[],
  refusal: string | null,
): { outcome: SentOutcome; seen: boolean } {
  const local = items.find((i) => i.node_id === sent.localId);
  if (local !== undefined) {
    return { outcome: local.write?.state === "Rejected" ? "refused" : "waiting", seen: true };
  }
  if (refusal !== null && refusal !== sent.refusalBefore) return { outcome: "refused", seen: sent.seen };
  const landed = items.some(
    (i) => i.own && i.write === null && i.body.trim() === sent.body.trim() && !sent.known.includes(i.node_id),
  );
  if (landed) return { outcome: "confirmed", seen: sent.seen };
  if (!sent.seen) return { outcome: "waiting", seen: false };
  return { outcome: refusal !== null ? "refused" : "confirmed", seen: true };
}

/**
 * What the failed-check retry was asked against: the head and its checks' results. A Reader that
 * sees new results on the same head changes it, so the retry can be asked again.
 */
export function checksSignature(headOid: string, checks: readonly Check[]): string {
  const parts = checks.map((c) => `${c.context_key}:${c.status}:${c.conclusion}:${c.updated_at}`).sort();
  return `${headOid}|${parts.join(",")}`;
}
